//! The line that is sung and what it means, on the free part of the taskbar. It has no
//! background, and the pointer goes through it.
use super::*;

/// In points.
const LEAST: f32 = 150.;
const ROOMY: f32 = 230.;
const MOST: f32 = 560.;
const EDGE: f32 = 18.;
/// How far a line comes from, and how long it and the one before it take.
const STEP: f32 = 12.;
const ENTERS: f32 = 0.28;
const LEAVES: f32 = 0.20;
const LATER: f32 = 0.04;
/// A line is there a little before the voice.
const EARLY: u64 = 220;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub from: u64,
    pub until: u64,
    pub text: String,
    pub translation: Option<String>,
    /// First and last UTF-16 unit of the words, and when they are sung.
    pub words: Vec<(u32, u32, u64, u64)>,
}

/// The lines of a song, and how far it is.
#[derive(Clone, Debug)]
pub struct Verse {
    pub lines: Arc<Vec<Line>>,
    pub ms: f64,
    pub at: Instant,
    pub playing: bool,
}
impl Verse {
    pub fn now(&self) -> u64 {
        (self.ms + if self.playing { self.at.elapsed().as_secs_f64() * 1000. } else { 0. }) as u64
    }
    /// The player tells its position in small steps. Small differences go away smoothly.
    pub fn after(mut self, before: Option<&Verse>) -> Self {
        if let Some(b) = before.filter(|b| Arc::ptr_eq(&b.lines, &self.lines) && b.playing && self.playing) {
            let shown = b.ms + self.at.saturating_duration_since(b.at).as_secs_f64() * 1000.;
            let off = self.ms - shown;
            if off.abs() < 250. {
                self.ms = shown + off * 0.2
            }
        }
        self
    }
}

/// The line to show now. None while nobody sings for a while.
fn line_at(lines: &[Line], now: u64) -> Option<usize> {
    let mut n = lines.partition_point(|l| l.from <= now + EARLY).checked_sub(1)?;
    // The last word of the one before still sounds.
    if lines[n].from > now && n > 0 && lines[n - 1].until > now + 40 {
        n -= 1
    }
    let next = lines.get(n + 1).map_or(u64::MAX, |l| l.from);
    (now < lines[n].until + 1200 || next < now + 2500).then_some(n)
}

/// Where the line goes: the free part that is furthest to the right and has room, beside the player.
pub(super) fn place(gaps: &[(i32, i32)], player: Option<(i32, i32)>, scale: f32) -> Option<(i32, i32)> {
    let mut rest = Vec::new();
    for &(a, b) in gaps {
        match player.filter(|p| p.0 < b && p.1 > a) {
            Some(p) => rest.extend([(a, p.0), (p.1, b)]),
            None => rest.push((a, b)),
        }
    }
    let margin = (GAP * 1.5 * scale) as i32;
    let rest: Vec<(i32, i32)> = rest.into_iter().map(|(a, b)| (a + margin, b - margin)).collect();
    let wide = |g: &&(i32, i32)| (g.1 - g.0) as f32 / scale;
    let best = rest.iter().rev().find(|g| wide(g) >= ROOMY).or_else(|| rest.iter().filter(|g| wide(g) >= LEAST).max_by_key(|g| g.1 - g.0))?;
    Some((best.0.max(best.1 - (MOST * scale) as i32), best.1))
}

