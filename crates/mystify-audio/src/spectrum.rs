//! Short-lived tap after equalizer and effect, before the volume. No FFT, locks or allocation in the callback.
use crate::eq::EqShared;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use symphonia::core::dsp::{complex::Complex, fft::Fft};

const N: usize = 4096;
const CAP: usize = N * 2;
#[derive(Debug)]
pub(crate) struct Tap {
    ring: Box<[AtomicU64]>,
    head: AtomicUsize,
    lease: AtomicU32,
}
impl Default for Tap {
    fn default() -> Self {
        Self {
            ring: (0..CAP).map(|_| AtomicU64::new(0)).collect(),
            head: AtomicUsize::new(0),
            lease: AtomicU32::new(0),
        }
    }
}
impl Tap {
    pub fn requested(&self) -> bool {
        self.lease
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    }
    pub fn push(&self, frame: &[f32]) {
        let l = frame[0].to_bits() as u64;
        let r = frame.get(1).copied().unwrap_or(frame[0]).to_bits() as u64;
        let h = self.head.load(Ordering::Relaxed);
        self.ring[h % CAP].store(l | (r << 32), Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
    }
}
pub struct Spectrum {
    fft: Fft,
    bins: Vec<Complex>,
    window: Vec<f32>,
    last: usize,
}
impl Default for Spectrum {
    fn default() -> Self {
        Self {
            fft: Fft::new(N),
            bins: vec![Complex::new(0., 0.); N],
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
                .collect(),
            last: 0,
        }
    }
}
impl Spectrum {
    /// Hann window. Pack L and R into a single complex transform and sum
    /// power in conjugate bins, so out-of-phase stereo stays visible.
    pub fn read(&mut self, eq: &EqShared, edges: &[f32], levels: &mut [f32]) {
        assert_eq!(edges.len(), levels.len() + 1);
        let tap = &eq.tap;
        tap.lease.store(24, Ordering::Relaxed);
        let h = tap.head.load(Ordering::Acquire);
        if h == self.last {
            return;
        }
        self.last = h;
        for i in 0..N {
            let bits = tap.ring[h.wrapping_sub(N).wrapping_add(i) % CAP].load(Ordering::Relaxed);
            self.bins[i] = Complex::new(
                f32::from_bits(bits as u32),
                f32::from_bits((bits >> 32) as u32),
            )
            .scale(self.window[i]);
        }
        self.fft.fft_inplace(&mut self.bins);
        let per = eq.sample_rate() as f32 / N as f32;
        let power = |k: usize| {
            let a = self.bins[k];
            a.re * a.re + a.im * a.im
        };
        for (pair, v) in edges.windows(2).zip(levels) {
            let start = ((pair[0] / per).round() as usize).max(1);
            let end = ((pair[1] / per).round() as usize).max(start + 1).min(N / 2);
            let p = (start..end)
                .map(|k| power(k) + power(N - k))
                .fold(0., f32::max);
            let db = 10. * (p * 4. / (N * N) as f32).max(1e-10).log10();
            let t = ((db + 78.) / 78.).clamp(0., 1.);
            *v += (t - *v) * if t > *v { 0.72 } else { 0.21 };
        }
    }
}

/// How strong the kick and the bass are, from the samples since the last look.
#[derive(Default)]
pub struct Bass {
    last: usize,
    low: [f32; 2],
    mid: [f32; 2],
    high: [f32; 2],
    voice: f32,
    treble: f32,
}
impl Bass {
    /// How strong the tones were in which people sing, at the last [`Self::read`] that heard something.
    pub fn voice(&self) -> f32 {
        self.voice
    }

    /// The same for what is far above that: cymbals, hats and clicks.
    pub fn treble(&self) -> f32 {
        self.treble
    }

