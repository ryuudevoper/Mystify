//! Finds out when the words of a song are sung, by listening to the song itself.
//!
//! A small network says which kind of sound every hundredth of a second is most like, and the words
//! of each line are laid over that so that their letters fit best. It learned from songs whose
//! words were timed by hand. Only its weights are here, in `voice.bin`.
use crate::StreamDecoder;
use symphonia::core::dsp::{complex::Complex, fft::Fft};

/// Kinds of sounds: vowels, hissing, breath, stops, nasals, l and r, w, and nobody singing.
const KINDS: &[u8; C] = b"AEIOUSFTNLW_";
const C: usize = 12;
const SILENT: usize = C - 1;
const WINDOW: usize = 2048;
const BANDS: usize = 32;
/// Every band once for both speakers and once for only what is in the middle.
const HEARD: usize = 2 * BANDS;
const INPUT: usize = HEARD + BANDS;
/// The moments around each one that count, in frames of 10 ms.
const AROUND: [isize; 7] = [-16, -8, -4, 0, 4, 8, 16];
const HIDDEN: usize = 96;
/// How long words are compared to how long they should be, as steps of a logarithm.
const LENGTHS: usize = 28;
const LENGTH_FROM: f32 = -2.875;
const LENGTH_STEP: f32 = 0.25;
static WEIGHTS: &[u8; 4 * (HIDDEN * 2 + HIDDEN * C + 2 * C + 2 * LENGTHS) + INPUT * AROUND.len() * HIDDEN] = include_bytes!("voice.bin");

const FRAME: u64 = 10;
/// Longer than any line people sing in one go.
const LONGEST: u64 = 12_000;
/// Lines are laid out on at most this many steps.
const STEPS: usize = 330;
const NEVER: f32 = -1e9;

/// A line of lyrics as somebody has timed it, in milliseconds.
pub struct Line<'a> {
    pub words: Vec<&'a str>,
    pub from: u64,
    /// When it is over, if that is known.
    pub until: Option<u64>,
    /// When its words begin, if somebody says so. That may be wrong.
    pub times: Option<Vec<u64>>,
}

/// What was heard in a song.
pub struct Voice {
    sounds: Vec<[f32; C]>,
}

/// When the lines begin that were given, and the start and the end of each of their words.
pub struct Followed {
    /// What was added to all times, because the lyrics belong to another recording.
    pub shift: i64,
    pub lines: Vec<Option<Vec<(u64, u64)>>>,
}

struct Weights {
    floats: Vec<f32>,
    input: &'static [u8],
}
impl Weights {
    fn read() -> Self {
        let (floats, input) = WEIGHTS.split_at(WEIGHTS.len() - INPUT * AROUND.len() * HIDDEN);
        Self { floats: floats.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(), input }
    }
    fn part(&self, from: usize, len: usize) -> &[f32] {
        &self.floats[from..from + len]
    }
    fn lengths(&self, last: bool) -> &[f32] {
        self.part(HIDDEN * 2 + HIDDEN * C + 2 * C + if last { LENGTHS } else { 0 }, LENGTHS)
    }
}

impl Voice {
    /// Listens to a whole song. Takes about a second.
    pub fn hear(song: StreamDecoder) -> Option<Self> {
        let heard = bands(song)?;
        Some(Self { sounds: sounds(&heard) })
    }

    /// A song in which nobody sings, for tests.
    pub fn silent(frames: usize) -> Self {
        Self { sounds: vec![[0.; C]; frames] }
    }

