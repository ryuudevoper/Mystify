//! Lyrics page with the colors of the cover drifting behind the words.
use super::*;
use rust_glass::paint::Liquid;

/// Colors taken from a cover, the most present one first.
pub type Tones = [Color; 4];

const HUES: usize = 12;
/// A cover is judged by about this many of its pixels.
const SAMPLES: usize = 4096;
/// Seconds until the colors of the next song are everywhere, if the listener has not chosen.
pub const TURN: u8 = 5;
pub const LONGEST_TURN: u8 = 10;
/// Lines blur by one of these, in em, so that the atlas holds few versions of a letter.
const SOFT: [f32; 3] = [0.08, 0.14, 0.22];

/// Dark enough for white words, and never paler than the cover is.
fn tame(c: Color) -> Color {
    let (hue, sat, value) = c.to_hsv();
    let sat = if sat < 0.12 { sat } else { (sat * 1.25).clamp(0.45, 0.95) };
    let c = Color::from_hsv(hue, sat, value.clamp(0.30, 0.88));
    let luma = c.luma();
    if luma > 0.40 { Color::BLACK.lerp(c, 0.40 / luma) } else { c }
}

/// Four colors around a single one, for songs whose cover has not arrived.
pub fn from_one(c: Color) -> Tones {
    let (hue, sat, value) = c.to_hsv();
    [(0., 1.), (0.02, 0.72), (0.97, 0.86), (0.99, 0.5)].map(|(turn, v)| tame(Color::from_hsv((hue + turn).fract(), sat, value * v)))
}

/// The colors that stand out in an RGBA picture.
pub fn tones(rgba: &[u8]) -> Tones {
    let step = (rgba.len() / 4 / SAMPLES).max(1);
    // Sum of the colors and their weight, by hue. The last one is for greys.
    let mut bins = [([0f32; 3], 0f32); HUES + 1];
    for p in rgba.chunks_exact(4).step_by(step) {
        let c = Color::rgb(p[0] as f32 / 255., p[1] as f32 / 255., p[2] as f32 / 255.);
        let (hue, sat, value) = c.to_hsv();
        let (bin, weight) = if sat * value < 0.10 {
            (HUES, 0.04 + value * 0.10)
        } else {
            ((hue * HUES as f32) as usize % HUES, sat * value)
        };
        let (sum, all) = &mut bins[bin];
        for (s, v) in sum.iter_mut().zip([c.r, c.g, c.b]) {
            *s += v * weight
        }
        *all += weight
    }
    let total: f32 = bins.iter().map(|b| b.1).sum();
    bins.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mean = |(s, w): &([f32; 3], f32)| Color::rgb(s[0] / w, s[1] / w, s[2] / w);
    let found: Vec<Color> = bins.iter().filter(|b| b.1 > 0. && b.1 >= total * 0.05).take(4).map(mean).collect();
    match found[..] {
        [] => from_one(Color::gray(0.3)),
        [one] => from_one(one),
        // With fewer than four the first ones come back darker, so nothing shows that the cover lacks.
        _ => std::array::from_fn(|n| match found.get(n) {
            Some(&c) => tame(c),
            None => Color::BLACK.lerp(tame(found[n % found.len()]), 0.55),
        }),
    }
}

/// The colors that stand out in a video of NV12 frames.
pub fn video_tones(frames: &[Arc<Vec<u8>>], width: usize, height: usize) -> Tones {
    let mut rgba = Vec::new();
    for frame in frames.iter().step_by((frames.len() / 4).max(1)) {
        let Some((luma, chroma)) = frame.split_at_checked(width * height) else { continue };
        for (n, uv) in chroma.chunks_exact(2).enumerate().step_by(7) {
            let (x, y) = (n % (width / 2) * 2, n / (width / 2) * 2);
            let Some(&l) = luma.get(y * width + x) else { break };
            let l = 1.164 * (l as f32 - 16.);
            let (u, v) = (uv[0] as f32 - 128., uv[1] as f32 - 128.);
            rgba.extend([l + 1.793 * v, l - 0.213 * u - 0.533 * v, l + 2.112 * u, 255.].map(|c| c.clamp(0., 255.) as u8))
        }
    }
    // Videos are often pale. A faint color is made one that can be seen, and a grey stays grey.
    tones(&rgba).map(|c| {
        let (hue, sat, value) = c.to_hsv();
        if (0.04..0.36).contains(&sat) { Color::from_hsv(hue, (sat * 2.6).min(0.36), value) } else { c }
    })
}

