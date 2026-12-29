//! When every word of a line is sung, and how it moves meanwhile.
use super::*;
use rust_glass::{
    geometry::lerp,
    paint::{Lit, Sung},
    text::TextLayout,
};

/// From here on a word is held, and its letters move one after the other.
const HELD: u64 = 750;
/// A held letter settles this long after it was sung.
const SETTLE: u64 = 700;
/// How fast a word lights up where that happens at once.
const RISE: u64 = 140;
/// Lines without word timings are not stretched beyond this.
const LONGEST: u64 = 5400;

/// A word, or a cue in languages without spaces.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub from: u64,
    pub until: u64,
    /// First byte and time of its syllables.
    cues: Vec<(usize, u64)>,
    letters: usize,
}
impl Word {
    fn held(&self) -> bool {
        let time = self.until - self.from;
        self.letters >= 3 && time >= HELD && time >= 90 * self.letters as u64
    }
}

/// Explicit end timestamp of a line's own words (ignoring attached backing vocals).
fn explicit_line_end(line: &lyrics::LyricLine) -> Option<u64> {
    line.end_ms
        .filter(|&ms| ms > line.start_ms)
        .into_iter()
        .chain(line.syllables.last().and_then(|s| s.end_ms).filter(|&ms| ms > line.start_ms))
        .max()
}

/// Explicit end timestamp of a line including any attached supporting vocal syllables.
fn explicit_active_end(line: &lyrics::LyricLine) -> Option<u64> {
    explicit_line_end(line)
        .into_iter()
        .chain(line.background_syllables.last().and_then(|s| s.end_ms).filter(|&ms| ms > line.start_ms))
        .max()
}

/// How long line `n` lasts. Preserves explicit overlapping end timestamps instead of truncating at the next line.
pub fn interval(l: &lyrics::Lyrics, n: usize, duration: u64) -> u64 {
    let x = &l.lines[n];
    let next = if x.is_background {
        l.lines[n + 1..].iter().find(|p| p.start_ms > x.start_ms).map(|p| p.start_ms).unwrap_or(duration)
    } else {
        l.lines[n + 1..].iter().find(|p| !p.is_background && p.start_ms > x.start_ms).map(|p| p.start_ms).unwrap_or(duration)
    };
    let syl_end = x.syllables.last().and_then(|s| s.end_ms).filter(|&ms| ms > x.start_ms);
    let until = match x.end_ms.filter(|&ms| ms > x.start_ms) {
        Some(end) => end,
        None => syl_end.filter(|&ms| ms > next).unwrap_or(next),
    };
    let bounded = if duration > x.start_ms { until.min(duration) } else { until };
    bounded.saturating_sub(x.start_ms).max(1)
}
/// Chinese and Japanese are written without spaces. There every letter stands on its own.
fn dense(c: char) -> bool {
    c.is_alphanumeric() && matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..)
}
/// The words of a line that lasts `length`. Without timings they share it by their length.
pub fn words(line: &lyrics::LyricLine, length: u64) -> Vec<Word> {
    words_from(&line.words, line.start_ms, &line.syllables, length)
}