    /// When the words of `lines` are sung. The lines have to be in order. `None` for lyrics in letters
    /// whose sound is not known here. With `move_all`, lyrics of another recording are moved first.
    pub fn follow(&self, lines: &[Line], move_all: bool) -> Option<Followed> {
        let text = || lines.iter().flat_map(|l| &l.words).flat_map(|w| w.chars()).filter(|c| c.is_alphabetic());
        let known = text().filter(|c| base(*c).is_some()).count();
        if known == 0 || known * 10 < text().count() * 9 {
            return None;
        }
        let weights = Weights::read();
        let next = |n: usize| lines[n + 1..].iter().map(|l| l.from).find(|f| *f > lines[n].from);
        let mut rates: Vec<f32> = (0..lines.len()).filter_map(|n| Some((next(n)? - lines[n].from) as f32 / total(&lines[n].words))).collect();
        rates.sort_by(f32::total_cmp);
        let rate = rates.get(rates.len() * 3 / 10).copied().unwrap_or(260.).clamp(60., 900.);

        let end = |n: usize| {
            let l = &lines[n];
            let next = next(n).unwrap_or(l.from + LONGEST).min(l.from + LONGEST);
            match (&l.times, l.until) {
                (Some(times), _) => next.max(times.last().copied().unwrap_or(l.from) + 300),
                (_, Some(until)) => until.max(l.from + 100),
                _ => next.min(l.from + (rate * 1.8 * total(&l.words)) as u64 + 600),
            }
        };
        let shift = if move_all { self.shift(lines, end) } else { 0 };
        let moved = |t: u64| t.saturating_add_signed(shift);
        let lines = lines.iter().enumerate().map(|(n, l)| {
            let times: Option<Vec<u64>> = l.times.as_ref().map(|t| t.iter().map(|t| moved(*t)).collect());
            self.place(&weights, &l.words, moved(l.from), moved(end(n)), l.until.is_some() && l.times.is_none(), rate, times.as_deref())
        }).collect();
        Some(Followed { shift, lines })
    }

    /// By how much all of the lyrics are early.
    fn shift(&self, lines: &[Line], end: impl Fn(usize) -> u64) -> i64 {
        const FAR: isize = 600;
        const STEP: usize = 4;
        let mut points: Vec<(isize, usize)> = Vec::new();
        let timed = lines.iter().any(|l| l.times.is_some());
        for (n, l) in lines.iter().enumerate() {
            let until = end(n);
            let starts: Vec<u64> = match &l.times {
                Some(t) => t.clone(),
                None => {
                    let letters: Vec<f32> = l.words.iter().map(|w| w.chars().filter(|c| c.is_alphanumeric()).count().max(1) as f32).collect();
                    let each = (until - l.from) as f32 * 0.9 / letters.iter().sum::<f32>();
                    before(&letters).map(|n| l.from + (each * n) as u64).collect()
                }
            };
            for (i, w) in l.words.iter().enumerate().take(starts.len()) {
                let from = (starts[i] / FRAME) as isize;
                let to = ((starts.get(i + 1).copied().unwrap_or(until) / FRAME) as isize).min(from + 60);
                let kinds = kinds(w);
                if to - from >= kinds.len() as isize {
                    points.extend((from..to).step_by(2).map(|t| (t, kinds[((t - from) as usize * kinds.len()) / (to - from) as usize])))
                }
            }
        }
        if points.len() < 200 || self.sounds.is_empty() {
            return 0;
        }
        let last = self.sounds.len() as isize - 1;
        let fits: Vec<f32> = (-FAR..=FAR).step_by(STEP).map(|by| points.iter().map(|(t, k)| self.sounds[(t + by).clamp(0, last) as usize][*k]).sum::<f32>() / points.len() as f32).collect();
        let best = (0..fits.len()).max_by(|a, b| fits[*a].total_cmp(&fits[*b])).unwrap_or(0);
        // Another verse can fit nearly as well. Then it is not clear enough.
        let other = fits.iter().enumerate().filter(|(n, _)| n.abs_diff(best) > 20).map(|(_, f)| *f).fold(f32::MIN, f32::max);
        let by = (best as i64 * STEP as i64 - FAR as i64) * FRAME as i64;
        // Without the time of each word this is only roughly right.
        let (least, clear) = if timed { (120, 0.15) } else { (700, 0.2) };
        if by.abs() >= least && fits[best] - other >= clear { by } else { 0 }
    }