/// A line set in type, in pixels.
struct Laid {
    source: usize,
    n: usize,
    main: IDWriteTextLayout,
    size: (f32, f32),
    /// When each word is sung, and from where to where it goes.
    spans: Vec<(u64, u64, f32, f32)>,
    sub: Option<(IDWriteTextLayout, (f32, f32))>,
    pan: f32,
}
impl Laid {
    fn new(pens: &Pens, verse: &Verse, n: usize, scale: f32, tall: bool) -> Result<Self> {
        let line = &verse.lines[n];
        let set = |text: &str, format: &IDWriteTextFormat, size: f32| -> Result<(IDWriteTextLayout, (f32, f32))> {
            let text: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                let l = pens.write.CreateTextLayout(&text, format, 1e5, 1e4)?;
                l.SetFontSize(size * scale, DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m)?;
                Ok((l, (m.width, m.height)))
            }
        };
        let (main, size) = set(&line.text, &pens.line, if tall { 14.5 } else { 13. })?;
        let edge = |at: u32, trailing: bool| -> f32 {
            let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
            let _ = unsafe { main.HitTestTextPosition(at, trailing, &mut x, &mut y, &mut m) };
            x
        };
        let spans = line.words.iter().filter(|w| w.1 > w.0).map(|w| (w.2, w.3, edge(w.0, false), edge(w.1 - 1, true))).collect();
        let sub = match line.translation.as_deref().filter(|t| tall && !t.trim().is_empty()) {
            Some(t) => Some(set(t, &pens.meaning, 12.)?),
            None => None,
        };
        Ok(Self { source: Arc::as_ptr(&verse.lines) as usize, n, main, size, spans, sub, pan: 0. })
    }
    /// How far it is sung.
    fn reach(&self, now: u64) -> f32 {
        let mut at = 0.;
        for &(from, until, a, b) in &self.spans {
            if now < from {
                break;
            }
            at = a + (b - a) * ((now - from) as f32 / until.saturating_sub(from).max(1) as f32).min(1.)
        }
        if self.spans.is_empty() { self.size.0 } else { at }
    }
    /// How far it has to be moved so that what is sung is seen.
    fn goal(&self, now: u64, room: f32) -> f32 {
        (self.reach(now) - room * 0.42).clamp(0., (self.size.0 - room).max(0.))
    }
    fn paint(&self, t: &ID2D1RenderTarget, room: (f32, f32), now: u64, scale: f32, light: bool, seen: [f32; 2], shift: [f32; 2]) -> Result<()> {
        let v = if light { 0.06 } else { 1. };
        let both = self.size.1 + self.sub.as_ref().map_or(0., |s| s.1 .1 - 1. * scale);
        let top = ((room.1 - both) * 0.5).round();
        let over = (self.size.0 - room.0).max(0.);
        let main_x = if over > 0. { -self.pan } else { room.0 - self.size.0 };
        // Bright up to where it is sung, and soft where it does not fit.
        let fill = |x: f32, width: f32, sung: Option<f32>, bright: f32, dim: f32, seen: f32| -> Result<ID2D1Brush> {
            let edge = EDGE * scale;
            let (left, right) = (x < -0.5, x + width > room.0 + 0.5);
            let (a, b) = sung.map_or((-1., -1.), |s| (x + s - 5. * scale, x + s + 7. * scale));
            let mut at = vec![0., edge, a, b, room.0 - edge, room.0];
            at.retain(|p| (0. ..=room.0).contains(p));
            at.sort_by(f32::total_cmp);
            let stops: Vec<D2D1_GRADIENT_STOP> = at.into_iter().map(|p| {
                let done = if sung.is_none() { 1. } else { 1. - ((p - a) / (b - a)).clamp(0., 1.) };
                let mut alpha = dim + (bright - dim) * done;
                if left { alpha *= (p / edge).clamp(0., 1.) }
                if right { alpha *= ((room.0 - p) / edge).clamp(0., 1.) }
                D2D1_GRADIENT_STOP { position: p / room.0, color: D2D1_COLOR_F { r: v, g: v, b: v, a: alpha * seen } }
            }).collect();
            unsafe {
                let stops = t.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let from_to = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: windows_numerics::Vector2 { X: 0., Y: 0. }, endPoint: windows_numerics::Vector2 { X: room.0, Y: 0. } };
                t.CreateLinearGradientBrush(&from_to, None, &stops)?.cast()
            }
        };
        let put = |l: &IDWriteTextLayout, x: f32, y: f32, b: &ID2D1Brush| unsafe {
            t.DrawTextLayout(windows_numerics::Vector2 { X: x, Y: y }, l, b, D2D1_DRAW_TEXT_OPTIONS_NONE)
        };
        if seen[0] > 0. {
            let b = fill(main_x, self.size.0, Some(self.reach(now)), 1., 0.55, seen[0])?;
            put(&self.main, main_x, top + shift[0], &b)
        }
        if let Some((l, size)) = self.sub.as_ref().filter(|_| seen[1] > 0.) {
            // A longer one goes along with the line.
            let far = (size.0 - room.0).max(0.);
            let part = if over > 0. { self.pan / over } else { (self.reach(now) / self.size.0.max(1.)).clamp(0., 1.) };
            let x = if far > 0. { -far * part } else { room.0 - size.0 };
            let b = fill(x, size.0, None, 0.70, 0.70, seen[1])?;
            put(l, x, top + self.size.1 - 1. * scale + shift[1], &b)
        }
        Ok(())
    }
}

fn eased(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(5)
}