/// Builds karaoke [`Word`] spans for either a lead line or a supporting vocal line.
pub fn words_from(text: &str, start_ms: u64, syllables: &[lyrics::Syllable], length: u64) -> Vec<Word> {
    let begins = |at: usize| text[..at].chars().next_back().is_none_or(char::is_whitespace);
    let mut out: Vec<Word> = Vec::new();
    let word = |start, from| Word { start, end: 0, from, until: 0, cues: vec![(start, from)], letters: 0 };
    let mut last = start_ms + length;
    if syllables.is_empty() {
        let sung = (length as f32 * 0.9).min(LONGEST as f32);
        let all = text.chars().count().max(1) as f32;
        last = start_ms + sung as u64;
        let mut prev = ' ';
        for (n, (at, c)) in text.char_indices().enumerate() {
            let before = std::mem::replace(&mut prev, c);
            if !c.is_whitespace() && (begins(at) || dense(c) || dense(before) && c.is_alphanumeric()) {
                out.push(word(at, start_ms + (sung * n as f32 / all) as u64))
            }
        }
    } else {
        // Japanese and Chinese have no spaces, so there every cue counts.
        let spaced = text.trim().contains(char::is_whitespace);
        for c in syllables {
            match out.last_mut() {
                Some(w) if spaced && !begins(c.start) => w.cues.push((c.start, c.start_ms)),
                _ => out.push(word(c.start, c.start_ms)),
            }
        }
    }
    for i in 0..out.len() {
        let (next, limit) = out.get(i + 1).map_or((text.len(), last), |w| (w.start, w.from));
        let w = &mut out[i];
        w.end = w.start + text[w.start..next].trim_end().len();
        w.letters = text[w.start..w.end].chars().filter(|c| c.is_alphanumeric()).count();
        let cue = w.cues.last().map_or(w.from, |c| c.1);
        // Without an end the word may be followed by a pause that is not part of it.
        let guess = cue + 500 + 350 * w.letters as u64;
        let end = syllables.iter().find(|s| s.start_ms == cue).and_then(|s| s.end_ms).filter(|e| *e > cue);
        w.until = if syllables.is_empty() { limit } else { end.unwrap_or(guess).min(limit) }.max(cue + 1)
    }
    out
}
/// How long this look lasts. 0 while something moves, nothing once all of it is over.
pub fn rest(words: &[Word], now: u64) -> Option<u64> {
    let over = |w: &Word| w.until + if w.held() { SETTLE } else { 0 };
    if words.iter().any(|w| w.from <= now && now < over(w)) {
        return Some(0);
    }
    words.iter().find(|w| w.from > now).map(|w| w.from - now)
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// Where the light has come within a word, from 0 to 1, going through its syllables.
fn progress(w: &Word, now: u64, place: impl Fn(usize) -> f32) -> f32 {
    let n = w.cues.partition_point(|c| c.1 <= now);
    let Some(&(at, from)) = n.checked_sub(1).and_then(|n| w.cues.get(n)) else { return 0. };
    let (next, until) = w.cues.get(n).copied().unwrap_or((w.end, w.until));
    let t = (now - from) as f32 / until.saturating_sub(from).max(1) as f32;
    lerp(place(at), place(next), t.min(1.))
}
/// When the light gets to `x`, the reverse of [`progress`].
fn moment(w: &Word, x: f32, place: impl Fn(usize) -> f32) -> f32 {
    for (n, &(at, from)) in w.cues.iter().enumerate() {
        let (next, until) = w.cues.get(n + 1).copied().unwrap_or((w.end, w.until));
        let (a, b) = (place(at), place(next));
        if x <= b || n + 1 == w.cues.len() {
            return lerp(from as f32, until as f32, ((x - a) / (b - a).max(1e-3)).clamp(0., 1.));
        }
    }
    w.until as f32
}
/// How the parts of a line look at `now`, by the byte they begin with.
/// `whole` lights words at once instead of from one end to the other.
pub fn looks(words: &[Word], text: &str, l: &TextLayout, now: u64, rtl: bool, whole: bool, glow: Color) -> Vec<(usize, Sung)> {
    let mut out = Vec::with_capacity(words.len() + 8);
    let em = l.font_size;
    for w in words {
        let held = w.held() && !whole;
        if now < w.from || now >= w.until + if held { SETTLE } else { 0 } {
            let lit = Lit::Part(if now < w.from { 0. } else { 1. });
            out.push((w.start, Sung { lit, ..Default::default() }));
            continue;
        }
        let Some((left, right)) = l.span(w.start, w.end) else { continue };
        let width = (right - left).max(1.);
        // Part of the word that lies before a byte, in the direction it is read.
        let place = |at: usize| {
            let part = if at <= w.start { None } else { l.span(w.start, at) };
            part.map_or(0., |(a, b)| (b - a) / width)
        };
        let since = (now - w.from) as f32;
        let time = (w.until - w.from) as f32;
        let lit = if now >= w.until {
            Lit::Part(1.)
        } else if whole {
            Lit::Part(since / RISE as f32)
        } else {
            let soft = (width * 0.1).clamp(em * 0.1, em * 0.45);
            let on = progress(w, now, place) * (width + 2. * soft) - soft;
            if rtl { Lit::Edge { at: right - on, soft: -soft } } else { Lit::Edge { at: left + on, soft } }
        };
        if !held {
            // Words that fly by would only tremble.
            let up = (since / time * std::f32::consts::PI).sin().max(0.) * (time / 260.).min(1.);
            out.push((w.start, Sung { lit, lift: 0.1 * up, grow: 0.018 * up, center: (left + right) * 0.5, glow: glow.fade(0.5 * up), reach: 0.26, ..Default::default() }));
            continue;
        }
        for (at, c) in text[w.start..w.end].char_indices() {
            let at = w.start + at;
            let Some((a, b)) = l.span(at, at + c.len_utf8()) else { continue };
            let center = (a + b) * 0.5;
            let x = if rtl { right - center } else { center - left } / width;
            let t = moment(w, x, place);
            let rise = smooth((now as f32 - (t - 180.).max(w.from as f32)) / 260.);
            let up = rise * (1. - smooth((now as f32 - t - 120.) / (SETTLE as f32 - 120.)));
            out.push((at, Sung { lit, lift: 0.12 * up, grow: 0.03 * up, center, glow: glow.fade(0.8 * up), reach: 0.36, ..Default::default() }))
        }
    }
    out
}
/// A word begins to rise this long before it is sung, so that it is up when the voice comes.
const AHEAD: u64 = 90;
/// Lines without word timings take at least this, and about as long as singing a letter takes.
const SWEEP: u64 = 700;
const LETTER: u64 = 85;
/// How far sung words stay up until their line is over, and how far below the others wait, in em.
const UP: f32 = 0.03;
const LOW: f32 = 0.035;

/// What drives the words besides their timing.
#[derive(Clone, Copy)]
pub struct Voice {
    /// How strong the voice is, from 0 to 1.
    pub loud: f32,
    /// How much of everything there is. 1 is lively.
    pub force: f32,
    /// The color of the song. Words flash up in it and cool down to white.
    pub hue: Color,
    pub long: Long,
}

/// What a note does that the singer holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Long {
    /// Its letters bend and stretch like rubber.
    #[default]
    Elastic,
    /// They sway, and the color of the song runs out from behind them.
    Liquid,
    /// It only comes closer.
    Still,
}

/// From 0 to 1 without a corner at either end, most of it within a third of a second.
fn arrive(t: f32) -> f32 {
    if t <= 0. { 0. } else { 1. - (1. + 13. * t) * (-13. * t).exp() }
}