fn color_of(tones: &Tones) -> f32 {
    tones.iter().map(|c| c.to_hsv().1).sum::<f32>() / tones.len() as f32
}

/// Whether there is little color. The skin of a person on a grey cover is not enough.
fn grey(tones: &Tones) -> bool {
    color_of(tones) < 0.32
}

/// Greys next to a color take on some of it, or they make it look dirty where they meet.
fn clear(tones: Tones) -> Tones {
    let vivid = |c: &Color| c.to_hsv().1 * c.to_hsv().2;
    let main = tones.into_iter().max_by(|a, b| vivid(a).total_cmp(&vivid(b))).unwrap_or(tones[0]);
    let (hue, sat, _) = main.to_hsv();
    if sat < 0.3 {
        return tones;
    }
    tones.map(|c| {
        let (_, own, value) = c.to_hsv();
        if own < 0.2 { Color::from_hsv(hue, sat * 0.55, value * 0.9) } else { c }
    })
}

/// How a line that is `away` lines from the sung one is softened, in em.
pub fn softness(away: usize) -> f32 {
    SOFT[away.clamp(1, SOFT.len()) - 1]
}

/// Follows the beat of what this computer plays.
#[derive(Default)]
pub struct Pulse {
    bass: mystify_player::Bass,
    at: f64,
    follow: Follow,
    /// The same for cymbals and other high sounds.
    crisp: Follow,
    /// The strongest voice of the last seconds, and how strong it is next to that, from 0 to 1.
    loudest: f32,
    voice: f32,
}
impl Pulse {
    /// As if this had been heard, for films of the interface without sound.
    #[cfg(feature = "lab")]
    #[allow(dead_code)]
    pub fn feign(&mut self, voice: f32, beat: f32, now: f64) {
        (self.voice, self.loudest, self.at, self.follow.beat) = (voice, 1., now, beat)
    }
    #[cfg(feature = "lab")]
    #[allow(dead_code)]
    pub fn feign_crisp(&mut self, hit: f32) {
        self.crisp.beat = hit
    }
    pub fn beat(&self, now: f64) -> f32 {
        if now - self.at < 0.5 { self.follow.beat } else { 0. }
    }
    /// How loud someone sings right now, from 0 to 1. One half where that is not known.
    pub fn voice(&self, now: f64) -> f32 {
        if self.loudest > 0. && now - self.at < 0.5 { self.voice } else { 0.5 }
    }
}

/// Turns the strength of the bass into beats from 0 to 1.
#[derive(Default)]
struct Follow {
    /// The strongest bass of the last seconds, so that quiet songs move as well.
    loud: f32,
    mean: f32,
    beat: f32,
}
impl Follow {
    fn step(&mut self, level: Option<f32>, dt: f32) -> f32 {
        self.pace(level, dt, 0.012, 0.035, 0.24)
    }
    /// `least` is a level that counts as nothing, then the seconds to come up and to go down.
    fn pace(&mut self, level: Option<f32>, dt: f32, least: f32, up: f32, down: f32) -> f32 {
        let near = |seconds: f32| 1. - (-dt / seconds).exp();
        // Samples come in blocks, and nothing new is not silence.
        let hit = level.map_or(0., |level| {
            self.loud = level.max(self.loud * (-dt / 6.).exp()).max(least);
            let hit = ((level - self.mean) / (self.loud * 0.55)).clamp(0., 1.);
            self.mean += (level - self.mean) * near(0.35);
            hit
        });
        self.beat += (hit - self.beat) * if hit > self.beat { near(up) } else { near(down) };
        self.beat
    }
}

/// What the moving colors need to know for a frame.
#[derive(Clone, Copy)]
pub struct Wash {
    pub goal: Tones,
    pub playing: bool,
    pub still: bool,
    pub beat: f32,
    /// How hard a cymbal is hit, if bubbles are to show it.
    pub crisp: Option<f32>,
    /// Whether lines that aren't sung are blurred.
    pub blur: bool,
    pub eco: bool,
    /// Tells songs apart.
    pub song: u64,
    /// Whether `goal` comes from the cover itself, which may still be on its way.
    pub sure: bool,
    /// Whether the next song runs in from a corner.
    pub spread: bool,
    /// Seconds until the colors of the next song are everywhere.
    pub turn: f32,
    /// Whether nobody sings.
    pub solo: bool,
    pub reach: Reach,
}