    #[allow(clippy::too_many_arguments)]
    fn place(&self, weights: &Weights, words: &[&str], from: u64, until: u64, known: bool, rate: f32, times: Option<&[u64]>) -> Option<Vec<(u64, u64)>> {
        if words.is_empty() || until <= from || (from / FRAME) as usize >= self.sounds.len() || times.is_some_and(|t| t.len() != words.len()) {
            return None;
        }
        let (start, length) = (from as f32 / FRAME as f32, (until - from) as f32 / FRAME as f32);
        let steps = ((length / 3.) as usize).max(words.len() * 2 + 1).min(STEPS);
        let step = length / steps as f32;
        let at = |n: usize| (start + n as f32 * step) * FRAME as f32;
        let edge = |n: usize| ((start + n as f32 * step).round() as usize).min(self.sounds.len());
        // What is heard in each step.
        let heard: Vec<[f32; C]> = (0..steps).map(|n| {
            let (a, b) = (edge(n), edge(n + 1));
            let mut sum = [0.; C];
            for s in &self.sounds[a..b] {
                for (x, y) in sum.iter_mut().zip(s) { *x += y }
            }
            sum.map(|x| x / (b - a).max(1) as f32 * 0.4 * step / 3.)
        }).collect();

        let sung: Vec<f32> = words.iter().map(|w| syllables(w)).collect();
        let mut usual = (until - from) as f32 / sung.iter().sum::<f32>() * 0.8;
        if !known {
            usual = usual.min(rate);
        }
        // Where each word is said to begin, or would at an even pace, and how much that counts.
        let even: Vec<f32> = before(&sung).map(|n| from as f32 + rate * n).collect();
        let (expected, trust, near): (Vec<f32>, f32, f32) = match times {
            Some(t) => (t.iter().map(|t| *t as f32).collect(), 8., 250.),
            None if known => (even, 0., 1.),
            None => (even, 2., 900.),
        };

        let mut best = vec![NEVER; steps + 1];
        best[0] = 0.;
        let mut back: Vec<Vec<u16>> = Vec::with_capacity(words.len());
        for (n, w) in words.iter().enumerate() {
            let last = n + 1 == words.len();
            let kinds = kinds(w);
            let table = weights.lengths(last);
            let part = if last && !known { 0.3 } else { 1. };
            let lengths: Vec<f32> = (0..=steps).map(|d| part * at_length(table, ((d as f32 * step * FRAME as f32).max(30.) / (sung[n] * usual)).ln())).collect();
            // A pause belongs behind the line and not into it.
            let pause = if last || known { 0. } else { -0.1 };
            let (mut to, mut came) = (vec![NEVER; steps + 1], vec![0u16; steps + 1]);
            let mut states = vec![NEVER; kinds.len() + 1];
            for a in (0..steps).filter(|a| best[*a] > NEVER / 2.) {
                states.fill(NEVER);
                for t in a..steps {
                    if t == a {
                        states[0] = heard[t][kinds[0]]
                    } else {
                        for k in (0..states.len()).rev() {
                            let (kind, stay) = match kinds.get(k) {
                                Some(k) => (*k, if *k < 5 { 0. } else { -0.25 }),
                                None => (SILENT, pause),
                            };
                            let before = if k > 0 { states[k - 1] } else { NEVER };
                            states[k] = (states[k] + stay).max(before) + heard[t][kind]
                        }
                    }
                    let fit = best[a] + states[kinds.len()].max(states[kinds.len() - 1]) + lengths[t + 1 - a];
                    if fit > to[t + 1] {
                        (to[t + 1], came[t + 1]) = (fit, a as u16)
                    }
                }
            }
            if let Some(next) = expected.get(n + 1).filter(|_| trust > 0.) {
                for (t, x) in to.iter_mut().enumerate() {
                    *x -= trust * ((at(t) - next).abs() / near).min(1.)
                }
            }
            back.push(came);
            best = to
        }
        if best[steps] <= NEVER / 2. {
            return None;
        }
        let mut out = vec![(0, 0); words.len()];
        let mut to = steps;
        for (n, came) in back.iter().enumerate().rev() {
            let a = came[to] as usize;
            let over = a + sung_for(&heard[a..to], &kinds(words[n]));
            // A short gap is only a breath, or a letter that was not heard.
            let over = if n + 1 < words.len() && (to - over) as f32 * step < 25. { to } else { over };
            out[n] = (at(a) as u64, at(over) as u64);
            to = a
        }
        Some(out)
    }
}