/// How much the singer makes of a word: 0 for one that flies by, 1 for a long note.
fn weight(w: &Word) -> f32 {
    let time = (w.until - w.from) as f32;
    // Long words take longer without being held.
    let per = time / (w.letters.max(1) as f32).sqrt();
    smooth((per - 110.) / 620.)
}
/// A word is still settling for this long after it was sung.
fn settles(w: &Word) -> u64 {
    260 + (240. * weight(w)) as u64
}
/// The words of a line whose words nobody has timed. The light runs over it as fast as people sing,
/// or until it ends where that is known, and waits for the next line then.
pub fn swept(words: &[Word], from: u64, ends: bool) -> Vec<Word> {
    let end = words.last().map_or(from, |w| w.until);
    let whole = (end - from.min(end)).max(1);
    let sung = LETTER * words.iter().map(|w| w.letters as u64).sum::<u64>();
    let part = if ends { 1. } else { sung.max(SWEEP).min(whole) as f64 / whole as f64 };
    let at = |t: u64| from + (t.saturating_sub(from) as f64 * part) as u64;
    words.iter().map(|w| Word { from: at(w.from), until: at(w.until).max(at(w.from) + 1), cues: w.cues.iter().map(|c| (c.0, at(c.1))).collect(), ..w.clone() }).collect()
}
/// [`rest`] for [`voiced`].
pub fn rest_voiced(words: &[Word], now: u64) -> Option<u64> {
    if words.iter().any(|w| w.from.saturating_sub(AHEAD) <= now && now < w.until + settles(w)) {
        return Some(0);
    }
    words.iter().find(|w| w.from > now).map(|w| w.from - AHEAD - now)
}
/// Like [`looks`], but every word comes forward as it is sung. The words that wait lie a little
/// behind, so they are smaller. With the voice they come to the front, with a touch of the color of
/// the song, and stay there until the line is over. The longer a note and the stronger the voice,
/// the closer the word, and the letters of a held one follow one another.
#[allow(clippy::too_many_arguments)]
pub fn voiced(words: &[Word], text: &str, l: &TextLayout, now: u64, rtl: bool, whole: bool, glow: Color, v: Voice) -> Vec<(usize, Sung)> {
    let mut out = Vec::with_capacity(words.len() + 8);
    let em = l.font_size;
    let power = v.force * (0.65 + 0.70 * v.loud.clamp(0., 1.));
    let (low, small) = (LOW * v.force.min(1.2), 0.045 * v.force);
    let now = now as f32;
    for w in words {
        let (from, until) = (w.from as f32, w.until as f32);
        let Some((left, right)) = l.span(w.start, w.end) else { continue };
        let middle = (left + right) * 0.5;
        if now < from - AHEAD as f32 {
            out.push((w.start, Sung { lift: -low, grow: -small, center: middle, ..Default::default() }));
            continue;
        }
        let time = until - from;
        let heavy = weight(w);
        if now >= until + settles(w) as f32 {
            out.push((w.start, Sung { lit: Lit::Part(1.), lift: UP, ..Default::default() }));
            continue;
        }
        let width = (right - left).max(1.);
        let place = |at: usize| {
            let part = if at <= w.start { None } else { l.span(w.start, at) };
            part.map_or(0., |(a, b)| (b - a) / width)
        };
        // Wide enough to flow through the letters instead of cutting them.
        let soft = (width * 0.24).clamp(em * 0.20, em * 0.70);
        let lit = if now < from {
            Lit::Part(0.)
        } else if now >= until {
            Lit::Part(1.)
        } else if whole {
            Lit::Part(smooth((now - from) / RISE as f32))
        } else {
            let on = progress(w, now as u64, place) * (width + 2. * soft) - soft;
            if rtl { Lit::Edge { at: right - on, soft: -soft } } else { Lit::Edge { at: left + on, soft } }
        };
        // Up fast, down slowly, and both without a corner.
        let down = settles(w) as f32;
        let swell = |at: f32, up: f32, end: f32| smooth((now - at + AHEAD as f32) / up) * (1. - smooth((now - end) / down));
        let look = |at: f32, up: f32, center: f32| {
            let land = arrive((now - at + AHEAD as f32) / 1000.);
            Sung {
                lit,
                lift: -low + (UP + low) * land + up * 0.022 * heavy * power,
                grow: -small * (1. - land) + up * (0.012 + 0.052 * heavy) * power,
                center,
                glow: glow.lerp(v.hue.alpha(glow.a), 0.35).fade((up * (0.10 + 0.34 * heavy) * power).min(0.7)),
                reach: 0.24 + 0.08 * heavy,
                hue: v.hue.fade((up * (0.10 + 0.20 * heavy) * v.force).min(0.5)),
                ..Default::default()
            }
        };
        if heavy < 0.35 || w.letters < 2 || whole {
            // Words that fly by have no time for all of it.
            let calm = (time / 200.).clamp(0.45, 1.);
            out.push((w.start, look(from, swell(from, 130., until - 60.) * calm, middle)));
            continue;
        }
        for (at, c) in text[w.start..w.end].char_indices() {
            let at = w.start + at;
            let Some((a, b)) = l.span(at, at + c.len_utf8()) else { continue };
            let center = (a + b) * 0.5;
            let x = if rtl { right - center } else { center - left } / width;
            // Each letter comes up with the light and holds on while the note does.
            // They land close together, however long the note is.
            let t = moment(w, x, place).min(from + 50. + 230. * x);
            let up = swell(t - 40., 220., t.max(until - time * 0.30));
            let mut s = look(t - 40., up, middle * 0.35 + center * 0.65);
            // It takes a moment until the note is held rather than sung, and it lets go like a spring.
            let after = (now - until).max(0.) / 1000.;
            let hold = smooth((now - t - 140.) / 620.) * heavy * power * (-7. * after).exp() * (1. - smooth(after * 1000. / down));
            let wave = (now - from) / 1000.;
            match v.long {
                Long::Elastic => {
                    s.lift += (wave * 4.4 - x * 3.0).sin() * 0.010 * hold;
                    s.grow += (wave * 3.7 - x * 3.4).sin() * 0.012 * hold;
                    (s.sway, s.phase) = (0.018 * hold, wave * 4.6);
                }
                Long::Liquid => {
                    s.lift += (wave * 2.6 - x * 2.6).sin() * 0.008 * hold;
                    (s.sway, s.phase) = (0.022 * hold, wave * 2.9);
                    // Mostly the light of the letter itself, a skin around it that breathes.
                    s.goo = glow.lerp(v.hue.alpha(glow.a), 0.55).fade((hold * 0.45).min(0.30));
                    s.drip = 0.05 * hold * (0.6 + 0.4 * (wave * 1.9).sin());
                }
                Long::Still => s.lift += (now * 0.0300 - x * 4.5).sin() * 0.006 * up * heavy * power,
            }
            out.push((at, s))
        }
    }
    out
}

