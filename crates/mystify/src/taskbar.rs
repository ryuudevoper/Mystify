//! A small player on the free part of the Windows taskbar while the window is minimized or
//! lies behind others, and the line that is sung next to it.
//!
//! Each is a window of its own that belongs to the taskbar, so it stays above it and goes away with
//! it under a full screen. Explorer waits for the thread of such a window now and then, so that
//! thread only draws. Covers and the free place are looked up elsewhere.
mod words;
pub use words::{Line, Verse};

use crate::{living, media, tray};
use rust_glass::Icon;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, Interface, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        System::{Com::*, LibraryLoader::GetModuleHandleW, Variant::VARIANT},
        UI::{
            Accessibility::*,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            WindowsAndMessaging::*,
        },
    },
};

/// Everything in points, for a taskbar of any height.
const WIDE: f32 = 330.;
const MEDIUM: f32 = 214.;
const SMALL: f32 = 40.;
const GAP: f32 = 8.;
const WM_MOUSELEAVE: u32 = 0x02A3;
const LOOK: usize = 1;
const FADE: usize = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub art: Option<String>,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

#[derive(Clone)]
struct Cover {
    url: String,
    rgba: image::RgbaImage,
    hue: [f32; 3],
}

#[derive(Default)]
struct Shared {
    song: Mutex<Option<Song>>,
    cover: Mutex<Option<Cover>>,
    /// Free pixels on the taskbar, from left to right.
    place: Mutex<Option<(i32, i32)>>,
    verse: Mutex<Option<Verse>>,
    words_place: Mutex<Option<(i32, i32)>>,
    words_window: AtomicIsize,
    /// The window of the app while that is open, or 0. Then both only come when others cover it.
    open: AtomicIsize,
    covered: AtomicBool,
    light: AtomicBool,
    window: AtomicIsize,
    ended: AtomicBool,
}

impl Shared {
    fn wanted(&self) -> bool {
        self.open.load(Relaxed) == 0 || self.covered.load(Relaxed)
    }
}

/// Whether other windows lie over most of `window`. The one that is used never counts as covered.
fn is_covered(window: HWND) -> bool {
    const ACROSS: i32 = 6;
    const DOWN: i32 = 5;
    unsafe {
        if GetForegroundWindow() == window || !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return false;
        }
        let mut r = RECT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(window, &mut r).is_err() || !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return false;
        }
        // A maximized one goes a little beyond the screen.
        let s = info.rcWork;
        let (l, t, r, b) = (r.left.max(s.left), r.top.max(s.top), r.right.min(s.right), r.bottom.min(s.bottom));
        if r <= l || b <= t {
            return false;
        }
        let over = (0..ACROSS * DOWN).filter(|n| {
            let at = POINT { x: l + (r - l) * (2 * (n % ACROSS) + 1) / (2 * ACROSS), y: t + (b - t) * (2 * (n / ACROSS) + 1) / (2 * DOWN) };
            let mut process = 0;
            GetWindowThreadProcessId(GetAncestor(WindowFromPoint(at), GA_ROOT), Some(&mut process));
            process != std::process::id()
        }).count() as i32;
        over * 100 >= ACROSS * DOWN * 60
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Bar(Arc<Shared>);

impl Bar {
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let (a, b) = (shared.clone(), shared.clone());
        let _ = std::thread::Builder::new().name("taskbar".into()).spawn(move || draw_thread(a));
        let _ = std::thread::Builder::new().name("taskbar-look".into()).spawn(move || look_thread(b));
        Self(shared)
    }
    /// Shows this song and what is sung of it, or nothing. While the window of the app is `open`,
    /// they wait until something covers that.
    pub fn show(&self, song: Option<Song>, verse: Option<Verse>, open: isize) {
        if self.0.open.swap(open, Relaxed) != open {
            self.0.covered.store(false, Relaxed);
            self.poke()
        }
        let (mut now, mut words) = (lock(&self.0.song), lock(&self.0.verse));
        let verse = verse.map(|v| v.after(words.as_ref()));
        let other = *now != song || words.is_some() != verse.is_some();
        (*now, *words) = (song, verse);
        drop((now, words));
        if other {
            self.poke()
        }
    }
    fn poke(&self) {
        poke(&self.0)
    }
}
fn poke(shared: &Shared) {
    for window in [&shared.window, &shared.words_window].map(|w| w.load(Relaxed)).into_iter().filter(|w| *w != 0) {
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        self.0.ended.store(true, Relaxed);
        self.poke()
    }
}

fn taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()
}