/// How someone touches the colors, in parts of the area they fill.
#[derive(Clone, Copy, Default)]
pub struct Reach {
    pub pointer: Option<Vec2>,
    pub pressed: bool,
    pub tilt: Vec2,
    /// Where a word is sung, how much the singer makes of it, and what tells it from the others.
    pub word: Option<(Vec2, f32, u64)>,
}

/// What of the moving colors is kept from frame to frame. All places that show them share it.
#[derive(Clone, Copy)]
struct Flow {
    song: u64,
    before: Tones,
    tones: Tones,
    /// How far the colors of this song have come. 1 is everywhere.
    spread: f32,
    open: f32,
    time: f32,
    at: f64,
    /// Seconds the cover of the next song has been waited for.
    waited: f32,
    /// Where the pointer is, a little behind it as in water, and how much the colors give way.
    push: [Spring; 2],
    pushed: Spring,
    pointer: Vec2,
    moved: f64,
    ripple: Vec2,
    rippled: f32,
    tilt: [Spring; 2],
    /// The last word that sent a wave, and the light it left.
    word: u64,
    flare: f32,
    bubbles: Bubbles,
}

/// Small lights that come up with high sounds, a few at a time, each at its own place.
#[derive(Clone, Copy, Default)]
struct Bubbles {
    lit: [f32; 18],
    next: usize,
    before: f32,
    hit: f64,
}
impl Bubbles {
    fn step(&mut self, crisp: Option<f32>, now: f64, passed: f32) -> bool {
        self.lit.iter_mut().for_each(|l| *l *= (-passed / 0.34).exp());
        let level = crisp.unwrap_or(0.);
        // Only where it comes up, or a long cymbal would never stop.
        if level > 0.32 && level > self.before + 0.02 && now - self.hit > 0.085 {
            self.hit = now;
            for _ in 0..2 + (level * 2.) as usize {
                self.lit[self.next] = self.lit[self.next].max(0.35 + 0.65 * level);
                // Far from the last one, and all of them get their turn.
                self.next = (self.next + 7) % self.lit.len()
            }
        }
        self.before = level;
        self.lit.iter().any(|l| *l > 0.01)
    }
    fn paint(&self, p: &mut rust_glass::paint::Painter, a: Rect, time: f32, tones: &Tones) {
        for (n, &lit) in self.lit.iter().enumerate().filter(|(_, l)| **l > 0.01) {
            let own = |k: f32| (n as f32 * k + 0.37).fract();
            // Evenly spread, and wandering a little so that no place is ever the same.
            let x = own(0.618_034) + 0.03 * (time * 0.21 + n as f32).sin();
            let y = own(0.754_878) + 0.04 * (time * 0.17 + n as f32 * 1.7).cos();
            let r = (a.width().min(a.height()) * (0.016 + 0.026 * own(0.41))).clamp(7., 36.) * (0.60 + 0.55 * lit);
            let c = Rect::from_center_size(vec2(a.left() + a.width() * x.clamp(0.02, 0.98), a.top() + a.height() * (y.clamp(0.03, 0.97) - 0.012 * lit)), Vec2::splat(2. * r));
            let (hue, sat, _) = tones[n % 3].to_hsv();
            let color = Color::from_hsv(hue, sat * 0.62, 1.);
            // Words begin on the left.
            let seen = lit * (0.45 + 0.55 * x.clamp(0., 1.));
            p.shadow(c, Corner::Capsule, r * 0.8, color.fade(0.20 * seen));
            p.shadow(c.shrink(r * 0.22), Corner::Capsule, r * 0.22, color.fade(0.42 * seen))
        }
    }
}
impl Flow {
    fn new(w: &Wash, now: f64) -> Self {
        Self { song: w.song, before: w.goal, tones: w.goal, spread: 1., open: 0., time: 0., at: now, waited: 0., push: Default::default(), pushed: Spring::new(0.), pointer: Vec2::ZERO, moved: f64::NEG_INFINITY, ripple: Vec2::ZERO, rippled: 1., tilt: Default::default(), word: 0, flare: 0., bubbles: Bubbles::default() }
    }