/// Where the voice is within a line at `now`: from the left of its layout, the top and height of
/// that row, how much there is of it, and the word with what the singer makes of it.
pub fn spot(words: &[Word], l: &TextLayout, now: u64, rtl: bool) -> Option<(f32, (f32, f32), f32, usize, f32)> {
    let w = &words[words.partition_point(|w| w.from <= now).checked_sub(1)?];
    let (left, right) = l.span(w.start, w.end)?;
    let width = (right - left).max(1.);
    let on = progress(w, now, |at| if at <= w.start { 0. } else { l.span(w.start, at).map_or(0., |(a, b)| (b - a) / width) });
    let there = 1. - smooth(now.saturating_sub(w.until) as f32 / 240.);
    Some((if rtl { right - on * width } else { left + on * width }, l.row_of(w.start)?, there, w.start, weight(w)))
}

/// How the lines go on to the next one: the sung line leads, and those behind it follow a little
/// later, the further away the later. Each keeps its own spring, so nothing ever jumps.
#[derive(Clone, Default)]
pub struct Cascade {
    /// Each line follows a first spring with a second one, so that it sets off as softly as it arrives.
    shifts: Vec<[Spring; 2]>,
    focus: usize,
    at: f64,
    down: bool,
}
impl Cascade {
    /// Seconds between one line and the next.
    const STEP: f64 = 0.028;
    const MOST: usize = 6;

    const PACE: Tuning = Tuning::new(0.52, 1.);

    /// The page has moved by `by` points and now shows line `focus`. The lines stay where they were seen.
    pub fn go(&mut self, lines: usize, focus: usize, by: f32, now: f64) {
        self.shifts.resize(lines, [Spring::new(0.); 2]);
        for s in self.shifts.iter_mut().flatten() {
            s.value += by
        }
        (self.focus, self.at, self.down) = (focus, now, by < 0.)
    }
    /// Lets them follow, and tells whether any still does.
    pub fn step(&mut self, now: f64, dt: f32) -> bool {
        let (focus, since, down) = (self.focus, now - self.at, self.down);
        let mut moving = false;
        for (n, s) in self.shifts.iter_mut().enumerate() {
            if s.iter().all(|s| s.value == 0. && s.velocity == 0.) {
                continue;
            }
            // Those in the way go first.
            let behind = if down { focus.saturating_sub(n) } else { n.saturating_sub(focus) };
            moving = true;
            if since >= behind.min(Self::MOST) as f64 * Self::STEP {
                let ahead = s[0].step_within(0., Self::PACE, dt, 0.02);
                let goal = s[0].value;
                if !s[1].step_within(goal, Self::PACE, dt, 0.05) && !ahead {
                    *s = [Spring::new(0.); 2]
                }
            }
        }
        moving
    }
    pub fn shift(&self, n: usize) -> f32 {
        self.shifts.get(n).map_or(0., |s| s[1].value)
    }
}

/// The entry of [`looks`] a byte belongs to.
pub fn look_of(looks: &[(usize, Sung)], byte: usize) -> Sung {
    looks[..looks.partition_point(|l| l.0 <= byte)].last().or(looks.first()).map_or(Sung::default(), |l| l.1)
}

/// What the view shows one below the other: a line, or dots while nobody sings.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: Option<usize>,
    pub from: u64,
    pub until: u64,
    pub words: Vec<Word>,
}
/// A line of notes stands for music without words.
fn silent(words: &str) -> bool {
    !words.chars().any(|c| !c.is_whitespace() && !matches!(c, '♪' | '♫' | '♩' | '♬' | '•' | '·'))
}
pub fn rows(l: &lyrics::Lyrics, duration: u64) -> Vec<Row> {
    let visible: Vec<usize> = (0..l.lines.len()).collect();
    let line = |i: usize, words: Vec<Word>| Row { line: Some(i), from: l.lines[i].start_ms, until: l.lines[i].start_ms + interval(l, i, duration), words };
    if l.sync_type == "UNSYNCED" {
        return visible.into_iter().map(|i| line(i, Vec::new())).collect();
    }
    let mut out: Vec<Row> = Vec::with_capacity(visible.len() + 4);
    let mut end = 0;
    for (pos, &i) in visible.iter().enumerate() {
        let x = &l.lines[i];
        let quiet = silent(&x.words);
        let until = if quiet {
            visible.get(pos + 1).map_or(duration, |&n| l.lines[n].start_ms)
        } else {
            x.start_ms
        };
        // Joins the pause before a line of notes with what that stands for.
        let from = if quiet && until.saturating_sub(end) < 9000 { end.max(out.last().map_or(0, |r| r.from)) } else if quiet { x.start_ms } else { end };
        // Where a line without timings ends is only a guess.
        let guessed = pos > 0 && !quiet && l.lines[visible[pos - 1]].syllables.is_empty();
        let least = if out.is_empty() { 2000 } else if guessed { 6000 } else { 3000 };
        if until.saturating_sub(from) >= least && !out.last().is_some_and(|r| r.line.is_none()) {
            out.push(Row { line: None, from, until, words: Vec::new() })
        }
        if !quiet {
            let words = words(x, interval(l, i, duration));
            let row_end = words.last().map_or(x.start_ms, |w| w.until);
            end = end.max(row_end);
            out.push(line(i, words))
        } else if let Some(r) = out.last_mut().filter(|r| r.line.is_none()) {
            r.until = until;
            end = until
        }
    }
    out
}