    /// `None` while no new samples have come.
    pub fn read(&mut self, eq: &EqShared) -> Option<f32> {
        const CUTOFF: f32 = 110.;
        let tap = &eq.tap;
        tap.lease.store(24, Ordering::Relaxed);
        let h = tap.head.load(Ordering::Acquire);
        // The older half of the ring may be written over while it is read.
        let count = h.wrapping_sub(self.last).min(N);
        self.last = h;
        if count == 0 {
            return None;
        }
        let below = |hz: f32| 1. - (-std::f32::consts::TAU * hz / eq.sample_rate().max(8000) as f32).exp();
        let (part, floor, ceiling, bright) = (below(CUTOFF), below(300.), below(3000.), below(6500.));
        let (mut power, mut voice, mut treble) = (0., 0., 0.);
        for i in 0..count {
            let bits = tap.ring[h.wrapping_sub(count).wrapping_add(i) % CAP].load(Ordering::Relaxed);
            let x = (f32::from_bits(bits as u32) + f32::from_bits((bits >> 32) as u32)) * 0.5;
            let x = if x.is_finite() { x } else { 0. };
            self.low[0] += (x - self.low[0]) * part;
            self.mid[0] += (x - self.mid[0]) * ceiling;
            self.mid[1] += (self.mid[0] - self.mid[1]) * floor;
            voice += (self.mid[0] - self.mid[1]).powi(2);
            // Taken away twice, so that singing leaves little.
            self.high[0] += (x - self.high[0]) * bright;
            let left = x - self.high[0];
            self.high[1] += (left - self.high[1]) * bright;
            treble += (left - self.high[1]).powi(2);
            self.low[1] += (self.low[0] - self.low[1]) * part;
            power += self.low[1] * self.low[1];
        }
        self.voice = (voice / count as f32).sqrt();
        self.treble = (treble / count as f32).sqrt();
        Some((power / count as f32).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bass_hears_low_tones_only() {
        let level = |hz: f32| {
            let (eq, mut bass) = (EqShared::new(), Bass::default());
            assert_eq!(bass.read(&eq), None);
            for i in 0..N {
                let x = (i as f32 * std::f32::consts::TAU * hz / eq.sample_rate() as f32).sin() * 0.5;
                eq.tap.push(&[x, x]);
            }
            let level = bass.read(&eq).unwrap();
            assert_eq!(bass.read(&eq), None);
            (level, bass.treble())
        };
        assert!(level(60.).0 > 0.2 && level(2000.).0 < 0.01);
        assert!(level(11000.).1 > 0.15 && level(1000.).1 < 0.02 && level(60.).1 < 0.001);
    }
    #[test]
    fn locates_antiphase_tone_and_sleeps_when_hidden() {
        let eq = EqShared::new();
        let mut fft = Spectrum::default();
        let mut levels = [0.; 3];
        let edges = [20., 800., 1200., 20000.];
        assert!(!eq.tap.requested());
        fft.read(&eq, &edges, &mut levels);
        assert!(eq.tap.requested());
        for i in 0..N {
            let x = (i as f32 * std::f32::consts::TAU * 1000. / 48000.).sin() * 0.5;
            eq.tap.push(&[x, -x]);
        }
        fft.read(&eq, &edges, &mut levels);
        assert!(
            levels[1] > 0.6 && levels[0] < 0.15 && levels[2] < 0.15,
            "{levels:?}"
        );
        for _ in 0..24 {
            eq.tap.requested();
        }
        assert!(!eq.tap.requested());
    }
    #[test]
    fn level_does_not_depend_on_the_volume() {
        let level = |volume| {
            let eq = std::sync::Arc::new(EqShared::new());
            let (mut fft, mut levels) = (Spectrum::default(), [0.]);
            fft.read(&eq, &[800., 1200.], &mut levels);
            let mut fx = crate::eq::EqRuntime::new(eq.clone(), 48000., 2);
            fx.begin_buffer();
            for i in 0..N {
                let x = (i as f32 * std::f32::consts::TAU * 1000. / 48000.).sin() * 0.5;
                fx.frame(&mut [x, x], volume);
            }
            fft.read(&eq, &[800., 1200.], &mut levels);
            levels[0]
        };
        assert!(level(1.) > 0.6);
        assert_eq!(level(1.), level(0.));
    }
}
