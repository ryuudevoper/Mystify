//! Tells a voice from the noises an open microphone sends: keys, fans, hum, breath.
//!
//! A voice has a pitch between about 90 and 400 Hz that moves. Keys are too short, fans have no
//! pitch, and the hum of a power supply never moves. Sound is only measured here, never kept.

/// What [`Listener`] takes: mono at this rate.
pub const RATE: u32 = 16_000;
const FRAME: usize = 512;
const HOP: usize = 256;
const LAGS: std::ops::RangeInclusive<usize> = 40..=178;
/// Quieter than this is nobody, -50 dBFS.
const QUIET: f32 = 0.003;
/// How alike two periods have to be, 1 is the same.
const PITCHED: f32 = 0.6;
/// Frames that are looked at together, about 190 ms, and how many of them need a pitch.
const RECENT: usize = 12;
const NEEDED: usize = 6;
/// A pitch that stays put for this many frames, about 0.6 s, is a machine.
const STEADY: usize = 38;

#[derive(Default)]
pub struct Listener {
    samples: Vec<f32>,
    /// One bit per frame, the latest one lowest.
    pitched: u32,
    lag: f32,
    level: f32,
    same: usize,
}

impl Listener {
    /// Whether the latest sound is somebody talking.
    pub fn hear(&mut self, samples: &[f32]) -> bool {
        self.samples.extend_from_slice(samples);
        let mut from = 0;
        while self.samples.len() - from >= FRAME {
            let frame: [f32; FRAME] = self.samples[from..from + FRAME].try_into().unwrap();
            self.frame(&frame);
            from += HOP;
        }
        self.samples.drain(..from);
        self.talking()
    }

    pub fn talking(&self) -> bool {
        self.same < STEADY && (self.pitched & ((1 << RECENT) - 1)).count_ones() as usize >= NEEDED
    }

    fn frame(&mut self, frame: &[f32; FRAME]) {
        let level = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
        // A key rings for a few milliseconds, a voice fills the frame.
        let half = |part: &[f32]| part.iter().map(|s| s * s).sum::<f32>();
        let (a, b) = (half(&frame[..FRAME / 2]), half(&frame[FRAME / 2..]));
        let found = if level < QUIET || a.min(b) < a.max(b) * 0.12 { None } else { pitch(frame) };
        self.pitched = self.pitched << 1 | u32::from(found.is_some());
        let Some(lag) = found else {
            self.same = 0;
            return;
        };
        let still = (lag - self.lag).abs() <= 0.6 && (level / self.level.max(1e-6)).ln().abs() < 0.12;
        self.same = if still { self.same + 1 } else { 0 };
        if !still {
            (self.lag, self.level) = (lag, level);
        }
    }
}

/// The length of one period in samples, if the frame repeats itself.
fn pitch(frame: &[f32; FRAME]) -> Option<f32> {
    let mean = frame.iter().sum::<f32>() / FRAME as f32;
    let alike = |lag: usize| {
        let (mut both, mut a, mut b) = (0f32, 1e-9f32, 1e-9f32);
        for (x, y) in frame[..FRAME - lag].iter().zip(&frame[lag..]) {
            let (x, y) = (x - mean, y - mean);
            both += x * y;
            a += x * x;
            b += y * y;
        }
        both / (a * b).sqrt()
    };
    // Rumble is alike at every short distance, a period has a dip before it.
    let mut dipped = alike(*LAGS.start() / 2) < 0.4;
    let (mut best, mut at) = (0., 0);
    for lag in *LAGS.start()..=*LAGS.end() {
        let now = alike(lag);
        dipped |= now < 0.4;
        if dipped && now > best {
            (best, at) = (now, lag);
        }
    }
    (best >= PITCHED).then_some(at as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32 * 2. - 1.
        }
    }

    /// The share of 20 ms steps in which somebody seems to talk.
    fn share(sound: impl FnMut(usize) -> f32) -> f32 {
        let sound: Vec<f32> = (0..RATE as usize * 4).map(sound).collect();
        let mut l = Listener::default();
        let heard: Vec<bool> = sound.chunks(320).map(|c| l.hear(c)).collect();
        heard.iter().filter(|h| **h).count() as f32 / heard.len() as f32
    }

    /// Syllables of a gliding buzz through two resonances, four a second.
    fn voice(base: f32, loud: f32) -> impl FnMut(usize) -> f32 {
        let mut phase = 0f32;
        let mut noise = Noise(7);
        move |i| {
            let t = i as f32 / RATE as f32;
            phase += base * (1. + 0.14 * (t * 5.1).sin() + 0.05 * (t * 13.).sin()) / RATE as f32;
            let tone: f32 = (1..=12).map(|n| {
                let f = base * n as f32;
                let shape = 1. / (1. + ((f - 550.) / 220.).powi(2)) + 0.5 / (1. + ((f - 1500.) / 300.).powi(2)) + 0.08;
                shape * (TAU * phase * n as f32).sin()
            }).sum();
            let syllable = (TAU * 2. * t).sin().abs().powf(0.6);
            loud * (tone * syllable * 0.4 + noise.next() * 0.03)
        }
    }

    #[test]
    fn low_high_and_quiet_voices_are_heard() {
        for (base, loud) in [(105., 0.3), (150., 0.3), (220., 0.3), (300., 0.3), (150., 0.03)] {
            let s = share(voice(base, loud));
            assert!(s > 0.7, "{base} Hz at {loud}: {s}");
        }
    }
    #[test]
    fn a_voice_is_heard_soon() {
        let mut l = Listener::default();
        let mut v = voice(150., 0.3);
        let at = (0..50).position(|n| {
            let c: Vec<f32> = (0..320).map(|i| v(n * 320 + i)).collect();
            l.hear(&c)
        });
        assert!(at.is_some_and(|n| n <= 10), "{at:?}");
    }
    #[test]
    fn a_fan_and_silence_are_nobody() {
        let mut noise = Noise(3);
        assert!(share(|_| noise.next() * 0.2) < 0.01);
        let (mut noise, mut low) = (Noise(9), 0.);
        assert!(share(|_| { low += (noise.next() - low) * 0.05; low }) < 0.05);
        assert_eq!(share(|_| 0.), 0.);
    }
    #[test]
    fn keys_are_nobody() {
        let mut noise = Noise(5);
        let s = share(|i| {
            let since = (i % 2100) as f32 / RATE as f32;
            (noise.next() * 0.5 + (TAU * 310. * since).sin() * 0.5) * (-since * 90.).exp()
        });
        assert!(s < 0.02, "{s}");
    }
    #[test]
    fn hum_is_nobody_after_a_moment() {
        for f in [100., 120., 180.] {
            let s = share(|i| {
                let t = i as f32 / RATE as f32;
                0.1 * (TAU * f * t).sin() + 0.05 * (TAU * 2. * f * t).sin()
            });
            assert!(s < 0.2, "{f} Hz: {s}");
        }
    }
    #[test]
    fn breath_is_nobody() {
        let mut noise = Noise(11);
        let s = share(|i| noise.next() * 0.1 * (TAU * 0.4 * i as f32 / RATE as f32).sin().abs());
        assert!(s < 0.01, "{s}");
    }
}