/// Whether nobody sings for a while at row `n`: between lines, before the first or after the last.
pub fn alone(rows: &[Row], n: usize, now: u64, duration: u64) -> bool {
    const LEAST: u64 = 5000;
    const EARLY: u64 = 900;
    let r = &rows[n];
    let (from, until) = if r.line.is_none() {
        (r.from, r.until)
    } else if n + 1 == rows.len() {
        (r.words.last().map_or(r.until, |w| w.until) + 1500, duration)
    } else {
        return false;
    };
    until.saturating_sub(from) >= LEAST && now >= from && now + EARLY < until
}

/// Focuses the primary row for smooth scrolling. Keeps scroll anchored on an
/// earlier still-singing lead line when the latest row is a supporting vocal,
/// has already finished, or is a shorter ad-lib nested inside that lead's span.
pub fn focused_row(rows: &[Row], l: &lyrics::Lyrics, now: u64) -> Option<usize> {
    let latest = rows.partition_point(|r| r.from <= now).checked_sub(1)?;
    let latest_line = rows[latest].line.map(|i| &l.lines[i]);
    let latest_is_bg = latest_line.is_some_and(|line| line.is_background);
    let latest_end = latest_line.and_then(explicit_active_end);
    for idx in 0..latest {
        if rows[idx].from > now {
            break;
        }
        let Some(line_idx) = rows[idx].line else { continue };
        let line = &l.lines[line_idx];
        if line.is_background {
            continue;
        }
        let Some(end) = explicit_active_end(line) else { continue };
        if end <= now {
            continue;
        }
        if latest_is_bg || latest_end.is_some_and(|le| le <= now || le <= end) {
            return Some(idx);
        }
    }
    Some(latest)
}

/// Whether row `idx` is active at `now`. Multiple rows can be active at once
/// when overlapping vocals, duets, or ad-libs are sung simultaneously.
pub fn is_row_active(rows: &[Row], l: &lyrics::Lyrics, idx: usize, focused: Option<usize>, now: u64) -> bool {
    if focused == Some(idx) {
        return true;
    }
    let Some(row) = rows.get(idx) else { return false };
    let Some(line_idx) = row.line else { return false };
    if now < row.from {
        return false;
    }
    let line = &l.lines[line_idx];
    if explicit_active_end(line).is_some_and(|end| now < end) {
        return true;
    }
    if line.is_background && now < row.until {
        return true;
    }
    focused.is_some_and(|f| rows.get(f).is_some_and(|fr| fr.from == row.from) && now < row.until)
}

/// Whether line `idx` in `l` is active at `now` (used by compact views without a full `Row` table).
pub fn is_line_active(l: &lyrics::Lyrics, idx: usize, focused: Option<usize>, now: u64) -> bool {
    if focused == Some(idx) {
        return true;
    }
    let Some(line) = l.lines.get(idx) else { return false };
    if now < line.start_ms {
        return false;
    }
    if explicit_active_end(line).is_some_and(|end| now < end) {
        return true;
    }
    focused.is_some_and(|f| l.lines.get(f).is_some_and(|fl| fl.start_ms == line.start_ms))
}

/// Milliseconds until the next row starts or an active overlapping row ends after `now`.
pub fn next_lyric_transition(rows: &[Row], l: &lyrics::Lyrics, now: u64) -> Option<u64> {
    let mut next: Option<u64> = rows
        .get(rows.partition_point(|r| r.from <= now))
        .map(|r| r.from.saturating_sub(now).max(1));
    let mut bump = |dt: u64| {
        let dt = dt.max(1);
        next = Some(next.map_or(dt, |cur| cur.min(dt)));
    };
    for row in rows {
        if row.from > now {
            break;
        }
        let Some(line_idx) = row.line else { continue };
        let line = &l.lines[line_idx];
        if let Some(end) = explicit_active_end(line).filter(|&e| e > now) {
            bump(end - now);
        } else if line.is_background && row.until > now {
            bump(row.until - now);
        }
    }
    next
}

fn supporting_window(syls: &[lyrics::Syllable]) -> Option<(u64, u64)> {
    let first = syls.first()?;
    let last = syls.last()?;
    let end = last.end_ms.filter(|&e| e > last.start_ms).unwrap_or(last.start_ms + 500);
    Some((first.start_ms, end))
}