    /// Moves on to `now` and tells whether anything is still on its way.
    fn step(&mut self, w: &Wash, now: f64) -> bool {
        let passed = (now - self.at).clamp(0., 0.25) as f32;
        self.at = now;
        let near = |seconds: f32| if w.still { 1. } else { 1. - (-passed * 3. / seconds).exp() };
        let mut moving = false;
        if w.song != self.song && !w.sure && !w.still && self.waited < 1.5 {
            // The colors of the last song stay until those of this one are known.
            self.waited += passed;
            moving = true
        } else {
            // One that is still running in goes on with the newest colors.
            if w.song != self.song && w.spread && !w.still && self.spread >= 1. {
                (self.before, self.tones, self.spread) = (self.tones, w.goal, 0.);
            }
            (self.song, self.waited) = (w.song, 0.);
            for (c, to) in self.tones.iter_mut().zip(w.goal) {
                *c = c.lerp(to, near(w.turn));
                let off = (c.r - to.r).abs().max((c.g - to.g).abs()).max((c.b - to.b).abs());
                if off < 0.004 { *c = to } else { moving = true }
            }
        }
        if self.spread < 1. {
            self.spread = if w.still { 1. } else { (self.spread + passed / w.turn).min(1.) };
            moving = true
        }
        let open = if w.solo { 1. } else { 0. };
        // Opens slowly and is closed again when the voice comes back.
        self.open += (open - self.open) * near(if w.solo { 2.4 } else { 1.1 });
        if (open - self.open).abs() < 0.004 { self.open = open } else { moving = true }
        if w.playing && !w.still {
            self.time += passed * (1. + 0.5 * self.open)
        }
        moving |= self.bubbles.step(w.crisp.filter(|_| !w.still), now, passed);
        self.touch(w, now, passed) || moving
    }
}

impl Flow {
    /// Seconds a wave runs, and until a resting pointer is forgotten.
    const RIPPLE: f32 = 1.5;
    const RESTS: f64 = 1.6;

    fn touch(&mut self, w: &Wash, now: f64, passed: f32) -> bool {
        if w.still {
            (self.pushed, self.rippled, self.tilt) = (Spring::new(0.), 1., Default::default());
            return false;
        }
        if let Some(p) = w.reach.pointer {
            if (p - self.pointer).length() > 0.002 {
                if self.pushed.value < 0.02 {
                    // It comes in where the pointer is, not from where it last was.
                    self.push = [Spring::new(p.x), Spring::new(p.y)]
                }
                (self.pointer, self.moved) = (p, now)
            }
            if w.reach.pressed {
                (self.ripple, self.rippled) = (p, 0.)
            }
        }
        self.flare *= (-passed / 0.45).exp();
        if let Some((at, heavy, key)) = w.reach.word.filter(|x| x.2 != self.word) {
            self.word = key;
            self.flare = self.flare.max(0.08 + 0.42 * heavy);
            // Long notes go through the colors like a stone through water.
            if heavy > 0.7 {
                (self.ripple, self.rippled) = (at, 0.)
            }
        }
        let there = w.reach.pointer.is_some() && now - self.moved < Self::RESTS;
        let mut moving = self.pushed.step(there as u32 as f32, Tuning::new(if there { 0.5 } else { 1.4 }, 1.), passed);
        for (s, to) in self.push.iter_mut().zip([self.pointer.x, self.pointer.y]) {
            moving |= s.step(to, Tuning::new(0.55, 1.), passed)
        }
        for (s, to) in self.tilt.iter_mut().zip([w.reach.tilt.x, w.reach.tilt.y]) {
            moving |= s.step(to, Tuning::new(0.7, 1.), passed)
        }
        if self.rippled < 1. {
            self.rippled = (self.rippled + passed / Self::RIPPLE).min(1.);
            moving = true
        }
        moving || there || self.flare > 0.004
    }
}