pub(super) struct Words {
    shared: Arc<Shared>,
    pens: Pens,
    still: bool,
    line: Option<Laid>,
    since: Instant,
    old: Option<(Laid, Instant)>,
    ticked: Instant,
    canvas: Option<Canvas>,
    drawn: Option<(i32, i32, i32, i32, i32, bool)>,
    every: u32,
    shown: bool,
}
impl Words {
    pub(super) fn new(shared: Arc<Shared>, still: bool) -> Result<Self> {
        let now = Instant::now();
        Ok(Self { shared, pens: Pens::new()?, still, line: None, since: now, old: None, ticked: now, canvas: None, drawn: None, every: 0, shown: false })
    }
    fn hide(&mut self, window: HWND) {
        (self.line, self.old, self.drawn) = (None, None, None);
        if std::mem::take(&mut self.shown) {
            let _ = unsafe { ShowWindow(window, SW_HIDE) };
        }
    }
    /// How long until something changes.
    pub(super) fn tick(&mut self, window: HWND) {
        let next = match self.step(window) {
            Ok(ms) => ms,
            Err(e) => {
                crate::crash::record_error("taskbar lyrics", e.to_string());
                self.canvas = None;
                self.hide(window);
                1000
            }
        };
        if next != self.every {
            self.every = next;
            unsafe { SetTimer(Some(window), LOOK, next, None) };
        }
    }
    fn step(&mut self, window: HWND) -> Result<u32> {
        let verse = lock(&self.shared.verse).clone().filter(|_| self.shared.wanted());
        let place = *lock(&self.shared.words_place);
        let (Some(verse), Some((left, right)), Ok((bar, r, scale))) = (verse, place, open_bar()) else {
            self.hide(window);
            return Ok(250);
        };
        let (width, height) = (right - left, r.bottom - r.top);
        let tall = height as f32 / scale >= 40.;
        let (now, clock) = (verse.now(), Instant::now());
        let passed = clock.duration_since(self.ticked).as_secs_f32().min(0.1);
        self.ticked = clock;
        let source = Arc::as_ptr(&verse.lines) as usize;
        let wanted = line_at(&verse.lines, now);
        if self.line.as_ref().map(|l| (l.source, l.n)) != wanted.map(|n| (source, n)) {
            // Only what it says may have come meanwhile, as a translation does.
            let stays = self.line.as_ref().zip(wanted).is_some_and(|(l, n)| l.source != source && l.n == n);
            let before = self.line.take();
            if !stays {
                if let Some(l) = before {
                    self.old = Some((l, clock))
                }
                self.since = clock
            }
            if let Some(n) = wanted {
                let mut l = Laid::new(&self.pens, &verse, n, scale, tall)?;
                l.pan = l.goal(now, width as f32);
                self.line = Some(l)
            }
        }
        if self.old.as_ref().is_some_and(|o| clock.duration_since(o.1).as_secs_f32() >= LEAVES) {
            self.old = None
        }
        let room = (width as f32, height as f32);
        let mut pans = false;
        let mut sung = 0.;
        if let Some(l) = &mut self.line {
            let goal = l.goal(now, room.0);
            l.pan += (goal - l.pan) * (1. - (-passed * 7.).exp());
            pans = (goal - l.pan).abs() > 0.3;
            sung = l.reach(now)
        }
        let age = clock.duration_since(self.since).as_secs_f32();
        let arrives = self.line.is_some() && age < ENTERS + LATER;
        if self.line.is_none() && self.old.is_none() {
            self.hide(window);
            return Ok(200);
        }
        let light = self.shared.light.load(Relaxed);
        let key = (left, r.top, width, (sung * 2.) as i32, self.line.as_ref().map_or(0, |l| (l.pan * 2.) as i32), light);
        let moving = arrives || self.old.is_some();
        if moving || self.drawn != Some(key) {
            if self.canvas.as_ref().is_none_or(|c| (c.size.cx, c.size.cy) != (width, height)) {
                self.canvas = Some(Canvas::new(&self.pens, width, height)?)
            }
            let canvas = self.canvas.as_ref().unwrap();
            let far = if self.still { 0. } else { STEP * scale };
            canvas.draw(|t| {
                if let Some((l, gone)) = &self.old {
                    let e = eased(clock.duration_since(*gone).as_secs_f32() / LEAVES);
                    l.paint(t, room, now, scale, light, [1. - e; 2], [-far * e; 2])?
                }
                if let Some(l) = &self.line {
                    let e = [eased(age / ENTERS), eased((age - LATER) / ENTERS)];
                    l.paint(t, room, now, scale, light, e, e.map(|e| far * (1. - e)))?
                }
                Ok(())
            })?;
            show(window, canvas, left, r.top, 1.)?;
            self.shown = true;
            self.drawn = (!moving).then_some(key)
        }
        stay_above(window, bar);
        let sings = verse.playing && self.line.as_ref().is_some_and(|l| l.spans.last().is_some_and(|s| now < s.1));
        Ok(if moving || pans { 15 } else if sings { 30 } else { 120 })
    }
}

