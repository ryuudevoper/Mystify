//! The mixes of the For you tab, made from what the listener played and skipped.
use super::stats::Stat;
use super::*;
use std::collections::HashMap;

/// A mix longer than this is cut.
const MAX_SONGS: usize = 50;
/// A mix shorter than this is not worth showing.
const MIN_SONGS: usize = 3;

pub(super) struct Mix {
    pub name: String,
    /// The artists on it.
    pub line: String,
    /// Indices into the list of local songs.
    pub songs: Vec<usize>,
    pub color: u32,
}

/// A number from 0 to 1 that stays the same for a song on one day, and changes from day to day.
fn jitter(uri: &str, day: u64, variant: u64) -> f32 {
    (uri.bytes().fold(day ^ variant, |h, b| h.wrapping_mul(1_099_511_628_211).wrapping_add(b as u64)) % 997) as f32 / 997.
}

fn artists_of(ts: &[Track], songs: &[usize]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for &i in songs {
        let name = ts[i].artist_names.as_str();
        if !names.contains(&name) {
            names.push(name);
            if names.len() == 3 {
                break;
            }
        }
    }
    let more = songs.iter().any(|&i| !names.contains(&ts[i].artist_names.as_str()));
    format!("{}{}", names.join(", "), if more { " and more" } else { "" })
}

/// Every mix there is material for. `day` is the number of the day, so the shuffled ones change daily.
pub(super) fn build(ts: &[Track], stats: &HashMap<String, Stat>, day: u64) -> Vec<Mix> {
    let stat = |i: usize| stats.get(&ts[i].uri).copied().unwrap_or_default();
    let shuffled = |variant: u64| move |a: &usize, b: &usize| jitter(&ts[*b].uri, day, variant).total_cmp(&jitter(&ts[*a].uri, day, variant));
    let mut mixes = Vec::new();
    let mut add = |name: String, mut songs: Vec<usize>, color: u32| {
        if songs.len() >= MIN_SONGS {
            songs.truncate(MAX_SONGS);
            mixes.push(Mix { line: artists_of(ts, &songs), name, songs, color });
        }
    };

    let mut repeat: Vec<usize> = (0..ts.len()).filter(|&i| stat(i).plays > 0).collect();
    repeat.sort_by(|&a, &b| stat(b).plays.cmp(&stat(a).plays));
    add("On Repeat".into(), repeat, 0xcdf564);

    if let Some(top) = (0..ts.len()).filter(|&i| stat(i).plays >= 2).max_by_key(|&i| stat(i).plays) {
        let mut same: Vec<usize> = (0..ts.len()).filter(|&i| i != top && ts[i].artist_names == ts[top].artist_names).collect();
        same.sort_by(shuffled(6));
        same.insert(0, top);
        add(format!("Because you played {} so much", ts[top].title), same, 0xff9f8a);
    }

    let newest = (0..ts.len()).map(|i| stat(i).last).max().unwrap_or(0);
    if newest > 0 {
        let mut session: Vec<usize> = (0..ts.len()).filter(|&i| stat(i).last > 0 && newest - stat(i).last <= 8 * 3600).collect();
        session.sort_by(|&a, &b| stat(b).last.cmp(&stat(a).last));
        add("Last Session Mix".into(), session, 0x5aa9ff);
    }

    let mut heard: HashMap<&str, u32> = HashMap::new();
    for i in 0..ts.len() {
        *heard.entry(ts[i].artist_names.as_str()).or_default() += stat(i).plays;
    }
    let mut top_artists: Vec<(&str, u32)> = heard.into_iter().filter(|(a, n)| *n > 0 && *a != "Unknown artist").collect();
    top_artists.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (k, (artist, _)) in top_artists.into_iter().take(3).enumerate() {
        let mut songs: Vec<usize> = (0..ts.len()).filter(|&i| ts[i].artist_names == artist).collect();
        songs.sort_by(|&a, &b| stat(b).plays.cmp(&stat(a).plays).then_with(|| shuffled(4)(&a, &b)));
        let name = if k == 0 { format!("Heard a lot: {artist}") } else { format!("{artist} Mix") };
        add(name, songs, [0xd8d0ff, 0xffb4c8, 0xa8e6a1][k]);
    }

    let mut fresh: Vec<usize> = (0..ts.len()).filter(|&i| stat(i).plays == 0 && stat(i).skips == 0).collect();
    fresh.sort_by(shuffled(2));
    add("Fresh Picks".into(), fresh, 0xb79bff);

    let mut short: Vec<usize> = (0..ts.len()).filter(|&i| ts[i].duration_ms > 0 && ts[i].duration_ms < 180_000).collect();
    short.sort_by(shuffled(7));
    add("Short & Sweet".into(), short, 0x7fe0d0);

    let mut long: Vec<usize> = (0..ts.len()).filter(|&i| ts[i].duration_ms > 300_000).collect();
    long.sort_by(shuffled(8));
    add("Long Listens".into(), long, 0xf4a6d7);

    let mut any: Vec<usize> = (0..ts.len()).filter(|&i| !stat(i).unwanted()).collect();
    any.sort_by(shuffled(5));
    add("Shuffle Mix".into(), any, 0xffd166);
    mixes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_song_gets_the_same_number_on_one_day_and_another_the_next() {
        assert_eq!(jitter("a", 1, 2), jitter("a", 1, 2));
        assert_ne!(jitter("a", 1, 2), jitter("a", 2, 2));
        assert!((0. ..1.).contains(&jitter("a", 1, 2)));
    }
}