impl Desk {
    /// How far into a beat the song is, 0 between beats.
    fn beat(&mut self, now: f64) -> f32 {
        let pulse = &mut self.v.pulse;
        let dt = (now - pulse.at) as f32;
        if dt <= 0. {
            return pulse.follow.beat;
        }
        pulse.at = now;
        if dt > 1. {
            pulse.crisp = Follow::default();
            pulse.follow = Follow::default();
        }
        let level = pulse.bass.read(self.player.equalizer());
        if level.is_some() {
            let heard = pulse.bass.voice();
            pulse.loudest = heard.max(pulse.loudest * (-dt / 5.).exp()).max(0.01);
            let goal = (heard / pulse.loudest).clamp(0., 1.);
            pulse.voice += (goal - pulse.voice) * (1. - (-dt / if goal > pulse.voice { 0.05 } else { 0.22 }).exp())
        }
        pulse.crisp.pace(level.map(|_| pulse.bass.treble()), dt.min(0.1), 0.004, 0.010, 0.09);
        pulse.follow.step(level, dt.min(0.1))
    }

    pub fn wash(&mut self, now: f64, reduce: bool) -> Wash {
        let song = self.audio.now_playing.as_ref();
        let cover = song.and_then(|t| self.art.tones(&t.art));
        // The video next to the lyrics comes a little later than the cover.
        let filming = song.is_some_and(|t| t.uri != self.movie.uri || self.movie.available != Some(false) && self.movie.frames.is_empty());
        let film = !self.extra.no_lyric_film;
        let awaited = film && self.extra.canvas && now - self.movie.last_visible < 1. && filming;
        let sure = cover.is_some() && !awaited;
        let id = song.map_or(0, |t| Id::new(&t.uri).0);
        let goal = song
            .and_then(|t| cover.or_else(|| t.color.map(|c| from_one(Color::hex(c)))))
            .unwrap_or_else(|| from_one(Color::gray(0.3)));
        // What is seen next to the lyrics counts more than the cover, which may look quite different.
        // A video that isn't shown still has the colors that a grey cover lacks.
        let seen = self.has_video();
        let video = self.movie.tones.filter(|v| {
            film && song.is_some_and(|t| t.uri == self.movie.uri) && if seen { color_of(v) > 0.10 } else { grey(&goal) && !grey(v) }
        });
        let goal = clear(video.unwrap_or(goal));
        let still = self.extra.reduce || reduce || self.extra.graphics == Graphics::Off;
        let playing = self.audio.is_playing();
        // Another device sends no sound that could be followed.
        let (pulse, bubbles) = (!self.extra.no_lyric_pulse, self.extra.lyric_bubbles);
        let heard = playing && !still && (pulse || bubbles) && self.remote_target().is_none();
        let beat = if heard { self.beat(now) } else { 0. };
        let beat = if pulse { beat } else { 0. };
        let crisp = (heard && bubbles).then_some(self.v.pulse.crisp.beat);
        let eco = self.extra.eco;
        let blur = !eco && !self.extra.no_lyric_blur && self.extra.graphics != Graphics::Off;
        Wash { goal, playing, still, beat, crisp, blur, eco, song: id, sure, spread: !self.extra.no_lyric_spread, turn: self.extra.lyric_turn() as f32, solo: false, reach: Default::default() }
    }

    /// Whether lyrics that fill the page are drawn in this style.
    pub fn living(&self) -> bool {
        self.extra.lively(self.extra.no_lyric_live)
    }

    /// Paints the drifting colors over `a`. `behind` puts them behind all widgets.
    pub fn living_wash(&mut self, ui: &mut Ui, a: Rect, corner: f32, behind: bool, shown: f32) {
        if shown > 0.002 {
            let mut wash = self.wash(ui.ctx.time, ui.ctx.theme.reduce_motion);
            self.v.washed = ui.ctx.time;
            let (solo, at) = self.v.solo;
            // The lyrics are drawn after this and speak of the last frame, unless they are gone.
            wash.solo = solo && !wash.still && !self.extra.no_lyric_solo && (!wash.playing || ui.ctx.time - at < 0.5);
            if self.extra.lively(self.extra.no_lyric_touch) {
                let input = &ui.ctx.input;
                let pointer = input.pointer.filter(|p| input.focused && a.contains(*p));
                // A finger that only rests or scrolls leaves its wave and nothing more.
                wash.reach = Reach {
                    pointer: pointer.map(|p| vec2((p.x - a.left()) / a.width().max(1.), (p.y - a.top()) / a.height().max(1.))),
                    pressed: input.pressed,
                    tilt: phone::tilt(),
                    word: None,
                }
            }
            if self.voiced_lyrics() && !wash.still {
                // The colors lie far behind the lines, so they go along with them, but less.
                let (by, when) = self.v.lyric_drift;
                if ui.ctx.time - when < 0.2 {
                    wash.reach.tilt += vec2(0., (by * 2.6).clamp(-0.8, 0.8))
                }
                let (at, heavy, key, when) = self.v.sung_word;
                wash.reach.word = (ui.ctx.time - when < 0.2 && !wash.still).then(|| (vec2((at.x - a.left()) / a.width().max(1.), (at.y - a.top()) / a.height().max(1.)), heavy, key))
            }
            paint(ui, a, corner, behind, shown, &wash)
        }
    }