pub(super) extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Words;
        if state.is_null() {
            return DefWindowProcW(window, message, w, l);
        }
        match message {
            WM_APP | WM_TIMER => (*state).tick(window),
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                PostQuitMessage(0)
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: u64, until: u64, text: &str, translation: &str) -> Line {
        let words: Vec<&str> = text.split(' ').collect();
        let each = (until - from) / words.len() as u64;
        let mut at = 0;
        let words = words.iter().enumerate().map(|(n, w)| {
            let long = w.encode_utf16().count() as u32;
            let from = from + each * n as u64;
            let word = (at, at + long, from, from + each);
            at += long + 1;
            word
        }).collect();
        Line { from, until, text: text.into(), translation: Some(translation.into()).filter(|t: &String| !t.is_empty()), words }
    }

    #[test]
    fn the_line_comes_a_little_before_the_voice() {
        let l = [line(1000, 3000, "a b", ""), line(3100, 5000, "c d", ""), line(20_000, 22_000, "e", "")];
        assert_eq!([0, 779, 780, 2900, 2965, 6100, 6300, 17_000, 19_790].map(|t| line_at(&l, t)), [None, None, Some(0), Some(0), Some(1), Some(1), None, None, Some(2)]);
        assert_eq!(line_at(&l, 60_000), None);
        assert_eq!(line_at(&[], 5), None);
    }
    #[test]
    fn it_lies_to_the_right_beside_the_player() {
        // Icons in the middle, the player on the left.
        assert_eq!(place(&[(0, 806), (1115, 1554)], Some((8, 338)), 1.), Some((1127, 1542)));
        // Icons on the left: the player is next to the clock.
        assert_eq!(place(&[(400, 1500)], Some((1162, 1492)), 1.), Some((590, 1150)));
        assert_eq!(place(&[(0, 500), (900, 1000)], None, 1.), Some((12, 488)));
        assert_eq!(place(&[(0, 120)], None, 1.), None);
    }
    #[test]
    fn small_steps_of_the_player_are_not_seen() {
        let lines = Arc::new(vec![]);
        let at = Instant::now();
        let v = |ms, after| Verse { lines: Arc::clone(&lines), ms, at: at + Duration::from_millis(after), playing: true };
        assert_eq!(v(1550., 500).after(Some(&v(1000., 0))).ms, 1510.);
        assert_eq!(v(9000., 500).after(Some(&v(1000., 0))).ms, 9000.);
    }
    #[test]
    #[ignore = "writes pictures to LAB_OUT"]
    fn pictures() {
        let out = std::path::PathBuf::from(std::env::var_os("LAB_OUT").unwrap());
        let pens = Pens::new().unwrap();
        let lines = Arc::new(vec![
            line(0, 4000, "Tell me how many roads it takes to come back home", "Me diz quantas estradas até voltar para casa"),
            line(4000, 9000, "And if the morning never finds us here again I will be waiting by the river where we used to run", "E se a manhã nunca mais nos encontrar aqui eu vou estar esperando perto do rio onde a gente corria"),
            line(9000, 11000, "Only the rain", ""),
        ]);
        let verse = |ms| Verse { lines: lines.clone(), ms, at: Instant::now(), playing: false };
        for (name, n, ms, scale, light, e) in [("start", 0, 900., 1., false, 1.), ("half", 0, 2200., 2., false, 1.), ("change", 0, 100., 2., false, 0.6), ("long", 1, 6600., 1., false, 1.), ("alone", 2, 10_000., 1., false, 1.), ("light", 0, 2200., 1., true, 1.)] {
            let v = verse(ms);
            let room = (415. * scale, 48. * scale);
            let mut l = Laid::new(&pens, &v, n, scale, true).unwrap();
            l.pan = l.goal(v.now(), room.0);
            let c = Canvas::new(&pens, room.0 as i32, room.1 as i32).unwrap();
            c.draw(|t| l.paint(t, room, v.now(), scale, light, [e; 2], [STEP * scale * (1. - e); 2])).unwrap();
            c.picture(if light { 238. } else { 28. }).save(out.join(format!("words-{name}.png"))).unwrap();
        }
    }
}