/// The taskbar, where it is and the pixels in a point, or why nothing can be seen on it.
fn open_bar() -> std::result::Result<(HWND, RECT, f32), &'static str> {
    let bar = taskbar().ok_or("no taskbar")?;
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(bar, &mut r).map_err(|_| "no taskbar")?;
        // One that hides itself leaves two pixels.
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST), &mut info);
        let seen = r.bottom.min(info.rcMonitor.bottom) - r.top.max(info.rcMonitor.top);
        if !IsWindowVisible(bar).as_bool() || seen * 2 < r.bottom - r.top {
            return Err("the taskbar is hidden");
        }
        // Windows also tells of games and films that have the screen, but sometimes long after they
        // are gone. So this looks at what lies there itself.
        let mut mine = 0;
        let _ = GetWindowThreadProcessId(bar, Some(&mut mine));
        let there = |x: i32| {
            let at = WindowFromPoint(POINT { x, y: (r.top + r.bottom) / 2 });
            let mut process = 0;
            GetWindowThreadProcessId(GetAncestor(at, GA_ROOT), Some(&mut process));
            process == mine || process == std::process::id()
        };
        let w = r.right - r.left;
        if ![r.left + w / 60, r.left + w / 2, r.right - w / 60].into_iter().any(there) {
            return Err("something lies over the taskbar");
        }
        Ok((bar, r, GetDpiForWindow(bar).max(96) as f32 / 96.))
    }
}

/// Puts `window` above the taskbar again if that got in front of it.
fn stay_above(window: HWND, bar: HWND) {
    unsafe {
        let mut above = window;
        for _ in 0..200 {
            above = match GetWindow(above, GW_HWNDPREV) {
                Ok(w) if !w.is_invalid() => w,
                _ => return,
            };
            if above == bar {
                let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                return;
            }
        }
    }
}