    /// Whether the words of large lyrics move with the voice.
    pub fn voiced_lyrics(&self) -> bool {
        self.living() && self.extra.lively(self.extra.no_lyric_voice) && !self.extra.reduce
    }

    /// Whether the colors move behind the big player as well when it shows no lyrics.
    pub fn living_player(&self) -> bool {
        self.living() && self.extra.lively(self.extra.no_player_live)
    }
}

/// The strongest color that is seen behind the lyrics, bright enough for words.
pub fn vivid(ctx: &mut Context) -> Color {
    let tones = ctx.try_get::<Flow>(Id::new("living-wash")).map_or([Color::WHITE; 4], |f| f.tones);
    let strength = |c: &Color| { let (_, s, v) = c.to_hsv(); s * (0.3 + v) };
    let best = tones.into_iter().max_by(|a, b| strength(a).total_cmp(&strength(b))).unwrap_or(Color::WHITE);
    let (hue, sat, _) = best.to_hsv();
    // Greys stay white.
    let c = Color::from_hsv(hue, if sat < 0.12 { 0. } else { sat.clamp(0.45, 0.78) }, 1.);
    let luma = c.luma();
    if luma < 0.55 { c.lerp(Color::WHITE, (0.55 - luma) / (1. - luma)) } else { c }
}

