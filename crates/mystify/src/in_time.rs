//! Lyrics whose words follow the voice in the song, where nobody has timed them well.
use mystify_core::lyrics::{Lyrics, Syllable};
use mystify_player::voice::{Line, Voice};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Only the lyrics asked for last are worked on.
static TURN: AtomicU64 = AtomicU64::new(0);

/// Waits until the whole song is there, for as long as no other one is asked for.
pub fn wait_for<T>(mut open: impl FnMut() -> Option<T>) -> Option<T> {
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    for _ in 0..240 {
        if let Some(found) = open() {
            return Some(found);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        if TURN.load(Relaxed) != turn {
            return None;
        }
    }
    None
}

fn words(text: &str) -> Vec<(usize, &str)> {
    text.split_whitespace().map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w)).collect()
}

/// Whether listening can make them better. Word times that others wrote by hand stay as they are, but
/// those of Musixmatch are often guessed or belong to another recording.
pub fn wanted(l: &Lyrics) -> bool {
    let timed = l.lines.iter().any(|l| !l.syllables.is_empty());
    l.sync_type != "UNSYNCED" && l.lines.windows(2).any(|w| w[0].start_ms != w[1].start_ms) && (!timed || l.provider.as_deref() == Some("musixmatch"))
}

/// `move_all` for lyrics that the listener has not moved themselves.
pub fn follow(l: &Lyrics, voice: &Voice, move_all: bool) -> Option<Lyrics> {
    let leads: Vec<usize> = (0..l.lines.len()).filter(|n| !l.lines[*n].is_background).collect();
    if !leads.windows(2).all(|w| l.lines[w[0]].start_ms <= l.lines[w[1]].start_ms) {
        return None;
    }
    // Many only say that a line is over when the next one begins.
    let pauses = leads.windows(2).filter(|w| l.lines[w[0]].end_ms.is_some_and(|e| e > l.lines[w[0]].start_ms && e + 150 < l.lines[w[1]].start_ms)).count();
    let ends = pauses * 4 >= leads.len();
    let lines: Vec<Line> = leads.iter().map(|n| {
        let line = &l.lines[*n];
        let mut found = words(&line.words);
        let times: Option<Vec<u64>> = found.iter().map(|(at, w)| line.syllables.iter().find(|s| (*at..at + w.len()).contains(&s.start)).map(|s| s.start_ms)).collect();
        if !line.syllables.is_empty() && times.is_none() {
            found.clear()
        }
        Line {
            words: found.iter().map(|w| w.1).collect(),
            from: line.start_ms,
            until: line.end_ms.filter(|e| ends && *e > line.start_ms),
            times: times.filter(|t| !t.is_empty()),
        }
    }).collect();
    let found = voice.follow(&lines, move_all)?;
    let mut out = l.clone();
    let moved = |t: &mut u64| *t = t.saturating_add_signed(found.shift);
    for line in &mut out.lines {
        moved(&mut line.start_ms);
        line.end_ms.iter_mut().for_each(moved);
        for s in line.syllables.iter_mut().chain(&mut line.background_syllables) {
            moved(&mut s.start_ms);
            s.end_ms.iter_mut().for_each(moved)
        }
    }
    let mut some = found.shift != 0;
    for (n, times) in leads.iter().zip(&found.lines) {
        let (line, Some(times)) = (&mut out.lines[*n], times) else { continue };
        line.syllables = words(&line.words).iter().zip(times).map(|((at, _), (from, until))| Syllable { start: *at, start_ms: *from, end_ms: Some(*until) }).collect();
        // The end of a line that was only guessed must not cut its last word.
        if let (Some(end), Some(last)) = (&mut line.end_ms, times.last()) {
            if *end > line.start_ms {
                *end = last.1.max(*end)
            }
        }
        some = true
    }
    if out.lines.iter().any(|l| !l.syllables.is_empty()) {
        out.sync_type = "SYLLABLE_SYNCED".into()
    }
    some.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mystify_core::lyrics::LyricLine;

    fn line(words: &str, start_ms: u64, end_ms: Option<u64>) -> LyricLine {
        LyricLine { words: words.into(), start_ms, end_ms, ..Default::default() }
    }
    #[test]
    fn only_where_listening_helps() {
        let mut l = Lyrics { sync_type: "LINE_SYNCED".into(), lines: vec![line("one two", 1000, None), line("three", 3000, None)], ..Default::default() };
        assert!(wanted(&l));
        l.lines[0].syllables = vec![Syllable { start: 0, start_ms: 1000, end_ms: None }];
        assert!(!wanted(&l));
        l.provider = Some("musixmatch".into());
        assert!(wanted(&l));
        l.sync_type = "UNSYNCED".into();
        assert!(!wanted(&l))
    }
    #[test]
    fn lyrics_keep_their_lines_and_get_words() {
        let voice = Voice::silent(1000);
        let mut l = Lyrics { sync_type: "LINE_SYNCED".into(), lines: vec![line("  só  você", 1000, Some(3000)), line("", 3000, Some(3500)), line("oh", 3600, Some(5000))], ..Default::default() };
        l.lines[1].is_background = true;
        let found = follow(&l, &voice, true).unwrap();
        let starts = |n: usize| found.lines[n].syllables.iter().map(|s| s.start).collect::<Vec<_>>();
        assert_eq!((starts(0), starts(1), starts(2)), (vec![2, 7], vec![], vec![0]));
        assert!(found.lines[0].syllables.iter().all(|s| (1000..=3000).contains(&s.start_ms) && s.end_ms >= Some(s.start_ms)));
        assert_eq!((found.lines[0].start_ms, found.lines[0].end_ms), (1000, Some(3000)));
        l.lines.iter_mut().for_each(|l| l.words = "愛してる".into());
        assert!(follow(&l, &voice, true).is_none())
    }
    #[test]
    fn a_newer_song_ends_the_waiting() {
        let first = std::thread::spawn(|| wait_for(|| None::<u8>));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(wait_for(|| Some(1)), Some(1));
        assert_eq!(first.join().unwrap(), None)
    }
}