/// How many of the steps belong to the word before nobody sings any more.
fn sung_for(heard: &[[f32; C]], kinds: &[usize]) -> usize {
    let mut states = vec![(NEVER, 0usize); kinds.len() + 1];
    for (t, h) in heard.iter().enumerate() {
        if t == 0 {
            states[0].0 = h[kinds[0]];
            continue;
        }
        for k in (0..states.len()).rev() {
            let (kind, stay) = kinds.get(k).map_or((SILENT, 0.), |k| (*k, if *k < 5 { 0. } else { -0.25 }));
            let before = if k > 0 { states[k - 1].0 } else { NEVER };
            if before > states[k].0 + stay {
                states[k] = (before + h[kind], t)
            } else {
                states[k].0 += stay + h[kind]
            }
        }
    }
    let silent = states[kinds.len()];
    if silent.0 > states[kinds.len() - 1].0 { silent.1 } else { heard.len() }
}

/// How much comes before each of `all`.
fn before(all: &[f32]) -> impl Iterator<Item = f32> + '_ {
    all.iter().scan(0., |sum, x| {
        *sum += x;
        Some(*sum - x)
    })
}

fn at_length(table: &[f32], x: f32) -> f32 {
    let x = ((x - LENGTH_FROM) / LENGTH_STEP).clamp(0., (LENGTHS - 1) as f32);
    let n = (x as usize).min(LENGTHS - 2);
    table[n] + (table[n + 1] - table[n]) * (x - n as f32)
}

/// How loud each band is, a hundred times a second. The voice is nearly always in the middle.
fn bands(mut song: StreamDecoder) -> Option<Vec<[u8; HEARD]>> {
    let (rate, channels) = (song.sample_rate() as f32, song.channel_count().max(1));
    let fft = Fft::new(WINDOW);
    let window: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect();
    let edges: Vec<usize> = (0..=BANDS).map(|k| (120. * (8000f32 / 120.).powf(k as f32 / BANDS as f32) / (rate / WINDOW as f32)).round() as usize).collect();
    if *edges.last()? >= WINDOW / 2 {
        return None;
    }
    // The first window is centered on the start of the song.
    let mut samples = vec![(0f32, 0f32); WINDOW / 2];
    let mut bins = vec![Complex::new(0., 0.); WINDOW];
    let (mut out, mut at, mut over) = (Vec::new(), 0usize, false);
    let begins = |frame: usize| (frame as f64 * rate as f64 / 100.) as usize;
    loop {
        while samples.len() < at + WINDOW && !over {
            samples.extend(song.samples().chunks_exact(channels).map(|f| (f[0], f[(channels - 1).min(1)])));
            over = !song.advance().unwrap_or(false)
        }
        if samples.len() < at + WINDOW {
            break;
        }
        for ((bin, (l, r)), w) in bins.iter_mut().zip(&samples[at..]).zip(&window) {
            *bin = Complex::new((l + r) * 0.5, (l - r) * 0.5).scale(*w)
        }
        fft.fft_inplace(&mut bins);
        let mut frame = [0u8; HEARD];
        for b in 0..BANDS {
            let (from, to) = (edges[b], edges[b + 1].max(edges[b] + 1));
            let (mut all, mut middle) = (0., 0.);
            for k in from..to {
                let (p, q) = (bins[k], bins[WINDOW - k]);
                let mid = ((p.re + q.re).powi(2) + (p.im - q.im).powi(2)) * 0.25;
                let side = ((p.im + q.im).powi(2) + (p.re - q.re).powi(2)) * 0.25;
                all += mid;
                middle += (mid - 2. * side).max(0.)
            }
            let level = |power: f32| ((10. * (power / (to - from) as f32).max(1e-9).log10() + 60.) * 2.5).clamp(0., 255.) as u8;
            (frame[b], frame[BANDS + b]) = (level(all), level(middle))
        }
        out.push(frame);
        // An hour is no song.
        if out.len() > 100 * 60 * 20 {
            return None;
        }
        at += begins(out.len()) - begins(out.len() - 1);
        if at > 1 << 18 {
            samples.drain(..at);
            at = 0
        }
    }
    (out.len() > 200).then_some(out)
}