pub fn paint(ui: &mut Ui, a: Rect, corner: f32, behind: bool, shown: f32, wash: &Wash) {
    let id = Id::new("living-wash");
    let now = ui.ctx.time;
    let mut flow = ui.ctx.try_get::<Flow>(id).unwrap_or_else(|| Flow::new(wash, now));
    let moving = flow.step(wash, now);
    ui.ctx.set(id, flow);
    let opacity = if behind { shown } else { shown * ui.opacity };
    let mut p = if behind { ui.ctx.background() } else { ui.painter() };
    p.opacity = opacity;
    // Square corners need none, and it would be looked at for every pixel.
    let mask = if corner > 0. { p.add_mask(a, corner, false, Default::default()) } else { 0 };
    p.with_mask(mask, |p| {
        let look = Liquid {
            colors: flow.tones, time: flow.time, beat: wash.beat.max(flow.flare * 0.85), open: flow.open, spread: 1., corner: 0,
            push: vec2(flow.push[0].value, flow.push[1].value), pushed: flow.pushed.value,
            ripple: flow.ripple, rippled: flow.rippled,
            tilt: vec2(flow.tilt[0].value, flow.tilt[1].value),
        };
        if flow.spread < 1. {
            p.liquid(a, &Liquid { colors: flow.before, ..look });
        }
        // Slow to come in and to settle.
        let spread = flow.spread * flow.spread * (3. - 2. * flow.spread);
        p.liquid(a, &Liquid { spread, corner: (flow.song % 4) as u32, ..look });
        flow.bubbles.paint(p, a, flow.time, &flow.tones)
    });
    drop(p);
    if (wash.playing || moving) && !wash.still {
        // As often as the words at least, or the picture stutters whenever none of them moves.
        ui.ctx.request_repaint_after(Duration::from_millis(if wash.eco { 33 } else { 8 }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubbles_come_with_each_hit_and_go() {
        let mut b = Bubbles::default();
        let count = |b: &mut Bubbles, level, from: f64| { b.step(Some(level), from, 0.016); b.lit.iter().filter(|l| **l > 0.3).count() };
        assert_eq!(count(&mut b, 0.1, 1.), 0);
        let first = count(&mut b, 0.8, 1.1);
        assert!((2..=4).contains(&first));
        // One long sound is one hit.
        assert_eq!(count(&mut b, 0.8, 1.3), first);
        count(&mut b, 0.1, 1.4);
        assert!(count(&mut b, 0.9, 1.5) > first);
        for n in 0..200 { b.step(None, 2. + n as f64 * 0.016, 0.016); }
        assert!(!b.step(None, 6., 0.016));
    }

    fn picture(parts: &[([u8; 3], usize)]) -> Vec<u8> {
        parts.iter().flat_map(|(c, n)| std::iter::repeat_n([c[0], c[1], c[2], 255], *n)).flatten().collect()
    }

    #[test]
    fn strong_colors_win_over_black() {
        let [first, second, ..] = tones(&picture(&[([4, 4, 6], 700), ([240, 60, 10], 200), ([20, 60, 220], 100)]));
        assert!(first.r > first.g * 2. && first.r > first.b * 2., "{first:?}");
        assert!(second.b > second.r * 2., "{second:?}");
    }

    #[test]
    fn videos_have_colors_too() {
        // 16 by 16 pixels of a dark yellow, then of a grey.
        let frame = |y: u8, u: u8, v: u8| Arc::new([vec![y; 256], [u, v].repeat(64)].concat());
        let yellow = video_tones(&[frame(130, 60, 140)], 16, 16);
        assert!(!grey(&yellow) && yellow[0].r > yellow[0].b * 2. && yellow[0].g > yellow[0].b * 2., "{yellow:?}");
        assert!(color_of(&video_tones(&[frame(130, 128, 128)], 16, 16)) < 0.02);
        // A pale green is seen as green.
        let pale = video_tones(&[frame(95, 124, 124)], 16, 16);
        assert!(color_of(&pale) > 0.10 && pale[0].g > pale[0].r && pale[0].g > pale[0].b, "{pale:?}");
        assert!(grey(&video_tones(&[Arc::new(vec![0; 3])], 16, 16)));
    }

    #[test]
    fn a_face_on_a_grey_cover_leaves_it_grey() {
        assert!(grey(&tones(&picture(&[([60, 58, 56], 700), ([175, 120, 97], 120)]))));
        assert!(!grey(&tones(&picture(&[([112, 80, 39], 400), ([84, 73, 46], 400), ([145, 93, 47], 200)]))));
        assert!(!grey(&tones(&picture(&[([60, 58, 56], 500), ([240, 60, 10], 300)]))));
    }

    #[test]
    fn grey_covers_stay_grey_and_words_stay_readable() {
        for c in tones(&picture(&[([128, 128, 128], 900)])) {
            assert!((c.r - c.b).abs() < 0.02, "{c:?}");
        }
        for rgb in [[255, 255, 255], [255, 240, 0], [0, 255, 255], [255, 90, 0]] {
            for c in tones(&picture(&[(rgb, 500)])) {
                assert!(c.luma() <= 0.41, "{rgb:?} {c:?}");
            }
        }
        assert_eq!(tones(&[]).len(), 4);
    }

    /// `LAB_OUT` names the folder.
    #[test]
    #[ignore = "requires a GPU, draws pictures"]
    fn pictures_of_the_colors() {
        struct Demo(Wash);
        impl App for Demo {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                let a = ctx.screen;
                region(ctx, "colors", a, |ui| {
                    paint(ui, a, 0., false, 1., &Wash { goal: clear(self.0.goal), ..self.0 });
                    for (n, alpha) in [0.42, 1., 0.42, 0.3].into_iter().enumerate() {
                        text(ui, sub(a, 60., 90. + n as f32 * 100., 800., 60.), "Acting all okay", 46., Weight::Bold, Color::white(alpha))
                    }
                })
            }
        }
        let out = std::path::PathBuf::from(std::env::var("LAB_OUT").unwrap());
        let two = |a, b, c, d| tones(&picture(&[(a, 40), (b, 30), (c, 20), (d, 10)]));
        let songs = [
            ("amarelo", two([170, 130, 20], [120, 118, 110], [90, 66, 20], [60, 60, 60])),
            ("colorido", two([40, 90, 200], [230, 120, 40], [220, 180, 70], [120, 50, 160])),
            ("vermelho", two([150, 20, 30], [70, 70, 74], [60, 12, 18], [200, 60, 50])),
            ("cinza", tones(&picture(&[([150, 150, 150], 60), ([70, 70, 70], 40)]))),
        ];
        for (name, goal) in songs {
            let mut host = rust_glass::headless::Headless::new(1343, 818, 1.).unwrap();
            for (step, beat) in [(0, 0.), (12, 0.), (12, 1.)].into_iter().enumerate().map(|(n, (more, beat))| ((n, more), beat)) {
                let mut app = Demo(Wash { goal, playing: true, still: false, beat, crisp: None, blur: true, eco: false, song: 0, sure: true, spread: true, turn: 2.2, solo: false, reach: Default::default() });
                for _ in 0..2 + step.1 * 4 {
                    host.step(&mut app, 0.25, &[])
                }
                let file = out.join(format!("{name}-{}.png", step.0));
                image::save_buffer(file, &host.pixels(), 1343, 818, image::ColorType::Rgba8).unwrap()
            }
        }
    }

    #[test]
    fn the_next_song_waits_for_its_cover_and_runs_in() {
        let (red, blue) = (from_one(Color::hex(0xa02020)), from_one(Color::hex(0x2040a0)));
        let mut w = Wash { goal: red, playing: true, still: false, beat: 0., crisp: None, blur: true, eco: false, song: 1, sure: true, spread: true, turn: 2.2, solo: false, reach: Default::default() };
        let mut f = Flow::new(&w, 0.);
        let mut now = 0.;
        let mut run = |f: &mut Flow, w: &Wash, seconds: f64| {
            let end = now + seconds;
            let mut moving = false;
            while now < end {
                now += 1. / 60.;
                moving = f.step(w, now)
            }
            moving
        };
        assert!(!run(&mut f, &w, 0.5));
        (w.song, w.sure, w.goal) = (2, false, from_one(Color::gray(0.3)));
        assert!(run(&mut f, &w, 0.5) && f.tones == red && f.spread == 1.);
        (w.sure, w.goal) = (true, blue);
        assert!(run(&mut f, &w, 1.) && f.before == red && f.tones == blue && (0.3..0.6).contains(&f.spread), "{}", f.spread);
        // Skipped once more while the last one is still running in.
        (w.song, w.goal) = (3, red);
        let spread = f.spread;
        run(&mut f, &w, 0.05);
        assert!(f.spread > spread && f.tones != red);
        assert!(!run(&mut f, &w, 5.) && f.tones == red && f.spread == 1.);
        w.solo = true;
        run(&mut f, &w, 4.);
        assert!(f.open > 0.98);
        w.solo = false;
        run(&mut f, &w, 1.);
        assert!(f.open < 0.1, "{}", f.open);
        (w.song, w.still, w.goal) = (4, true, blue);
        assert!(!run(&mut f, &w, 0.02) && f.tones == blue && f.spread == 1.)
    }

    #[test]
    fn greys_take_on_the_color_beside_them() {
        let (yellow, grey) = (Color::hex(0x8a6a10), Color::gray(0.4));
        let [a, b, ..] = clear([yellow, grey, grey, grey]);
        assert_eq!(a, yellow);
        assert!(b.r > b.b * 1.3 && b.luma() < yellow.luma() * 1.2, "{b:?}");
        assert_eq!(clear([grey; 4]), [grey; 4]);
    }

    #[test]
    fn beats_stand_out_and_steady_bass_does_not() {
        let run = |level: &dyn Fn(usize) -> f32| {
            let mut f = Follow::default();
            // The first seconds teach it how loud the song is.
            (0..600).map(|n| f.step(Some(level(n)), 1. / 60.)).skip(240).collect::<Vec<_>>()
        };
        let ends = |v: &[f32]| (v.iter().copied().fold(1f32, f32::min), v.iter().copied().fold(0f32, f32::max));
        // 120 beats a minute, loud and quiet.
        for gain in [0.3, 0.05] {
            let (low, high) = ends(&run(&|n| if n % 30 < 5 { gain } else { gain * 0.15 }));
            assert!(low < 0.25 && high > 0.6, "{gain}: {low} {high}");
        }
        assert!(ends(&run(&|_| 0.2)).1 < 0.05);
        assert!(ends(&run(&|_| 0.)).1 < 0.01);
    }

    #[test]
    fn lines_get_softer_further_away() {
        assert!(softness(1) < softness(2) && softness(2) < softness(3));
        assert_eq!(softness(40), softness(3));
        assert_eq!(softness(0), softness(1));
    }
}
