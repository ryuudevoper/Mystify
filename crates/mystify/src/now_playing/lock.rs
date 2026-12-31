//! The song over the lock screen and the screen saver: cover and controls at the left, the lyrics
//! at the right. Off unless asked for, because everyone who passes by can see and use it.
use super::*;
use objc2::runtime::NSObject;
use objc2_app_kit::{
    NSCell, NSFontAttributeName, NSForegroundColorAttributeName, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
};
use objc2_foundation::{
    NSArray, NSDistributedNotificationCenter, NSMutableAttributedString, NSNotification, NSNotificationSuspensionBehavior, NSNumber, NSRange,
};

/// Between the cover and the lyrics.
const GAP: f64 = 72.;
/// Below the cover: names, time and buttons.
const DECK: f64 = 136.;
/// Letters that are still to be sung.
const DIM: f64 = 0.24;
/// Where macOS puts notifications over the lock screen. The lock screen itself is at 300.
const OVER_LOCK: i32 = 400;

struct Line {
    label: Retained<NSTextField>,
    middle: f64,
    words: Vec<sung::Word>,
}

struct Sheet {
    /// Darkens the whole screen. Clicks go through it, to the user and the password.
    back: Retained<NSPanel>,
    /// Stands in the middle, and only what is drawn there takes clicks.
    panel: Retained<NSPanel>,
    card: Card,
    view: Retained<NSView>,
    /// Holds all lines and moves behind `view`.
    roll: Retained<NSView>,
    /// Says why there are no lines.
    note: Retained<NSTextField>,
    lines: Vec<Line>,
    /// The lyrics the lines were made from.
    of: Option<Arc<Page>>,
    now: Option<usize>,
    size: f64,
}

#[derive(Clone, Copy, Default)]
struct Covered {
    locked: Option<Instant>,
    saver: bool,
}

thread_local! {
    static WATCHER: RefCell<Option<Retained<Watcher>>> = const { RefCell::new(None) };
    static COVERED: Cell<Covered> = Cell::new(Covered::default());
    static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
    static TICK: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    impl Watcher {
        #[unsafe(method(mystifyCovered:))]
        fn covered(&self, news: &NSNotification) {
            let mut c = COVERED.get();
            match news.name().to_string().as_str() {
                "com.apple.screenIsLocked" => c.locked = Some(Instant::now()),
                "com.apple.screenIsUnlocked" => c.locked = None,
                "com.apple.screensaver.didstart" => c.saver = true,
                _ => c.saver = false,
            }
            COVERED.set(c);
            place();
            tray::wake()
        }
    }
);

/// Listens for the lock screen and the screen saver while the setting is on.
fn listen(on: bool) {
    let center = NSDistributedNotificationCenter::defaultCenter();
    WATCHER.with_borrow_mut(|w| match (on, w.is_some()) {
        (true, false) => {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let watcher: Retained<Watcher> = unsafe { msg_send![Watcher::alloc(mtm), init] };
            for name in ["com.apple.screenIsLocked", "com.apple.screenIsUnlocked", "com.apple.screensaver.didstart", "com.apple.screensaver.didstop"] {
                // Else they would wait until Mystify is in front again.
                unsafe {
                    center.addObserver_selector_name_object_suspensionBehavior(
                        &watcher,
                        sel!(mystifyCovered:),
                        Some(&NSString::from_str(name)),
                        None,
                        NSNotificationSuspensionBehavior::DeliverImmediately,
                    )
                }
            }
            *w = Some(watcher)
        }
        (false, true) => {
            if let Some(watcher) = w.take() {
                unsafe { center.removeObserver_name_object(&watcher, None, None) }
            }
            COVERED.set(Covered::default())
        }
        _ => {}
    })
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsAsleep(display: u32) -> i32;
    fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
}

/// Whether macOS says that the screen is locked.
fn still_locked() -> bool {
    let Some(session) = (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }) else { return true };
    let locked: Option<Retained<NSNumber>> = unsafe { msg_send![&*session, objectForKey: &*NSString::from_str("CGSSessionScreenIsLocked")] };
    locked.is_some_and(|l| l.boolValue())
}

