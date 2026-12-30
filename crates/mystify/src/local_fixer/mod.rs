//! The fixer of local songs. It asks iTunes (and Deezer when iTunes has no sure match) what a song
//! is, looks up its lyrics, and writes it all into a copy of the file. The copy is read back and
//! checked, and only then does it replace the original, so a failed fix never harms a song.
mod lookup;
mod popup;
mod tags;

use super::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// What the sources know about a song.
#[derive(Clone, Default)]
struct Meta {
    title: String,
    artist: String,
    album: String,
    year: Option<u32>,
    genre: String,
    track: Option<u32>,
    track_count: Option<u32>,
    disc: Option<u32>,
    cover_url: Option<String>,
    lyrics: String,
}

#[derive(Clone)]
enum SongState {
    Loading,
    Ready(Meta),
    NotFound,
    Working,
    Done,
    #[allow(dead_code)] Failed(String),
}

/// One song on its way through the fixer window.
#[derive(Clone)]
struct SongFix {
    path: PathBuf,
    title: String,
    artist: String,
    album: String,
    state: SongState,
    log: Vec<String>,
}

#[derive(Clone, PartialEq)]
enum ArtistState {
    Loading,
    Ready,
    NotFound,
    Working,
    Done,
}

#[derive(Clone)]
struct ArtistFix {
    name: String,
    spelling: String,
    genre: String,
    photo: Option<String>,
    paths: Vec<PathBuf>,
    state: ArtistState,
    log: Vec<String>,
}

/// Fixing every song that lacks an artist or an album.
#[derive(Clone, Default)]
struct Batch {
    open: bool,
    /// Songs done, songs in all, and the one being fixed.
    progress: Option<(usize, usize, String)>,
    finished: bool,
}

#[derive(Default)]
struct State {
    song: Option<SongFix>,
    artist: Option<ArtistFix>,
    batch: Batch,
    /// A file changed on disk, so the list of local songs must be read again.
    rescan: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> MutexGuard<'static, State> {
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn song_log(line: &str) {
    if let Some(fix) = state().song.as_mut() {
        fix.log.push(line.to_owned());
    }
}

fn artist_log(line: &str) {
    if let Some(fix) = state().artist.as_mut() {
        fix.log.push(line.to_owned());
    }
}

/// Starts looking for the song in the background.
fn preview_song(t: &Track) {
    let Some(path) = local_files::path_for_uri(&t.uri) else { return };
    let artist = if t.artist_names == "Unknown artist" { String::new() } else { t.artist_names.clone() };
    let album = t.album.as_ref().map(|a| a.name.clone()).unwrap_or_default();
    state().song = Some(SongFix {
        path: path.clone(),
        title: t.title.clone(),
        artist: artist.clone(),
        album,
        state: SongState::Loading,
        log: vec!["Looking for this song".to_owned()],
    });
    let title = t.title.clone();
    std::thread::spawn(move || {
        let found = lookup::song(&title, &artist);
        let mut s = state();
        let Some(fix) = s.song.as_mut().filter(|f| f.path == path) else { return };
        fix.log.push(
            match &found {
                Ok(Some(_)) => "Found a match",
                Ok(None) => "No sure match for this song",
                Err(_) => "Could not reach the music database",
            }
            .to_owned(),
        );
        fix.state = match found {
            Ok(Some(meta)) => SongState::Ready(meta),
            Ok(None) => SongState::NotFound,
            Err(e) => SongState::Failed(e),
        };
    });
}

/// Writes what was found into the song: cover and lyrics are fetched, then the file is replaced
/// by a checked copy.
fn apply_song(mut meta: Meta) {
    let Some(path) = state().song.as_mut().map(|f| {
        f.state = SongState::Working;
        f.path.clone()
    }) else {
        return;
    };
    std::thread::spawn(move || {
        song_log("Getting the cover");
        let cover = meta.cover_url.as_deref().and_then(lookup::cover);
        song_log("Looking for the lyrics");
        tags::attach_lyrics(&path, &mut meta);
        let result = tags::write_safely(&path, &meta, cover.as_deref(), &song_log);
        let mut s = state();
        s.rescan |= result.is_ok();
        if let Some(fix) = s.song.as_mut() {
            fix.log.push(if result.is_ok() { "All done" } else { "Could not finish, your song was left as it was" }.to_owned());
            fix.state = match result {
                Ok(()) => SongState::Done,
                Err(e) => SongState::Failed(e),
            };
        }
    });
}

fn preview_artist(name: &str, paths: Vec<PathBuf>) {
    state().artist = Some(ArtistFix {
        name: name.to_owned(),
        spelling: String::new(),
        genre: String::new(),
        photo: None,
        paths,
        state: ArtistState::Loading,
        log: vec!["Looking for this artist".to_owned()],
    });
    let name = name.to_owned();
    std::thread::spawn(move || {
        let found = lookup::artist(&name);
        let photo = lookup::artist_photo(&name);
        let mut s = state();
        let Some(fix) = s.artist.as_mut().filter(|f| f.name == name) else { return };
        fix.photo = photo;
        match found {
            Some((spelling, genre)) => {
                fix.spelling = spelling;
                fix.genre = genre;
                fix.state = ArtistState::Ready;
                fix.log.push("Found the artist".to_owned());
            }
            None => {
                fix.state = ArtistState::NotFound;
                fix.log.push("No sure match for this artist".to_owned());
            }
        }
    });
}

/// Gives every song of the artist the right spelling of the name and the genre.
fn apply_artist() {
    let Some(fix) = state().artist.as_mut().map(|f| {
        f.state = ArtistState::Working;
        f.clone()
    }) else {
        return;
    };
    std::thread::spawn(move || {
        let meta = Meta { artist: fix.spelling.clone(), genre: fix.genre.clone(), ..Meta::default() };
        let total = fix.paths.len();
        let mut failed = 0;
        for (n, path) in fix.paths.iter().enumerate() {
            artist_log(&format!("Updating {} of {}", n + 1, total));
            if tags::write_safely(path, &meta, None, &|_| ()).is_err() {
                failed += 1;
            }
        }
        let mut s = state();
        s.rescan = true;
        if let Some(fix) = s.artist.as_mut() {
            fix.log.push(if failed == 0 { "All done".to_owned() } else { format!("{failed} songs could not be changed and were left as they were") });
            fix.state = ArtistState::Done;
        }
    });
}

/// A song that lacks what the fixer can give: an artist or an album.
fn needs_info(t: &Track) -> bool {
    t.album.as_ref().map_or(true, |a| a.name.trim().is_empty()) || t.artist_names.trim().is_empty() || t.artist_names == "Unknown artist"
}

fn fix_missing(items: Vec<(PathBuf, String, String)>) {
    state().batch.progress = Some((0, items.len(), String::new()));
    state().batch.finished = false;
    std::thread::spawn(move || {
        let total = items.len();
        for (n, (path, title, artist)) in items.into_iter().enumerate() {
            state().batch.progress = Some((n, total, title.clone()));
            if let Ok(Some(mut meta)) = lookup::song(&title, &artist) {
                let cover = meta.cover_url.as_deref().and_then(lookup::cover);
                tags::attach_lyrics(&path, &mut meta);
                let _ = tags::write_safely(&path, &meta, cover.as_deref(), &|_| ());
            }
        }
        let mut s = state();
        s.batch.progress = None;
        s.batch.finished = true;
        s.rescan = true;
    });
}