/// Compares every band with what is usual around that moment, and with the loud parts of the song.
fn inputs(heard: &[[u8; HEARD]]) -> Vec<[f32; INPUT]> {
    let len = heard.len();
    let mut out = vec![[0f32; INPUT]; len];
    for b in 0..HEARD {
        let mut counts = [0usize; 256];
        for h in heard { counts[h[b] as usize] += 1 }
        let mut left = (len - 1) * 85 / 100;
        let loud = counts.iter().position(|n| if left < *n { true } else { left -= n; false }).unwrap_or(255) as f32 / 25.;
        let mut sum = 0u32;
        let (mut from, mut to) = (0, 0);
        for t in 0..len {
            while to < (t + 151).min(len) { sum += heard[to][b] as u32; to += 1 }
            while from + 150 < t { sum -= heard[from][b] as u32; from += 1 }
            let x = heard[t][b] as f32 / 25.;
            out[t][b] = (x - sum as f32 / (to - from) as f32 / 25.) / 1.2;
            if b >= BANDS { out[t][HEARD + b - BANDS] = (x - loud) / 1.5 }
        }
    }
    out
}

fn sounds(heard: &[[u8; HEARD]]) -> Vec<[f32; C]> {
    let weights = Weights::read();
    let scale = weights.part(0, HIDDEN);
    let base = weights.part(HIDDEN, HIDDEN);
    let to_kinds = weights.part(HIDDEN * 2, HIDDEN * C);
    let (first, usual) = (weights.part(HIDDEN * 2 + HIDDEN * C, C), weights.part(HIDDEN * 2 + HIDDEN * C + C, C));
    // By moment, band and then hidden unit, so that the inner loop runs over neighbors.
    let across = INPUT * AROUND.len();
    let mut table = vec![0f32; across * HIDDEN];
    for h in 0..HIDDEN {
        for i in 0..across {
            table[i * HIDDEN + h] = weights.input[h * across + i] as i8 as f32 * scale[h]
        }
    }
    let input = inputs(heard);
    let last = input.len() as isize - 1;
    (0..input.len()).map(|t| {
        let mut hidden = [0f32; HIDDEN];
        hidden.copy_from_slice(base);
        for (n, by) in AROUND.iter().enumerate() {
            let x = &input[(t as isize + by).clamp(0, last) as usize];
            for (x, row) in x.iter().zip(table[n * INPUT * HIDDEN..].chunks_exact(HIDDEN)) {
                for (h, w) in hidden.iter_mut().zip(row) { *h += x * w }
            }
        }
        let mut out = [0f32; C];
        out.copy_from_slice(first);
        for (h, row) in hidden.iter().zip(to_kinds.chunks_exact(C)).filter(|(h, _)| **h > 0.) {
            for (o, w) in out.iter_mut().zip(row) { *o += h * w }
        }
        let most = out.iter().copied().fold(f32::MIN, f32::max);
        let all = out.iter().map(|x| (x - most).exp()).sum::<f32>().ln() + most;
        for (o, u) in out.iter_mut().zip(usual) { *o -= all + u }
        out
    }).collect()
}

/// The plain letter under an accent, for the letters whose sound is roughly known.
fn base(c: char) -> Option<char> {
    Some(match c.to_lowercase().next()? {
        c @ 'a'..='z' => c,
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 's',
        'ñ' => 'n',
        _ => return None,
    })
}

fn plain(word: &str) -> String {
    word.chars().filter_map(base).collect()
}

fn vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

fn syllables(word: &str) -> f32 {
    let w: Vec<char> = plain(word).chars().collect();
    let heard = |c: char| vowel(c) || c == 'y';
    let mut n = (0..w.len()).filter(|i| heard(w[*i]) && (*i == 0 || !heard(w[*i - 1]))).count();
    if n > 1 && w.ends_with(&['e']) && w.len() > 1 && !heard(w[w.len() - 2]) && w[w.len() - 2] != 'l' {
        n -= 1
    }
    n.max(1) as f32
}

fn total(words: &[&str]) -> f32 {
    words.iter().map(|w| syllables(w)).sum::<f32>().max(1.)
}