/// Lifts a window over the lock screen. There is no public way, so the functions are looked up and
/// the window just stays below the lock screen on a macOS without them.
fn lift(window: isize) -> bool {
    type Connection = unsafe extern "C" fn() -> i32;
    type Create = unsafe extern "C" fn(i32, i32, i32) -> i32;
    type Level = unsafe extern "C" fn(i32, i32, i32) -> i32;
    type Show = unsafe extern "C" fn(i32, *const AnyObject) -> i32;
    type Add = unsafe extern "C" fn(i32, i32, *const AnyObject, i32) -> i32;
    thread_local! {
        static SPACE: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    }
    unsafe {
        let lib = libc::dlopen(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(), libc::RTLD_LAZY);
        if lib.is_null() {
            return false;
        }
        let find = |name: &std::ffi::CStr| Some(libc::dlsym(lib, name.as_ptr())).filter(|f| !f.is_null());
        let (Some(connection), Some(create), Some(level), Some(show), Some(add)) = (
            find(c"SLSMainConnectionID"),
            find(c"SLSSpaceCreate"),
            find(c"SLSSpaceSetAbsoluteLevel"),
            find(c"SLSShowSpaces"),
            find(c"SLSSpaceAddWindowsAndRemoveFromSpaces"),
        ) else {
            return false;
        };
        let (connection, create, level, show, add) = (
            std::mem::transmute::<*mut libc::c_void, Connection>(connection),
            std::mem::transmute::<*mut libc::c_void, Create>(create),
            std::mem::transmute::<*mut libc::c_void, Level>(level),
            std::mem::transmute::<*mut libc::c_void, Show>(show),
            std::mem::transmute::<*mut libc::c_void, Add>(add),
        );
        let numbers = |n: isize| NSArray::from_retained_slice(&[NSNumber::new_isize(n)]);
        let (c, space) = SPACE.get().unwrap_or_else(|| {
            let c = connection();
            let space = create(c, 1, 0);
            level(c, space, OVER_LOCK);
            show(c, Retained::as_ptr(&numbers(space as isize)).cast());
            SPACE.set(Some((c, space)));
            (c, space)
        });
        // What this returns says nothing, it is the same when it works.
        add(c, space, Retained::as_ptr(&numbers(window)).cast(), 7);
        space != 0
    }
}

/// Where cover and lyrics stand on a screen: from side to side, below the clock and above the user
/// and the password.
fn stage(screen: NSRect) -> NSRect {
    let (w, h) = (screen.size.width, screen.size.height);
    at(screen.origin.x + w * 0.06, screen.origin.y + h * 0.22, w * 0.88, h * 0.52)
}

/// `words` in white, as far as they are sung at `ms`. Nothing else is dim in a line without times.
fn sung_text(words: &str, translation: Option<&str>, size: f64, lit: Option<(&[sung::Word], u64, bool)>) -> Retained<NSMutableAttributedString> {
    let whole = translation.map_or(words.to_owned(), |t| format!("{words}\n{t}"));
    let out = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &NSString::from_str(&whole));
    // AppKit counts in UTF-16.
    let units = |to: usize| whole[..to].encode_utf16().count();
    let range = |from: usize, to: usize| NSRange::new(units(from), units(to) - units(from));
    let style = NSMutableParagraphStyle::new();
    style.setAlignment(NSTextAlignment::Center);
    let white = |a: f64| NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., a);
    unsafe {
        out.addAttribute_value_range(NSParagraphStyleAttributeName, &style, range(0, whole.len()));
        out.addAttribute_value_range(NSFontAttributeName, &NSFont::boldSystemFontOfSize(size), range(0, words.len()));
        out.addAttribute_value_range(NSForegroundColorAttributeName, &white(1.), range(0, whole.len()));
        if translation.is_some() {
            out.addAttribute_value_range(NSFontAttributeName, &NSFont::systemFontOfSize(size * 0.55), range(words.len(), whole.len()));
            out.addAttribute_value_range(NSForegroundColorAttributeName, &white(0.76), range(words.len(), whole.len()))
        }
        for w in lit.iter().flat_map(|l| l.0) {
            let (_, ms, at_once) = lit.unwrap_or_default();
            out.addAttribute_value_range(NSForegroundColorAttributeName, &white(light(w, ms, at_once)), range(w.start, w.end))
        }
    }
    out
}

/// How bright a word is at `ms`: at once, or more and more while it is sung.
fn light(w: &sung::Word, ms: u64, at_once: bool) -> f64 {
    let part = if at_once { (ms >= w.from) as u64 as f64 } else { ms.saturating_sub(w.from) as f64 / (w.until - w.from).max(1) as f64 };
    DIM + (1. - DIM) * part.min(1.)
}

/// How bright a line is that stands `off` lines from the one being sung.
fn shade(off: usize) -> f64 {
    [1., 0.5, 0.36, 0.22][off.min(3)]
}