fn show(window: HWND, canvas: &Canvas, x: i32, y: i32, seen: f32) -> Result<()> {
    unsafe {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (seen * 255.) as u8, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        UpdateLayeredWindow(window, None, Some(&POINT { x, y }), Some(&canvas.size), Some(canvas.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

/// The free parts of a taskbar that ends at `right`, among the parts that are taken.
fn gaps(left: i32, right: i32, mut taken: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    taken.sort();
    taken.push((right, right));
    let mut at = left;
    let mut gaps = Vec::new();
    for (a, b) in taken {
        if a.min(right) > at {
            gaps.push((at, a.min(right)))
        }
        at = at.max(b)
    }
    gaps
}
/// The first one from the left with room for the name of a song, or else the largest.
fn free(gaps: &[(i32, i32)], enough: i32) -> Option<(i32, i32)> {
    let wide = |g: &(i32, i32)| g.1 - g.0;
    gaps.iter().find(|g| wide(g) >= enough).or_else(|| gaps.iter().max_by_key(|g| wide(g))).copied()
}

/// Looks for the free place and loads covers.
fn look_thread(shared: Arc<Shared>) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let automation: Option<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
    let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().ok();
    let mut looked: Option<Instant> = None;
    let mut since: Option<Instant> = None;
    while !shared.ended.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(150));
        let art = lock(&shared.song).as_ref().map(|s| s.art.clone());
        if art.is_none() && lock(&shared.verse).is_none() {
            looked = None;
            continue;
        }
        let open = shared.open.load(Relaxed);
        if open != 0 {
            // Not for what only passes by, but gone at once when the app is wanted again.
            since = is_covered(HWND(open as _)).then(|| since.unwrap_or_else(Instant::now));
            let covered = since.is_some_and(|at| at.elapsed() > Duration::from_millis(450));
            if shared.covered.swap(covered, Relaxed) != covered {
                poke(&shared)
            }
        }
        if shared.wanted() && looked.is_none_or(|at| at.elapsed() > Duration::from_millis(1200)) {
            looked = Some(Instant::now());
            let light = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").and_then(|k| k.get_u32("SystemUsesLightTheme")).is_ok_and(|v| v == 1);
            let found = automation.as_ref().map(find_gaps);
            if let Some(Err(e)) = &found {
                crate::crash::record_error("taskbar room", e.to_string())
            }
            // When it can not be asked for once, what was free still is.
            if let Some(Ok((r, scale, gaps))) = found {
                let place = free(&gaps, ((MEDIUM + 2. * GAP) * scale) as i32);
                let player = place.filter(|_| art.is_some()).and_then(|p| seat(p, &r, scale)).map(|(l, x, _)| (x, x + (l.width * scale) as i32));
                let words = words::place(&gaps, player, scale);
                let changed = shared.light.swap(light, Relaxed) != light;
                let moved = std::mem::replace(&mut *lock(&shared.place), place) != place;
                if std::mem::replace(&mut *lock(&shared.words_place), words) != words || moved || changed {
                    poke(&shared)
                }
            }
        }
        let Some(art) = art else { continue };
        if lock(&shared.cover).as_ref().map(|c| &c.url) != art.as_ref() {
            let cover = art.and_then(|url| {
                let picture = client.as_ref().and_then(|c| media::fetch_art_bytes(c, &url)).and_then(|b| image::load_from_memory(&b).ok());
                // One that can not be loaded is not asked for again and again.
                let rgba = picture.map(|p| p.thumbnail_exact(128, 128).into_rgba8()).unwrap_or_default();
                let tones = living::tones(&rgba);
                let best = tones.into_iter().map(|c| c.to_hsv()).max_by(|a, b| (a.1 * (0.3 + a.2)).total_cmp(&(b.1 * (0.3 + b.2))))?;
                let c = rust_glass::Color::from_hsv(best.0, if best.1 < 0.12 { 0. } else { best.1.clamp(0.45, 0.72) }, 0.95);
                Some(Cover { url, rgba, hue: [c.r, c.g, c.b] })
            });
            *lock(&shared.cover) = cover;
            poke(&shared)
        }
    }
    drop(automation);
    if com {
        unsafe { CoUninitialize() }
    }
}

/// Where the taskbar is, the pixels in a point, and its free parts.
fn find_gaps(automation: &IUIAutomation) -> Result<(RECT, f32, Vec<(i32, i32)>)> {
    let Some(bar) = taskbar() else { return Ok(Default::default()) };
    unsafe {
        let mut all = RECT::default();
        GetWindowRect(bar, &mut all)?;
        if all.right - all.left < all.bottom - all.top {
            // It stands on its side, with no room for words.
            return Ok((all, 1., Vec::new()));
        }
        let mut right = all.right;
        if let Ok(tray) = FindWindowExW(Some(bar), None, w!("TrayNotifyWnd"), None) {
            let mut r = RECT::default();
            if GetWindowRect(tray, &mut r).is_ok() && r.right > r.left {
                right = r.left
            }
        }
        let cache = automation.CreateCacheRequest()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
        let buttons = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        let found = automation.ElementFromHandle(bar)?.FindAllBuildCache(TreeScope_Descendants, &buttons, &cache)?;
        let mut taken = Vec::new();
        for n in 0..found.Length()? {
            let r = found.GetElement(n)?.CachedBoundingRectangle()?;
            if r.right > r.left && r.left < right {
                taken.push((r.left, r.right))
            }
        }
        // Without any button it is not known where they are.
        if taken.is_empty() {
            return Ok((all, 1., Vec::new()));
        }
        Ok((all, GetDpiForWindow(bar).max(96) as f32 / 96., gaps(all.left, right, taken)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Previous,
    Toggle,
    Next,
    Open,
}

/// Where everything is, in points from the left top of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    width: f32,
    height: f32,
}
impl Layout {
    fn new(room: f32, height: f32) -> Option<Self> {
        let room = room - 2. * GAP;
        let width = [WIDE, MEDIUM, SMALL].into_iter().find(|w| *w <= room)?;
        (height >= 28.).then_some(Self { width, height })
    }
    fn small(&self) -> bool {
        self.width <= SMALL
    }
    fn cover(&self) -> f32 {
        (self.height - 8.).min(32.)
    }
    fn buttons(&self) -> &'static [Part] {
        if self.width >= WIDE { &[Part::Previous, Part::Toggle, Part::Next] } else if self.small() { &[] } else { &[Part::Toggle] }
    }
    /// The left of button `n`, each 30 points wide and tall.
    fn button(&self, n: usize) -> f32 {
        self.width - 6. - 32. * (self.buttons().len() - n) as f32 + 2.
    }
    fn part(&self, x: f32, _y: f32) -> Part {
        if self.small() {
            return Part::Toggle;
        }
        (0..self.buttons().len()).find(|&n| (self.button(n) - 1. ..self.button(n) + 31.).contains(&x)).map_or(Part::Open, |n| self.buttons()[n])
    }
}

struct Pens {
    factory: ID2D1Factory,
    title: IDWriteTextFormat,
    artist: IDWriteTextFormat,
    /// The line that is sung, and what it means.
    line: IDWriteTextFormat,
    meaning: IDWriteTextFormat,
    write: IDWriteFactory,
}
impl Pens {
    fn new() -> Result<Self> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let plain = |size, weight| -> Result<IDWriteTextFormat> {
                let f = write.CreateTextFormat(w!("Segoe UI Variable Text"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let format = |size, weight| -> Result<IDWriteTextFormat> {
                let f = write.CreateTextFormat(w!("Segoe UI"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let dots = write.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
                Ok(f)
            };
            Ok(Self { title: format(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?, artist: format(11.5, DWRITE_FONT_WEIGHT_NORMAL)?, line: plain(14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?, meaning: plain(12., DWRITE_FONT_WEIGHT_NORMAL)?, factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, write })
        }
    }
}

struct Look<'a> {
    song: &'a Song,
    cover: Option<&'a Cover>,
    layout: Layout,
    /// Pixels in a point.
    scale: f32,
    light: bool,
    /// How far the pointer has lit it, and what it is on.
    hover: f32,
    part: Option<Part>,
}

/// A picture of premultiplied BGRA.
fn bitmap(t: &ID2D1RenderTarget, pixels: &[u8], side: u32) -> Result<ID2D1Bitmap> {
    let how = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96. };
    unsafe { t.CreateBitmap(D2D_SIZE_U { width: side, height: side }, Some(pixels.as_ptr().cast()), side * 4, &how) }
}

/// The cover at the size it is seen, with round corners.
fn rounded(cover: &Cover, side: u32, radius: f32, dim: f32) -> Vec<u8> {
    if cover.rgba.width() == 0 {
        return vec![0; (side * side * 4) as usize];
    }
    let small = image::imageops::resize(&cover.rgba, side, side, image::imageops::FilterType::Triangle);
    let half = side as f32 * 0.5;
    small.enumerate_pixels().flat_map(|(x, y, p)| {
        let q = [x, y].map(|v| ((v as f32 + 0.5 - half).abs() - (half - radius)).max(0.));
        let a = (radius + 0.5 - q[0].hypot(q[1])).clamp(0., 1.);
        let c = |n: usize| (p.0[n] as f32 * a * (1. - dim)) as u8;
        [c(2), c(1), c(0), (a * 255.) as u8]
    }).collect()
}

fn paint(t: &ID2D1RenderTarget, pens: &Pens, k: &Look) -> Result<()> {
    let s = k.scale;
    let ink = |a: f32| { let v = if k.light { 0.06 } else { 1. }; D2D1_COLOR_F { r: v, g: v, b: v, a } };
    let area = |x: f32, y: f32, w: f32, h: f32| D2D_RECT_F { left: x * s, top: y * s, right: (x + w) * s, bottom: (y + h) * s };
    let l = &k.layout;
    unsafe {
        let brush = |c: D2D1_COLOR_F| t.CreateSolidColorBrush(&c, None);
        let round = |r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F| -> Result<()> {
            t.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius * s, radiusY: radius * s }, &brush(c)?);
            Ok(())
        };
        // Nearly nothing, but clicks go through what is nothing at all.
        round(area(0., 0., l.width, l.height), 6., ink(0.008 + 0.075 * k.hover))?;
        if k.hover > 0.01 {
            let r = D2D1_ROUNDED_RECT { rect: area(0.5, 0.5, l.width - 1., l.height - 1.), radiusX: 5.5 * s, radiusY: 5.5 * s };
            t.DrawRoundedRectangle(&r, &brush(ink(0.07 * k.hover))?, s, None);
        }
        let side = l.cover();
        let top = (l.height - side) * 0.5;
        let left = if l.small() { (l.width - side) * 0.5 } else { 4. };
        let px = (side * s).round().max(1.) as u32;
        let at = D2D_RECT_F { left: (left * s).round(), top: (top * s).round(), right: (left * s).round() + px as f32, bottom: (top * s).round() + px as f32 };
        round(at, 5., ink(0.10))?;
        let dim = if l.small() { 0.55 * k.hover } else { 0. };
        if let Some(c) = k.cover {
            t.DrawBitmap(&bitmap(t, &rounded(c, px, 5. * s, dim), px)?, Some(&at), 1., D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
        }
        let icon = |part: Part, x: f32, y: f32, white: bool, seen: f32| -> Result<()> {
            let glyph = match part { Part::Previous => Icon::SkipBack, Part::Next => Icon::SkipForward, _ if k.song.playing => Icon::Pause, _ => Icon::Play };
            let px = (17. * s).round() as u32;
            let (mask, ..) = glyph.rasterize(px);
            let v = if k.light && !white { 0.1 } else { 1. };
            let pixels: Vec<u8> = mask.iter().flat_map(|m| { let c = (*m as f32 * v * seen) as u8; [c, c, c, (*m as f32 * seen) as u8] }).collect();
            let (x, y) = ((x * s - px as f32 * 0.5).round(), (y * s - px as f32 * 0.5).round());
            t.DrawBitmap(&bitmap(t, &pixels, px)?, Some(&D2D_RECT_F { left: x, top: y, right: x + px as f32, bottom: y + px as f32 }), 1., D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
            Ok(())
        };
        if l.small() {
            return if k.hover > 0.01 { icon(Part::Toggle, l.width * 0.5, l.height * 0.5, true, k.hover) } else { Ok(()) };
        }
        let from = left + side + 10.;
        let until = l.button(0) - 8.;
        let middle = l.height * 0.5 - 1.;
        for (text, format, y, h, a) in [(&k.song.title, &pens.title, middle - 16., 16., 1.), (&k.song.artist, &pens.artist, middle, 15., 0.66)] {
            let text: Vec<u16> = text.encode_utf16().collect();
            let r = D2D_RECT_F { left: 0., top: 0., right: until - from, bottom: h };
            // Laid out in points and enlarged, so it breaks at the same place everywhere.
            let words = pens.write.CreateTextLayout(&text, format, r.right, r.bottom)?;
            words.SetFontSize(format.GetFontSize() * s, DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
            words.SetMaxWidth(r.right * s)?;
            words.SetMaxHeight(r.bottom * s)?;
            t.DrawTextLayout(windows_numerics::Vector2 { X: from * s, Y: (y * s).round() }, &words, &brush(ink(a))?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        for (n, part) in l.buttons().iter().enumerate() {
            let x = l.button(n);
            if k.part == Some(*part) {
                round(area(x, l.height * 0.5 - 15., 30., 30.), 5., ink(0.12 * k.hover))?
            }
            icon(*part, x + 15., l.height * 0.5, false, 0.95)?
        }
        if k.song.duration_ms > 0 {
            let w = l.width - from - 8.;
            let done = (k.song.position_ms as f32 / k.song.duration_ms as f32).clamp(0., 1.);
            round(area(from, l.height - 3., w, 2.), 1., ink(0.14))?;
            let [r, g, b] = k.cover.map_or([0.8; 3], |c| c.hue);
            let shade = if k.light { 0.72 } else { 1. };
            if done > 0.004 {
                round(area(from, l.height - 3., w * done, 2.), 1., D2D1_COLOR_F { r: r * shade, g: g * shade, b: b * shade, a: 1. })?
            }
        }
    }
    Ok(())
}

/// Memory that both Direct2D and the desktop can draw from.
struct Canvas {
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    size: SIZE,
    target: ID2D1DCRenderTarget,
    #[cfg_attr(not(test), allow(dead_code))]
    bits: *mut u8,
}
impl Canvas {
    fn new(pens: &Pens, width: i32, height: i32) -> Result<Self> {
        unsafe {
            // It is small, and would have to come back from the graphics card anyway.
            let how = D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() };
            let target = pens.factory.CreateDCRenderTarget(&how)?;
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).inspect_err(|_| { let _ = DeleteDC(dc); })?;
            let old = SelectObject(dc, dib.into());
            Ok(Self { dc, dib, old, size: SIZE { cx: width, cy: height }, target, bits: bits.cast() })
        }
    }
    fn draw(&self, paint: impl FnOnce(&ID2D1RenderTarget) -> Result<()>) -> Result<()> {
        unsafe {
            self.target.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.size.cx, bottom: self.size.cy })?;
            let t: ID2D1RenderTarget = self.target.cast()?;
            t.BeginDraw();
            t.Clear(Some(&D2D1_COLOR_F::default()));
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let painted = paint(&t);
            t.EndDraw(None, None)?;
            painted
        }
    }
    /// How it looks over a taskbar of this gray.
    #[cfg(test)]
    fn picture(&self, under: f32) -> image::RgbImage {
        let raw = unsafe { std::slice::from_raw_parts(self.bits, (self.size.cx * self.size.cy * 4) as usize) };
        let flat = raw.chunks_exact(4).flat_map(|p| { let a = 1. - p[3] as f32 / 255.; [2, 1, 0].map(|n| (p[n] as f32 + under * a) as u8) }).collect();
        image::RgbImage::from_raw(self.size.cx as u32, self.size.cy as u32, flat).unwrap()
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct State {
    shared: Arc<Shared>,
    pens: Pens,
    layout: Option<(Layout, f32)>,
    shown: bool,
    /// From 0 to 1, how much of it has come in and how much the pointer has lit it.
    seen: f32,
    hover: f32,
    part: Option<Part>,
    pressed: Option<Part>,
    fading: bool,
    drawn: Option<(Song, Option<String>, Layout, i32, i32, Option<Part>, i32, i32, bool)>,
    still: bool,
    /// Why it is not there.
    why: &'static str,
}

fn draw_thread(shared: Arc<Shared>) {
    while !shared.ended.load(Relaxed) {
        // Explorer takes the window along when it starts anew, so there can be several one after the other.
        if let Some(bar) = taskbar() {
            if let Err(e) = run(&shared, bar) {
                crate::crash::record_error("taskbar", e.to_string());
                // It may work a little later.
                std::thread::sleep(Duration::from_secs(4))
            }
        }
        shared.window.store(0, Relaxed);
        shared.words_window.store(0, Relaxed);
        std::thread::sleep(Duration::from_millis(700));
    }
}

fn run(shared: &Arc<Shared>, bar: HWND) -> Result<()> {
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let (class, words_class) = (w!("MystifyTaskbarPlayer"), w!("MystifyTaskbarLyrics"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module, lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(words::proc), hInstance: module, lpszClassName: words_class, ..Default::default() });
        let mut animated = windows::core::BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animated).cast()), Default::default());
        let still = !animated.as_bool();
        let state = Box::new(State { shared: shared.clone(), pens: Pens::new()?, layout: None, shown: false, seen: 0., hover: 0., part: None, pressed: None, fading: false, drawn: None, still, why: "" });
        let words = Box::new(words::Words::new(shared.clone(), still)?);
        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = CreateWindowExW(style, class, w!("Mystify"), WS_POPUP, 0, 0, 1, 1, Some(bar), None, Some(module), None)?;
        let words_window = CreateWindowExW(style | WS_EX_TRANSPARENT, words_class, w!("Mystify lyrics"), WS_POPUP, 0, 0, 1, 1, Some(bar), None, Some(module), None).inspect_err(|_| {
            let _ = DestroyWindow(window);
        })?;
        let (state, words) = (Box::into_raw(state), Box::into_raw(words));
        SetWindowLongPtrW(window, GWLP_USERDATA, state as isize);
        SetWindowLongPtrW(words_window, GWLP_USERDATA, words as isize);
        shared.window.store(window.0 as isize, Relaxed);
        shared.words_window.store(words_window.0 as isize, Relaxed);
        SetTimer(Some(window), LOOK, 250, None);
        SetTimer(Some(words_window), LOOK, 250, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        for w in [window, words_window] {
            SetWindowLongPtrW(w, GWLP_USERDATA, 0);
            let _ = DestroyWindow(w);
        }
        drop((Box::from_raw(state), Box::from_raw(words)));
    }
    Ok(())
}

/// The player in the free part `place` of the taskbar `r`: its size, and where it belongs.
fn seat((left, right): (i32, i32), r: &RECT, scale: f32) -> Option<(Layout, i32, i32)> {
    let height = ((r.bottom - r.top) as f32 / scale - 8.).min(40.);
    let layout = Layout::new((right - left) as f32 / scale, height)?;
    // On the outer side of the free part, away from the icons.
    let inner = left > r.left + 4;
    let x = if inner { right - ((GAP + layout.width) * scale) as i32 } else { left + (GAP * scale) as i32 };
    Some((layout, x, r.top + ((r.bottom - r.top) as f32 - height * scale) as i32 / 2))
}

extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State;
        if state.is_null() {
            return DefWindowProcW(window, message, w, l);
        }
        let s = &mut *state;
        let part = |s: &State| s.layout.map(|(layout, scale)| layout.part((l.0 as i16) as f32 / scale, ((l.0 >> 16) as i16) as f32 / scale));
        match message {
            WM_APP => s.update(window),
            WM_TIMER if w.0 == LOOK => s.update(window),
            WM_TIMER => s.fade(window),
            WM_MOUSEMOVE => {
                if s.part.is_none() {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 });
                }
                let now = part(s);
                if s.part != now {
                    s.part = now;
                    s.fade(window)
                }
            }
            WM_MOUSELEAVE => {
                (s.part, s.pressed) = (None, None);
                s.fade(window)
            }
            WM_LBUTTONDOWN => s.pressed = part(s),
            WM_LBUTTONUP => {
                let now = part(s);
                if now.is_some() && s.pressed.take() == now {
                    tray::push(match now.unwrap() {
                        Part::Previous => tray::Command::Previous,
                        Part::Toggle => tray::Command::Toggle,
                        Part::Next => tray::Command::Next,
                        Part::Open => tray::Command::Show,
                    })
                }
            }
            WM_RBUTTONUP => tray::push(tray::Command::Show),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                PostQuitMessage(0)
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}

impl State {
    fn update(&mut self, window: HWND) {
        unsafe {
            if self.shared.ended.load(Relaxed) {
                let _ = DestroyWindow(window);
                return;
            }
            let song = lock(&self.shared.song).clone().filter(|_| self.shared.wanted());
            let place = if song.is_some() { self.place() } else { Err("") };
            let why = place.as_ref().err().copied().unwrap_or("");
            if why != self.why {
                self.why = why;
                crate::crash::record("taskbar", if why.is_empty() { "the player is there again" } else { why })
            }
            let place = place.ok();
            let show = place.is_some();
            if show != self.shown {
                self.shown = show;
                self.fade(window)
            }
            let (Some(song), Some((layout, scale, x, y))) = (song, place) else { return };
            // Someone else may have hidden or covered it.
            if self.drawn.is_some() && !IsWindowVisible(window).as_bool() {
                self.drawn = None
            }
            if let Some(bar) = taskbar() {
                stay_above(window, bar)
            }
            self.layout = Some((layout, scale));
            if let Err(e) = self.draw(window, song, layout, scale, x, y) {
                crate::crash::record_error("taskbar", &e.to_string());
            }
        }
    }

    /// The size that fits, the pixels in a point, and where it belongs, or why there is none.
    fn place(&self) -> std::result::Result<(Layout, f32, i32, i32), &'static str> {
        let (_, r, scale) = open_bar()?;
        let place = (*lock(&self.shared.place)).ok_or("the free part of the taskbar is not known")?;
        seat(place, &r, scale).map(|(l, x, y)| (l, scale, x, y)).ok_or("no room on the taskbar")
    }

    fn fade(&mut self, window: HWND) {
        let (seen, hover) = (f32::from(self.shown), f32::from(self.part.is_some()));
        let near = |now: f32, goal: f32, step: f32| if now < goal { (now + step).min(goal) } else { (now - step).max(goal) };
        let step = if self.still { 1. } else { 0.1 };
        (self.seen, self.hover) = (near(self.seen, seen, step), near(self.hover, hover, step * 1.5));
        let moving = self.seen != seen || self.hover != hover;
        unsafe {
            if moving != self.fading {
                self.fading = moving;
                if moving { SetTimer(Some(window), FADE, 16, None); } else { let _ = KillTimer(Some(window), FADE); }
            }
            if self.seen <= 0. {
                let _ = ShowWindow(window, SW_HIDE);
                self.drawn = None;
                return;
            }
        }
        let Some((layout, scale)) = self.layout else { return };
        let song = lock(&self.shared.song).clone().or_else(|| self.drawn.as_ref().map(|d| d.0.clone()));
        let at = self.place().ok().map(|p| (p.2, p.3)).or_else(|| self.drawn.as_ref().map(|d| (d.3, d.4)));
        if let (Some(song), Some((x, y))) = (song, at) {
            let _ = self.draw(window, song, layout, scale, x, y);
        }
    }

    fn draw(&mut self, window: HWND, song: Song, layout: Layout, scale: f32, x: i32, y: i32) -> Result<()> {
        let cover = lock(&self.shared.cover).clone().filter(|c| song.art.as_ref() == Some(&c.url));
        let light = self.shared.light.load(Relaxed);
        // The line only moves by whole pixels.
        let mut key = song.clone();
        key.position_ms = song.position_ms * 600 / song.duration_ms.max(1);
        let now = (key, cover.as_ref().map(|c| c.url.clone()), layout, x, y, self.part, (self.hover * 100.) as i32, (self.seen * 100.) as i32, light);
        if self.drawn.as_ref() == Some(&now) || self.seen <= 0. {
            return Ok(());
        }
        let size = SIZE { cx: (layout.width * scale).round() as i32, cy: (layout.height * scale).round() as i32 };
        let canvas = Canvas::new(&self.pens, size.cx, size.cy)?;
        let look = Look { song: &song, cover: cover.as_ref(), layout, scale, light, hover: self.hover, part: self.part };
        canvas.draw(|t| paint(t, &self.pens, &look))?;
        show(window, &canvas, x, y, self.seen)?;
        if self.drawn.as_ref().is_none_or(|d| (&d.0.title, &d.0.artist) != (&song.title, &song.artist)) {
            let name = HSTRING::from(format!("Mystify: {} ({})", song.title, song.artist));
            let _ = unsafe { SetWindowTextW(window, PCWSTR(name.as_ptr())) };
        }
        self.drawn = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_the_free_place() {
        let at = |left, right, taken| free(&gaps(left, right, taken), 230);
        // Icons in the middle, a clock on the right.
        assert_eq!(at(0, 1577, vec![(900, 940), (810, 850), (850, 900)]), Some((0, 810)));
        assert_eq!(gaps(0, 1577, vec![(900, 940), (810, 900)]), [(0, 810), (940, 1577)]);
        // Icons on the left.
        assert_eq!(at(0, 1577, vec![(0, 60), (60, 700)]), Some((700, 1577)));
        // Hardly any room: the largest that is left.
        assert_eq!(at(0, 1000, vec![(0, 40), (100, 960)]), Some((40, 100)));
        assert_eq!(at(0, 1000, vec![(0, 1000)]), None);
        assert_eq!(at(1920, 3500, vec![(2700, 2900)]), Some((1920, 2700)));
    }
    #[test]
    fn its_size_follows_the_room() {
        let width = |room| Layout::new(room, 40.).map(|l| l.width);
        assert_eq!((width(800.), width(300.), width(100.), width(50.)), (Some(WIDE), Some(MEDIUM), Some(SMALL), None));
        let wide = Layout::new(800., 40.).unwrap();
        assert_eq!([20., 120., 246., 278., 310.].map(|x| wide.part(x, 20.)), [Part::Open, Part::Open, Part::Previous, Part::Toggle, Part::Next]);
        assert_eq!(Layout::new(100., 40.).unwrap().part(20., 20.), Part::Toggle);
    }
    #[test]
    #[ignore = "shows itself on the taskbar for a few seconds"]
    fn it_comes_and_goes_on_the_real_taskbar() {
        let bar = Bar::new();
        let song = Song { title: "Mystify".into(), artist: "Teste do player".into(), playing: true, position_ms: 40, duration_ms: 100, ..Default::default() };
        let wait = |seconds: f32, done: &dyn Fn() -> bool| {
            let from = Instant::now();
            while !done() && from.elapsed().as_secs_f32() < seconds {
                std::thread::sleep(Duration::from_millis(50))
            }
            done()
        };
        let line = |from: u64, text: &str, meaning: &str| {
            let half = text.find(' ').unwrap() as u32;
            Line { from, until: from + 1300, text: text.into(), translation: Some(meaning.into()), words: vec![(0, half, from, from + 500), (half + 1, text.len() as u32, from + 500, from + 1300)] }
        };
        let lines = Arc::new((0..12u64).map(|n| if n % 2 == 0 { line(n * 1500, "Tell me how many roads it takes", "Me diz quantas estradas ainda faltam") } else { line(n * 1500, "Only the rain", "Só a chuva") }).collect::<Vec<_>>());
        bar.show(Some(song), Some(Verse { lines, ms: 0., at: Instant::now(), playing: true }), 0);
        let window = || HWND(bar.0.window.load(Relaxed) as _);
        let seen = || unsafe { !window().is_invalid() && IsWindowVisible(window()).as_bool() };
        assert!(wait(6., &seen), "free {:?}, or is something on the whole screen?", *lock(&bar.0.place));
        std::thread::sleep(Duration::from_millis(900));
        let (mut mine, mut all) = (RECT::default(), RECT::default());
        unsafe {
            GetWindowRect(window(), &mut mine).unwrap();
            GetWindowRect(taskbar().unwrap(), &mut all).unwrap();
        }
        println!("{mine:?} on {all:?}, free {:?}", *lock(&bar.0.place));
        let words = HWND(bar.0.words_window.load(Relaxed) as _);
        let mut its = RECT::default();
        unsafe { GetWindowRect(words, &mut its).unwrap() };
        println!("lyrics {its:?}, free {:?}", *lock(&bar.0.words_place));
        assert!(unsafe { IsWindowVisible(words).as_bool() } == lock(&bar.0.words_place).is_some());
        assert!(its.left >= mine.right || its.right <= mine.left, "side by side");
        std::thread::sleep(Duration::from_millis(std::env::var("STAY").map_or(0, |s| s.parse().unwrap())));
        assert!(mine.top >= all.top && mine.bottom <= all.bottom && mine.left >= all.left);
        // While the app is open and used, nothing is there. No window is not covered either.
        let song = lock(&bar.0.song).clone();
        let verse = lock(&bar.0.verse).clone();
        bar.show(song.clone(), verse.clone(), 1);
        assert!(wait(3., &|| !seen() && unsafe { !IsWindowVisible(words).as_bool() }));
        bar.show(song, verse, 0);
        assert!(wait(3., &seen));
        bar.show(None, None, 0);
        assert!(wait(3., &|| !seen()));
        let gone = window();
        drop(bar);
        assert!(wait(3., &|| unsafe { !IsWindow(Some(gone)).as_bool() }));
    }
    #[test]
    #[ignore = "writes pictures to LAB_OUT"]
    fn pictures() {
        let out = std::path::PathBuf::from(std::env::var_os("LAB_OUT").unwrap());
        let rgba = image::RgbaImage::from_fn(128, 128, |x, y| image::Rgba([200, (x * 2) as u8, (y * 2) as u8, 255]));
        let cover = Cover { url: String::new(), rgba, hue: [0.9, 0.4, 0.42] };
        let song = |title: &str| Song { title: title.into(), artist: "Shaker, Azee, COBRA".into(), playing: true, position_ms: 43, duration_ms: 100, ..Default::default() };
        let pens = Pens::new().unwrap();
        for (name, room, scale, light, hover, title) in [("wide", 800., 2., false, 0., "Taste of the Divine"), ("hover", 800., 2., false, 1., "A very long title that has no room at all"), ("medium", 300., 2., false, 0., "Taste of the Divine"), ("small", 90., 2., false, 1., ""), ("light", 800., 2., true, 1., "Taste of the Divine"), ("one", 800., 1., false, 0., "Taste of the Divine")] {
            let layout = Layout::new(room, 40.).unwrap();
            let c = Canvas::new(&pens, (layout.width * scale) as i32, (layout.height * scale) as i32).unwrap();
            c.draw(|t| paint(t, &pens, &Look { song: &song(title), cover: Some(&cover), layout, scale, light, hover, part: Some(Part::Toggle) })).unwrap();
            c.picture(if light { 238. } else { 14. }).save(out.join(format!("bar-{name}.png"))).unwrap();
        }
    }
}