/// Roughly how a word sounds, as places in [`KINDS`]. The letters are read as in English, which is
/// close enough for other languages. This has to stay as the network learned it.
fn kinds(word: &str) -> Vec<usize> {
    const KNOWN: [(&str, &str); 30] = [
        ("i", "AI"), ("my", "NAI"), ("why", "WAI"), ("by", "TAI"), ("you", "IU"), ("the", "FA"), ("a", "A"), ("of", "AF"), ("to", "TU"), ("do", "TU"),
        ("im", "AIN"), ("ill", "AIL"), ("id", "AIT"), ("one", "WAN"), ("are", "AL"), ("me", "NI"), ("be", "TI"), ("he", "FI"), ("she", "SI"), ("we", "WI"),
        ("your", "IOL"), ("go", "TO"), ("love", "LAF"), ("was", "WAS"), ("two", "TU"), ("who", "FU"), ("", "A"), ("oh", "O"), ("ooh", "U"), ("ah", "A"),
    ];
    const TOGETHER: [(&str, &str); 31] = [
        ("tion", "SAN"), ("igh", "AI"), ("ough", "O"), ("augh", "AF"), ("eigh", "EI"), ("ee", "I"), ("ea", "I"), ("oo", "U"), ("ou", "AU"), ("ow", "O"),
        ("ay", "EI"), ("ai", "EI"), ("ey", "I"), ("au", "O"), ("aw", "O"), ("oa", "O"), ("oy", "OI"), ("oi", "OI"), ("ew", "U"), ("sh", "S"),
        ("ch", "S"), ("th", "F"), ("ph", "F"), ("wh", "W"), ("ck", "T"), ("kn", "N"), ("wr", "L"), ("ng", "N"), ("qu", "TW"), ("ce", "S"), ("ge", "S"),
    ];
    let mut w = plain(word);
    let mut out = String::new();
    if let Some((_, known)) = KNOWN.iter().find(|(k, _)| *k == w) {
        out.push_str(known)
    } else {
        // A silent e changes the vowel before it.
        let body = w.strip_suffix('s').filter(|b| b.ends_with('e')).unwrap_or(&w);
        let c: Vec<char> = body.chars().collect();
        if let [head @ .., v, k, 'e'] = &c[..] {
            if vowel(*v) && !vowel(*k) && !matches!(k, 'w' | 'y') {
                let long = match v { 'a' => "ei", 'i' => "ai", 'u' => "oo", 'e' => "ee", _ => "o" };
                let end = if body.len() < w.len() { "s" } else { "" };
                w = head.iter().collect::<String>() + long + &k.to_string() + end
            }
        }
        let mut rest = w.as_str();
        if let Some(r) = rest.strip_prefix('y') {
            out.push('W');
            rest = r
        }
        while let Some(c) = rest.chars().next() {
            if let Some((from, to)) = TOGETHER.iter().find(|(k, _)| rest.starts_with(k)) {
                out.push_str(to);
                rest = &rest[from.len()..];
                continue;
            }
            out.push_str(match c {
                'c' if rest[1..].starts_with('i') => "S",
                'a' | 'u' => "A",
                'e' => "E",
                'i' | 'y' => "I",
                'o' => "O",
                's' | 'z' | 'j' => "S",
                'x' => "TS",
                'f' | 'v' | 'h' => "F",
                'm' | 'n' => "N",
                'l' | 'r' => "L",
                'w' => "W",
                _ => "T",
            });
            rest = &rest[1..]
        }
    }
    let mut out: Vec<usize> = out.bytes().filter_map(|k| KINDS.iter().position(|x| *x == k)).collect();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sings `words` as told, with nobody singing in between.
    fn sung(length: usize, words: &[(&str, u64, u64)]) -> Voice {
        let mut sounds = vec![[-3.; C]; length];
        for s in &mut sounds { s[SILENT] = 2. }
        for (w, from, until) in words {
            let (kinds, a, b) = (kinds(w), (from / FRAME) as usize, (until / FRAME) as usize);
            for (t, s) in sounds[a..b].iter_mut().enumerate() {
                *s = [-3.; C];
                s[kinds[t * kinds.len() / (b - a)]] = 2.
            }
        }
        Voice { sounds }
    }
    fn near(found: &[(u64, u64)], words: &[(&str, u64, u64)]) {
        assert_eq!(found.len(), words.len());
        for (f, w) in found.iter().zip(words) {
            assert!(f.0.abs_diff(w.1) <= 60 && f.1.abs_diff(w.2) <= 120, "{} is {f:?}, not {:?}", w.0, (w.1, w.2))
        }
    }
    const HELD: [(&str, u64, u64); 6] = [("God,", 1000, 1300), ("why", 1300, 3000), ("did", 3000, 3250), ("she", 3250, 3500), ("let", 3500, 3800), ("oh?", 3800, 5400)];

    #[test]
    fn words_sound_like_their_letters() {
        let read = |w: &str| kinds(w).iter().map(|k| KINDS[*k] as char).collect::<String>();
        assert_eq!(["Why", "through", "crazy", "coração", "night,"].map(read), ["WAI", "FLO", "TLASI", "TOLASAO", "NAIT"]);
        assert_eq!(["love", "never", "I'm", "coração", "through"].map(syllables), [1., 2., 1., 3., 1.]);
        assert!(!kinds("...").is_empty() && !kinds("ß7").is_empty());
    }
    #[test]
    fn a_held_word_is_found() {
        let voice = sung(700, &HELD);
        let words: Vec<&str> = HELD.iter().map(|w| w.0).collect();
        // By line only, with its end and without.
        for until in [Some(5400), None] {
            let lines = [Line { words: words.clone(), from: 1000, until, times: None }, Line { words: vec!["yes"], from: 6500, until: None, times: None }];
            near(voice.follow(&lines, true).unwrap().lines[0].as_ref().unwrap(), &HELD)
        }
        // Somebody guessed that every word takes as long as the others.
        let times = Some((0..6).map(|n| 1000 + n * 300).collect());
        let found = voice.follow(&[Line { words, from: 1000, until: Some(2800), times }], false).unwrap();
        near(found.lines[0].as_ref().unwrap(), &HELD)
    }
    #[test]
    fn lyrics_of_another_recording_are_moved() {
        let text = "never knew that somebody could make feelings this strong again tonight".split(' ');
        let song: Vec<(&str, u64, u64)> = text.cycle().take(60).enumerate().map(|(n, w)| (w, 3000 + 400 * n as u64 + 170 * (n as u64 % 3), 3400 + 400 * n as u64)).filter(|w| w.2 > w.1 + 50).collect();
        let voice = sung(3500, &song);
        let line = |by: u64| -> Vec<Line> {
            song.chunks(6).map(|l| Line { words: l.iter().map(|w| w.0).collect(), from: l[0].1 - by, until: None, times: Some(l.iter().map(|w| w.1 - by).collect()) }).collect()
        };
        assert_eq!(voice.follow(&line(0), true).unwrap().shift, 0);
        let found = voice.follow(&line(1000), true).unwrap();
        assert!((found.shift - 1000).abs() <= 80, "{}", found.shift);
        assert!(found.lines[2].as_ref().unwrap()[0].0.abs_diff(song[12].1) <= 80);
        assert_eq!(voice.follow(&line(1000), false).unwrap().shift, 0)
    }
    #[test]
    fn only_letters_with_a_known_sound() {
        let voice = sung(700, &HELD);
        let one = |w| voice.follow(&[Line { words: vec![w], from: 1000, until: None, times: None }], true);
        assert!(one("愛してる").is_none() && one("Привет").is_none() && one("♪").is_none() && one("why").is_some());
        // Past the end of the song, and more words than fit.
        let late = [Line { words: vec!["why"], from: 90_000, until: None, times: None }, Line { words: vec!["strong"; 900], from: 95_000, until: Some(95_100), times: None }];
        assert!(voice.follow(&late, true).unwrap().lines.iter().all(Option::is_none));
        let full = [Line { words: vec!["strong"; 400], from: 1000, until: Some(1100), times: None }];
        assert!(voice.follow(&full, true).unwrap().lines[0].is_none())
    }
}