/// Black that is as dense as told at these steps, from top to bottom.
fn gradient(frame: NSRect, steps: &[(f64, f64)]) -> Retained<AnyObject> {
    let colors: Vec<_> = steps.iter().map(|s| NSColor::colorWithWhite_alpha(0., s.1).CGColor()).collect();
    let colors: Vec<&AnyObject> = colors.iter().map(|c| unsafe { &*std::ptr::from_ref(&**c).cast() }).collect();
    let stops: Vec<_> = steps.iter().map(|s| NSNumber::new_f64(s.0)).collect();
    unsafe {
        let layer: Retained<AnyObject> = msg_send![objc2::class!(CAGradientLayer), layer];
        let _: () = msg_send![&*layer, setFrame: frame];
        let _: () = msg_send![&*layer, setColors: &*NSArray::from_slice(&colors)];
        let _: () = msg_send![&*layer, setLocations: &*NSArray::from_retained_slice(&stops)];
        layer
    }
}

/// A soft shadow behind what `v` shows, for any wallpaper.
fn shadow(v: &NSView) {
    v.setWantsLayer(true);
    unsafe {
        let layer: *mut AnyObject = msg_send![v, layer];
        let _: () = msg_send![layer, setShadowOpacity: 0.55f32];
        let _: () = msg_send![layer, setShadowRadius: 7f64];
        let _: () = msg_send![layer, setShadowOffset: NSSize::new(0., 0.)];
    }
}

impl Sheet {
    fn new(mtm: MainThreadMarker, screen: NSRect) -> Self {
        let back = overlay(mtm, screen);
        // Above the screen saver, where `lift` finds nothing.
        back.setLevel(1001);
        back.setIgnoresMouseEvents(true);
        let shade = ground(mtm, NSRect::new(NSPoint::new(0., 0.), screen.size));
        shade.setWantsLayer(true);
        // Little, because the clock and the user lie below it. Shadows do the rest on a bright wallpaper.
        paint(&shade, &NSColor::colorWithWhite_alpha(0., 0.26));
        back.setContentView(Some(&shade));
        let frame = stage(screen);
        let panel = overlay(mtm, frame);
        panel.setLevel(1002);
        let root = ground(mtm, NSRect::new(NSPoint::new(0., 0.), frame.size));
        let side = (frame.size.height - DECK).min(frame.size.width * 0.36);
        let card = Card::new(mtm, Shape::Lock(side));
        card.view.setFrameOrigin(NSPoint::new(0., (frame.size.height - side - DECK) * 0.5));
        shadow(&card.view);
        root.addSubview(&card.view);
        let area = at(side + GAP, 0., frame.size.width - side - GAP, frame.size.height);
        let view = Retained::into_super(ground(mtm, area));
        // Lines come and go softly at the top and the bottom.
        view.setWantsLayer(true);
        let mask = gradient(view.bounds(), &[(0., 0.), (0.2, 1.), (0.8, 1.), (1., 0.)]);
        unsafe {
            let layer: *mut AnyObject = msg_send![&*view, layer];
            let _: () = msg_send![layer, setMask: &*mask];
        }
        let roll = Retained::into_super(ground(mtm, view.bounds()));
        roll.setWantsLayer(true);
        view.addSubview(&roll);
        let note = label(mtm, &view, at(0., area.size.height * 0.5 - 14., area.size.width, 28.), 20., true, true);
        root.addSubview(&view);
        panel.setContentView(Some(&root));
        Self { back, panel, card, view, roll, note, lines: Vec::new(), of: None, now: None, size: 0. }
    }

    fn song(&mut self, now: &Now) {
        self.card.song(now);
        let size = (self.view.bounds().size.width * 0.05).clamp(20., 64.) * now.lyric_scale;
        let same = match (&self.of, &now.lyrics) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same || size != self.size {
            (self.of, self.size) = (now.lyrics.clone(), size);
            self.lay(now)
        }
        self.note.setHidden(!self.lines.is_empty());
        self.note.setStringValue(&NSString::from_str(if now.loading { tr("Loading lyrics…") } else { tr("No lyrics found for this track.") }));
        self.sing(now)
    }

    fn lay(&mut self, now: &Now) {
        for l in self.lines.drain(..) {
            l.label.removeFromSuperview()
        }
        self.now = None;
        let mtm = self.roll.mtm();
        let Some(Page::Lyrics(l)) = self.of.as_deref() else { return };
        let room = self.view.bounds().size.width;
        let width = room * 0.9;
        let mut y = 0.;
        for (n, line) in l.lines.iter().enumerate() {
            let text = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
            text.setSelectable(false);
            text.setAttributedStringValue(&sung_text(&line.words, translation(line), self.size, None));
            let height = text.cell().map_or(self.size * 1.3, |c: Retained<NSCell>| c.cellSizeForBounds(at(0., 0., width, 10_000.)).height);
            text.setFrame(at((room - width) * 0.5, y, width, height));
            shadow(&text);
            text.setAlphaValue(shade(3));
            self.roll.addSubview(&text);
            let words = sung::words(line, sung::interval(l, n, now.duration_ms));
            self.lines.push(Line { label: text, middle: y + height * 0.5, words });
            y += height + self.size * 0.6
        }
        self.roll.setFrameSize(NSSize::new(room, y))
    }

