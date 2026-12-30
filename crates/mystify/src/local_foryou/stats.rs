//! What the listener does with local songs: which ones they hear to the end, and which ones they
//! leave in the first seconds. The counts live in a small file in the app data folder.
use super::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// A song left before this was skipped.
const SKIPPED_BEFORE_MS: u64 = 30_000;
/// A song heard up to this share of its length, or to within four seconds of its end, was played.
const PLAYED_SHARE: u64 = 85;

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Stat {
    pub plays: u32,
    pub skips: u32,
    pub listened_ms: u64,
    /// When it last ended, in seconds since 1970.
    #[serde(default)]
    pub last: u64,
}

impl Stat {
    /// How much the listener seems to like a song. A skip weighs more than a play.
    #[allow(dead_code)] pub fn score(&self) -> f32 {
        self.plays as f32 * 2. - self.skips as f32 * 3. + (self.listened_ms as f32 / 600_000.).min(3.)
    }

    /// A song the listener keeps leaving.
    pub fn unwanted(&self) -> bool {
        self.skips >= 2 && self.skips > self.plays
    }
}

#[derive(Default)]
struct Taste {
    stats: Option<HashMap<String, Stat>>,
    /// The song that plays, how far it came and how long it is.
    current: Option<(String, u64, u64)>,
}

static TASTE: OnceLock<Mutex<Taste>> = OnceLock::new();

fn taste() -> MutexGuard<'static, Taste> {
    TASTE.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn file() -> PathBuf {
    user_data::data_dir().join("local_stats.json")
}

fn load() -> HashMap<String, Stat> {
    std::fs::read(file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn save(stats: &HashMap<String, Stat>) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(bytes) = serde_json::to_vec(stats) else { return };
    let temp = path.with_extension("json.tmp");
    if std::fs::write(&temp, bytes).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Everything known so far.
pub(super) fn snapshot() -> HashMap<String, Stat> {
    taste().stats.get_or_insert_with(load).clone()
}

/// Called every frame with what plays. When the song changes, the one that ended counts as played
/// when it was heard nearly to its end, and as skipped when it was left early.
pub(crate) fn observe(uri: Option<&str>, position_ms: u64, duration_ms: u64) {
    let mut t = taste();
    let same = match (&t.current, uri) {
        (Some((now, _, _)), Some(next)) => now == next,
        (None, None) => true,
        _ => false,
    };
    if same {
        if let Some(current) = t.current.as_mut() {
            current.1 = position_ms;
            current.2 = duration_ms.max(current.2);
        }
        return;
    }
    let ended = t.current.take();
    t.current = uri.map(|u| (u.to_owned(), position_ms, duration_ms));
    let Some((old, position, length)) = ended else { return };
    if !local_files::is_local_uri(&old) || length == 0 {
        return;
    }
    let heard_all = position * 100 >= length * PLAYED_SHARE || length.saturating_sub(position) <= 4_000;
    let skipped = !heard_all && position < SKIPPED_BEFORE_MS;
    let mut stats = t.stats.take().unwrap_or_else(load);
    let stat = stats.entry(old).or_default();
    stat.listened_ms += position;
    stat.last = now();
    if heard_all {
        stat.plays += 1;
    } else if skipped {
        stat.skips += 1;
    }
    save(&stats);
    t.stats = Some(stats);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skip_weighs_more_than_a_play() {
        let liked = Stat { plays: 2, ..Stat::default() };
        let left = Stat { plays: 2, skips: 2, ..Stat::default() };
        assert!(liked.score() > left.score());
    }

    #[test]
    fn songs_that_are_left_again_and_again_are_unwanted() {
        assert!(Stat { plays: 1, skips: 2, ..Stat::default() }.unwanted());
        assert!(!Stat { plays: 3, skips: 2, ..Stat::default() }.unwanted());
        assert!(!Stat { skips: 1, ..Stat::default() }.unwanted());
    }
}