/// Text, time window, and karaoke word spans for an attached supporting vocal on `line`.
pub fn attached_supporting_words(line: &lyrics::LyricLine) -> Option<(&str, Option<(u64, u64)>, Vec<Word>)> {
    let text = line.background_words.as_deref()?.trim();
    if text.is_empty() {
        return None;
    }
    let window = supporting_window(&line.background_syllables);
    let words = if let Some((start, end)) = window {
        words_from(text, start, &line.background_syllables, end.saturating_sub(start).max(1))
    } else {
        Vec::new()
    };
    Some((text, window, words))
}

/// Milliseconds until the next timed supporting vocal begins or ends after `now`.
pub fn next_supporting_transition(l: &lyrics::Lyrics, now: u64) -> Option<u64> {
    let mut next: Option<u64> = None;
    for line in &l.lines {
        let syls = if line.is_background { &line.syllables } else { &line.background_syllables };
        let Some((start, end)) = supporting_window(syls) else { continue };
        let dt = if now < start {
            start - now
        } else if now < end {
            end - now
        } else {
            continue;
        };
        next = Some(next.map_or(dt, |cur| cur.min(dt)));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: usize, start_ms: u64, end_ms: Option<u64>) -> lyrics::Syllable {
        lyrics::Syllable { start, start_ms, end_ms }
    }
    fn line(words: &str, start_ms: u64, syllables: Vec<lyrics::Syllable>) -> lyrics::LyricLine {
        lyrics::LyricLine { start_ms, words: words.into(), syllables, ..Default::default() }
    }
    fn times(w: &[Word]) -> Vec<(usize, usize, u64, u64)> {
        w.iter().map(|w| (w.start, w.end, w.from, w.until)).collect()
    }

    #[test]
    fn words_move_as_they_are_sung() {
        let mut ctx = Context::new();
        let l = ctx.text.layout("go hooold", &TextStyle::new(40.));
        // A word that flies by, then a long note.
        let line = line("go hooold", 1000, vec![cue(0, 1000, Some(1160)), cue(3, 1200, Some(3200))]);
        let words = words(&line, 3000);
        let look = |now: u64, byte: usize| look_of(&voiced(&words, "go hooold", &l, now, false, false, WHITE, Voice { loud: 0.5, force: 1., hue: Color::hex(0xff8040), long: Long::Still }), byte);
        // It waits below, and is on its way up when the voice comes.
        assert!(look(800, 0).lift < -0.02 && look(800, 0).grow < -0.03 && look(800, 0).lit == Lit::Part(0.));
        assert!(look(1000, 0).lift > look(800, 0).lift && matches!(look(1000, 0).lit, Lit::Edge { .. }));
        let most = |byte: usize| (900..4400).step_by(10).map(|t| look(t, byte).grow).fold(0f32, f32::max);
        assert!(most(4) > most(0) * 1.5, "{} {}", most(4), most(0));
        // Sung words stay up, and nothing jumps on the way.
        assert!(look(2000, 0).lift == UP && look(6000, 5).lift == UP);
        for byte in [0, 3, 6, 8] {
            for t in 850..4400 {
                let (a, b) = (look(t, byte), look(t + 1, byte));
                assert!((a.lift - b.lift).abs() < 0.005 && (a.grow - b.grow).abs() < 0.005, "{t} {byte} {a:?} {b:?}");
            }
        }
        // It flashes in the color of the song and is white in the end.
        assert!(look(1080, 0).hue.a > 0.05 && look(6000, 0).hue.a == 0.);
        let (x, _, there, word, heavy) = spot(&words, &l, 2200, false).unwrap();
        assert!(word == 3 && heavy > 0.8 && there == 1. && x > look(2200, 3).center * 0.5);
        assert!(spot(&words, &l, 900, false).is_none());
        assert_eq!(rest_voiced(&words, 1500), Some(0));
        assert_eq!(rest_voiced(&words, 6000), None);
    }

    #[test]
    fn a_line_that_nobody_timed_lights_up_as_it_begins() {
        let line = line("one two three four", 2000, vec![]);
        let all = words(&line, 6000);
        let letters: u64 = all.iter().map(|w| w.letters as u64).sum();
        let words = swept(&all, 2000, false);
        // About as fast as people sing, not all at once and not until the next line.
        let took = words.last().unwrap().until - 2000;
        assert!(words[0].from == 2000 && took.abs_diff((letters * LETTER).max(SWEEP)) < 3, "{took}");
        assert!(words.windows(2).all(|w| w[0].until <= w[1].from + 1));
        // The end is known, so it goes on until then.
        assert_eq!(swept(&all, 2000, true).last().unwrap().until, all.last().unwrap().until);
    }

    #[test]
    fn lines_follow_one_after_the_other() {
        let mut c = Cascade::default();
        c.go(12, 3, 80., 10.);
        let mut now = 10.;
        let mut before = 80.;
        assert_eq!(c.shift(3), 80.);
        let mut frames = 0;
        while c.step(now, 1. / 120.) {
            now += 1. / 120.;
            frames += 1;
            // The one that is sung is ahead of those below it, which never run into it.
            assert!(c.shift(3) <= c.shift(4) + 0.6 && c.shift(4) <= c.shift(9) + 0.6, "{} {} {}", c.shift(3), c.shift(4), c.shift(9));
            assert!((c.shift(3) - before).abs() < 4.);
            before = c.shift(3);
        }
        assert!((60..300).contains(&frames), "{frames}");
        assert!((0..12).all(|n| c.shift(n) == 0.));
    }

    #[test]
    fn interval_uses_server_end_and_bounds() {
        let mut l = lyrics::Lyrics::default();
        for start_ms in [0, 900, 2300] {
            l.lines.push(line("", start_ms, vec![]))
        }
        l.lines[0].end_ms = Some(500);
        assert_eq!(interval(&l, 0, 5000), 500);
        assert_eq!(interval(&l, 1, 5000), 1400);
        assert_eq!(interval(&l, 2, 5000), 2700);
    }
    #[test]
    fn syllables_join_into_words_and_pauses_stay_out() {
        let l = line("uh-uh да ну", 1000, vec![cue(0, 1000, None), cue(3, 1200, None), cue(6, 1500, None), cue(11, 9000, Some(9300))]);
        let w = words(&l, 12_000);
        // Two letters are not held for the seven seconds until the next word.
        assert_eq!(times(&w), [(0, 5, 1000, 1500), (6, 10, 1500, 2700), (11, 15, 9000, 9300)]);
        assert_eq!(w[0].cues, [(0, 1000), (3, 1200)]);
        let kanji = line("夜に駆ける", 0, vec![cue(0, 0, None), cue(3, 300, None), cue(6, 600, None)]);
        assert_eq!(words(&kanji, 3000).len(), 3, "no spaces, so every cue is a word");
    }
    #[test]
    fn words_without_timings_share_the_line() {
        let w = words(&line("ab cdef gh", 1000, vec![]), 2000);
        assert_eq!(times(&w), [(0, 2, 1000, 1540), (3, 7, 1540, 2440), (8, 10, 2440, 2800)]);
        assert_eq!(words(&line("a b", 0, vec![]), 60_000).last().unwrap().until, LONGEST);
        assert!(words(&line("", 0, vec![]), 100).is_empty());
        let w = words(&line("春が、来た yes", 0, vec![]), 2000);
        assert_eq!(w.iter().map(|w| w.start).collect::<Vec<_>>(), [0, 3, 9, 12, 16], "a letter each, commas stay with them");
    }
    #[test]
    fn it_repaints_only_while_something_moves() {
        let l = line("one twooo", 1000, vec![cue(0, 1000, Some(1300)), cue(4, 2000, Some(3000))]);
        let w = words(&l, 4000);
        assert!(!w[0].held() && w[1].held());
        assert_eq!(rest(&w, 400), Some(600));
        assert_eq!(rest(&w, 1100), Some(0));
        assert_eq!(rest(&w, 1500), Some(500));
        assert_eq!(rest(&w, 3200), Some(0), "held letters still settle");
        assert_eq!(rest(&w, 3700), None);
    }
    #[test]
    fn the_light_goes_through_syllables_and_back() {
        let w = Word { start: 0, end: 10, from: 0, until: 1000, cues: vec![(0, 0), (4, 800)], letters: 10 };
        let place = |at: usize| at as f32 / 10.;
        assert!((progress(&w, 400, place) - 0.2).abs() < 1e-3);
        assert!((progress(&w, 900, place) - 0.7).abs() < 1e-3);
        for x in [0.1, 0.4, 0.55, 1.] {
            let t = moment(&w, x, place);
            assert!((progress(&w, t as u64, place) - x).abs() < 0.01, "{x}")
        }
    }
    #[test]
    fn dots_stand_for_music_without_words() {
        let l = lyrics::Lyrics {
            lines: vec![
                line("one", 5000, vec![cue(0, 5000, Some(5400))]),
                line("two", 6000, vec![cue(0, 6000, Some(6400))]),
                line("♪", 8000, vec![]),
                line("three", 20_000, vec![cue(0, 20_000, Some(20_500))]),
                line("four", 30_000, vec![]),
            ],
            ..Default::default()
        };
        let r: Vec<_> = rows(&l, 40_000).into_iter().map(|r| (r.line, r.from, r.until)).collect();
        assert_eq!(r, [(None, 0, 5000), (Some(0), 5000, 6000), (Some(1), 6000, 8000), (None, 8000, 20_000), (Some(3), 20_000, 30_000), (None, 20_500, 30_000), (Some(4), 30_000, 40_000)]);
        let unsynced = lyrics::Lyrics { sync_type: "UNSYNCED".into(), ..l };
        assert_eq!(rows(&unsynced, 40_000).len(), 5);
    }

    #[test]
    fn focus_holds_lead_until_supporting_vocals_finish() {
        let mut a = line("Lead A", 15_902, vec![cue(0, 15_902, Some(16_564))]);
        a.background_words = Some("Harmony A".into());
        a.background_syllables = vec![cue(0, 16_732, Some(17_660))];
        let b = line("Lead B", 17_669, vec![cue(0, 17_669, Some(18_330))]);
        let mut c = line("Lead C", 35_223, vec![cue(0, 35_223, Some(36_282))]);
        c.background_words = Some("Harmony C".into());
        c.background_syllables = vec![cue(0, 36_421, Some(36_739))];
        let d = line("Lead D", 36_711, vec![cue(0, 36_711, Some(38_090))]);
        let l = lyrics::Lyrics { sync_type: "LINE_SYNCED".into(), lines: vec![a, b, c, d], ..Default::default() };
        let r = rows(&l, 40_000);
        let row_line = |now| focused_row(&r, &l, now).and_then(|idx| r[idx].line);
        assert_eq!(row_line(17_000), Some(0));
        assert_eq!(row_line(17_659), Some(0));
        assert_eq!(row_line(17_669), Some(1));
        assert_eq!(row_line(36_710), Some(2));
        assert_eq!(row_line(36_720), Some(3));
        assert_eq!(row_line(36_739), Some(3));
        // Backward seek recomputes purely from time.
        assert_eq!(row_line(16_500), Some(0));
    }

    #[test]
    fn standalone_supporting_vocals_stay_visible_in_rows() {
        let mut bg = line("Quiet backing voice", 17_000, vec![cue(0, 17_000, Some(21_000))]);
        bg.is_background = true;
        let l = lyrics::Lyrics {
            sync_type: "LINE_SYNCED".into(),
            lines: vec![
                line("Starting to fade", 15_000, vec![]),
                bg,
                line("Next main lyric", 19_000, vec![]),
            ],
            ..Default::default()
        };
        let r = rows(&l, 25_000);
        let indices: Vec<usize> = r.iter().filter_map(|row| row.line).collect();
        assert_eq!(indices, vec![0, 1, 2]);
        assert_eq!(next_supporting_transition(&l, 16_000), Some(1_000));
        assert_eq!(next_supporting_transition(&l, 18_000), Some(3_000));
    }

    #[test]
    fn nobody_sings_between_lines_and_at_the_end() {
        let row = |line, from, until| Row { line, from, until, words: Vec::new() };
        let all = [row(None, 0, 8000), row(Some(0), 8000, 12_000), row(None, 12_000, 15_000), row(Some(1), 15_000, 18_000)];
        assert!(alone(&all, 0, 100, 40_000) && !alone(&all, 0, 7500, 40_000), "closed before the voice begins");
        assert!(!alone(&all, 1, 9000, 40_000));
        assert!(!alone(&all, 2, 12_500, 40_000), "a short breath");
        assert!(!alone(&all, 3, 16_000, 40_000) && alone(&all, 3, 20_000, 40_000));
        assert!(!alone(&all, 3, 20_000, 22_000));
    }

    #[test]
    fn attached_supporting_words_builds_karaoke_spans() {
        let mut a = line("And pump it", 15_902, vec![cue(0, 15_902, Some(16_564))]);
        a.background_words = Some("(Louder)".into());
        a.background_syllables = vec![cue(0, 16_732, Some(17_660))];
        let (text, window, w) = attached_supporting_words(&a).unwrap();
        assert_eq!(text, "(Louder)");
        assert_eq!(window, Some((16_732, 17_660)));
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].from, 16_732);
    }

    #[test]
    fn overlapping_vocals_and_adlibs_stay_simultaneously_active() {
        let mut a = line("Hold on tight to me", 10_000, vec![cue(0, 10_000, Some(15_000))]);
        a.end_ms = Some(15_000);
        let mut adlib = line("(Yeah, yeah)", 11_500, vec![cue(0, 11_500, Some(12_400))]);
        adlib.end_ms = Some(12_400);
        let mut duet = line("I won't let go", 13_500, vec![cue(0, 13_500, Some(17_000))]);
        duet.end_ms = Some(17_000);
        let l = lyrics::Lyrics {
            sync_type: "LINE_SYNCED".into(),
            lines: vec![a, adlib, duet],
            ..Default::default()
        };
        let r = rows(&l, 20_000);
        // Overlapping lead keeps its full explicit duration rather than truncating at the ad-lib.
        assert_eq!(interval(&l, 0, 20_000), 5_000);
        // No phantom instrumental dots inserted between overlapping vocals.
        assert!(r.iter().skip(1).all(|row| row.line.is_some()));

        let active_lines = |now: u64| -> Vec<usize> {
            let f = focused_row(&r, &l, now);
            r.iter()
                .enumerate()
                .filter(|&(idx, _)| is_row_active(&r, &l, idx, f, now))
                .filter_map(|(_, row)| row.line)
                .collect()
        };
        let focused_line = |now: u64| focused_row(&r, &l, now).and_then(|idx| r[idx].line);

        // During nested ad-lib: both lead and ad-lib are active, scroll stays anchored on lead.
        assert_eq!(active_lines(12_000), vec![0, 1]);
        assert_eq!(focused_line(12_000), Some(0));
        // After ad-lib ends while lead still sings: only lead is active, scroll still on lead.
        assert_eq!(active_lines(12_800), vec![0]);
        assert_eq!(focused_line(12_800), Some(0));
        // During duet overlap extending past lead: both lead and duet are active, scroll advances monotonically.
        assert_eq!(active_lines(14_200), vec![0, 2]);
        assert_eq!(focused_line(14_200), Some(2));
        // After lead ends: only duet stays active.
        assert_eq!(active_lines(15_500), vec![2]);
        assert_eq!(focused_line(15_500), Some(2));
        // Wakeup schedule hits exact overlap end without spinning.
        assert_eq!(next_lyric_transition(&r, &l, 12_000), Some(400));
        assert_eq!(next_lyric_transition(&r, &l, 14_200), Some(800));
    }

    #[test]
    fn simultaneous_start_lrc_lines_both_stay_active() {
        let l = lyrics::Lyrics {
            sync_type: "LINE_SYNCED".into(),
            lines: vec![
                line("Voice one", 5_000, vec![]),
                line("Voice two", 5_000, vec![]),
                line("Next line", 9_000, vec![]),
            ],
            ..Default::default()
        };
        assert_eq!(interval(&l, 0, 15_000), 4_000);
        assert_eq!(interval(&l, 1, 15_000), 4_000);
        let r = rows(&l, 15_000);
        let f = focused_row(&r, &l, 6_000);
        let active: Vec<usize> = r
            .iter()
            .enumerate()
            .filter(|&(idx, _)| is_row_active(&r, &l, idx, f, 6_000))
            .filter_map(|(_, row)| row.line)
            .collect();
        assert_eq!(active, vec![0, 1]);
    }

}