    /// Lights up what is sung and brings its line to the middle.
    fn sing(&mut self, now: &Now) {
        let Some(Page::Lyrics(l)) = self.of.as_deref() else { return };
        if self.lines.is_empty() {
            return;
        }
        let ms = now.ms().saturating_add_signed(now.offset);
        let (n, timed) = line_at(l, ms, now.duration_ms);
        let n = usize::try_from(n).ok();
        let first = self.now.is_none();
        if self.now != n || first {
            if let Some(old) = self.now.filter(|_| timed) {
                let line = &l.lines[old];
                self.lines[old].label.setAttributedStringValue(&sung_text(&line.words, translation(line), self.size, None))
            }
            self.now = n;
            let middle = self.view.bounds().size.height * 0.5;
            let to = n.unwrap_or(0);
            let move_all = || {
                self.roll.setFrameOrigin(NSPoint::new(0., middle - self.lines[to].middle));
                for (i, l) in self.lines.iter().enumerate() {
                    let off = i.abs_diff(to) + n.is_none() as usize;
                    l.label.setAlphaValue(if timed { shade(off) } else { 0.8 })
                }
            };
            NSAnimationContext::beginGrouping();
            let ctx = NSAnimationContext::currentContext();
            ctx.setDuration(if first || now.still { 0. } else { 0.45 });
            ctx.setAllowsImplicitAnimation(true);
            move_all();
            NSAnimationContext::endGrouping();
        }
        if let Some(n) = n.filter(|_| timed && now.lyric_mode != LyricMode::Line) {
            let (line, shown) = (&l.lines[n], &self.lines[n]);
            let lit = (&shown.words[..], ms, now.lyric_mode == LyricMode::Word);
            shown.label.setAttributedStringValue(&sung_text(&line.words, translation(line), self.size, Some(lit)))
        }
    }
}

fn translation(line: &lyrics::LyricLine) -> Option<&str> {
    line.translation.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

pub fn shown() -> bool {
    SHEET.with_borrow(|s| s.is_some())
}

/// Puts the sheet up or takes it away.
fn place() {
    let c = COVERED.get();
    let wanted = (c.locked.is_some() || c.saver) && NOW.with_borrow(|n| !n.uri.is_empty());
    if wanted == shown() {
        return;
    }
    if !wanted {
        if let Some(s) = SHEET.take() {
            s.panel.orderOut(None);
            s.back.orderOut(None)
        }
        if let Some(t) = TICK.take() {
            t.invalidate()
        }
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    // The first is the one with the menu bar, where the password is asked for.
    let Some(screen) = NSScreen::screens(mtm).firstObject() else { return };
    let mut sheet = Sheet::new(mtm, screen.frame());
    NOW.with_borrow(|now| sheet.song(now));
    for panel in [&sheet.back, &sheet.panel] {
        panel.orderFrontRegardless();
        if !lift(panel.windowNumber()) {
            log::warn!("this macOS does not let the song stand over the lock screen")
        }
    }
    SHEET.set(Some(sheet));
    let count = Cell::new(0u32);
    let tick = block2::RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        count.set(count.get().wrapping_add(1));
        // A missed notification must not leave the song on top of everything.
        let c = COVERED.get();
        if count.get() % 60 == 0 && c.locked.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) && !still_locked() {
            COVERED.set(Covered { locked: None, ..c });
            return place();
        }
        if unsafe { CGDisplayIsAsleep(CGMainDisplayID()) } != 0 {
            return;
        }
        NOW.with_borrow(|now| {
            SHEET.with_borrow_mut(|s| {
                let Some(s) = s else { return };
                if now.playing {
                    s.sing(now)
                }
                if count.get() % 6 == 0 {
                    s.card.time(now)
                }
            })
        })
    });
    TICK.set(Some(unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1. / 30., true, &tick) }))
}

/// Follows the setting and the song.
pub fn sync(on: bool) {
    listen(on);
    place()
}

pub fn show_song(now: &Now) {
    SHEET.with_borrow_mut(|s| if let Some(s) = s { s.song(now) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_leaves_the_clock_and_the_password_free() {
        for (w, h) in [(1512., 982.), (2560., 1440.), (1280., 800.)] {
            let p = stage(at(0., 0., w, h));
            assert!(p.origin.y >= h * 0.21 && p.origin.y + p.size.height <= h * 0.75);
            assert!((p.origin.x * 2. + p.size.width - w).abs() < 0.01);
        }
    }

    #[test]
    fn words_light_up_while_they_are_sung() {
        let line = lyrics::LyricLine { start_ms: 1000, words: "è so 春".into(), ..Default::default() };
        let words = sung::words(&line, 3000);
        assert_eq!(light(&words[0], 0, false), DIM);
        assert_eq!(light(words.last().unwrap(), 9000, false), 1.);
        let half = (words[1].from + words[1].until) / 2;
        assert!((DIM + 0.1..0.95).contains(&light(&words[1], half, false)));
        assert_eq!(light(&words[1], half, true), 1.);
        // Letters of more than one byte must not break the ranges.
        assert_eq!(sung_text(&line.words, Some("ciao 🎵"), 20., Some((&words, half, false))).length(), 14);
    }
}

/// `MYSTIFY_LOCK_PREVIEW=<png>`: draws the sheet with a made-up song into `.front.png` and
/// `.back.png`, without locking the screen.
#[cfg(feature = "lab")]
pub fn preview() {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_foundation::NSDictionary;
    let Some(path) = std::env::var_os("MYSTIFY_LOCK_PREVIEW") else { return };
    let mtm = MainThreadMarker::new().expect("the main thread");
    let _ = NSApplication::sharedApplication(mtm);
    let words = ["The kettle clicks, the windows shine", "I leave the hallway light behind", "The road is thin, the hour is late", "The river doesn't mind the wait, and neither do I tonight", "It's a long way down to water", "A long way down to you"];
    let lines = words.iter().enumerate().map(|(n, w)| lyrics::LyricLine { start_ms: n as u64 * 4000, words: (*w).into(), ..Default::default() }).collect();
    let page = Page::Lyrics(lyrics::Lyrics { sync_type: "LINE_SYNCED".into(), lines, ..Default::default() });
    let cover = std::env::var_os("MYSTIFY_LOCK_COVER").and_then(|p| std::fs::read(p).ok());
    let now = Now {
        uri: "preview".into(),
        title: "Long Way Down to Water".into(),
        artist: "Harbour Lights".into(),
        playing: true,
        duration_ms: 24_000,
        position: Some((13_600, Instant::now())),
        lyrics: Some(Arc::new(page)),
        cover: cover.and_then(|b| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&b))),
        still: true,
        lyric_scale: 1.,
        ..Default::default()
    };
    let screen = NSScreen::screens(mtm).firstObject().map_or(at(0., 0., 1512., 982.), |s| s.frame());
    let mut sheet = Sheet::new(mtm, screen);
    sheet.song(&now);
    sheet.panel.setAlphaValue(0.);
    sheet.panel.orderFrontRegardless();
    println!("lifted: {}", lift(sheet.panel.windowNumber()));
    for (panel, end) in [(&sheet.panel, "front.png"), (&sheet.back, "back.png")] {
        let root = panel.contentView().expect("a view");
        let image: Retained<NSBitmapImageRep> = root.bitmapImageRepForCachingDisplayInRect(root.bounds()).expect("a picture");
        root.cacheDisplayInRect_toBitmapImageRep(root.bounds(), &image);
        let png = unsafe { image.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.expect("a PNG");
        std::fs::write(PathBuf::from(&path).with_extension(end), png.to_vec()).expect("a file")
    }
    // The way from the news of macOS to the sheet and back. This one only says that a screen saver
    // ended, so nothing else on the Mac takes notice.
    drop(sheet);
    NOW.set(now);
    listen(true);
    COVERED.set(Covered { saver: true, ..Default::default() });
    place();
    assert!(shown(), "the sheet comes up");
    let center = NSDistributedNotificationCenter::defaultCenter();
    unsafe {
        center.postNotificationName_object_userInfo_deliverImmediately(&NSString::from_str("com.apple.screensaver.didstop"), None, None, true);
        let until: Retained<AnyObject> = msg_send![objc2::class!(NSDate), dateWithTimeIntervalSinceNow: 0.7f64];
        let run: Retained<AnyObject> = msg_send![objc2::class!(NSRunLoop), currentRunLoop];
        let _: () = msg_send![&*run, runUntilDate: &*until];
    }
    assert!(!shown() && TICK.with_borrow(|t| t.is_none()), "and goes away again");
    println!("shown and hidden");
    std::process::exit(0)
}
