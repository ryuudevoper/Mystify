//! Reading and writing the tags of a song, and keeping lyrics next to it.
use super::*;
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag};

pub(super) fn duration_of(path: &Path) -> Option<f64> {
    lofty::read_from_path(path).ok().map(|f| f.properties().duration().as_secs_f64())
}

/// The words of an .lrc file without the time marks.
pub(super) fn strip_lrc(s: &str) -> String {
    s.lines()
        .map(|line| {
            let mut line = line.trim();
            while line.starts_with('[') {
                match line.find(']') {
                    Some(end) => line = line[end + 1..].trim_start(),
                    None => break,
                }
            }
            line.to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Finds the lyrics of a song and keeps them: synced ones in an .lrc file next to the song, plain
/// ones in a .txt file, and the plain text in the tags too. Lyrics that are already there are read
/// and not asked for again.
pub(super) fn attach_lyrics(path: &Path, meta: &mut Meta) -> bool {
    let (lrc, txt) = (path.with_extension("lrc"), path.with_extension("txt"));
    if let Ok(old) = std::fs::read_to_string(if lrc.is_file() { &lrc } else { &txt }) {
        meta.lyrics = strip_lrc(&old);
        return true;
    }
    let Some((synced, plain)) = lookup::lyrics(&meta.title, &meta.artist, &meta.album, duration_of(path)) else { return false };
    let _ = if synced.is_empty() { std::fs::write(&txt, &plain) } else { std::fs::write(&lrc, &synced) };
    meta.lyrics = plain;
    true
}

/// Writes `meta` and the cover into a copy of the song, reads the copy back to prove it is sound,
/// and only then replaces the original. Until the copy has passed, the song is never touched.
/// Whatever the tag library reads can be written: mp3, m4a, mp4, flac, ogg, opus, wav, aiff and more.
/// `log` hears about each step.
pub(super) fn write_safely(path: &Path, meta: &Meta, cover: Option<&[u8]>, log: &dyn Fn(&str)) -> Result<(), String> {
    let length = duration_of(path).ok_or("This kind of file cannot be tagged")?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("tmp");
    let copy = path.with_extension(format!("fix-tmp.{ext}"));
    let spare = path.with_extension(format!("{ext}.fix-bak"));

    log("Making a safe copy");
    std::fs::copy(path, &copy).map_err(|e| e.to_string())?;
    let written = write_tags(&copy, meta, cover, length, log);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&copy);
        return Err(format!("{e}. Your song was not changed."));
    }

    log("Replacing the file");
    if let Err(e) = std::fs::rename(path, &spare) {
        let _ = std::fs::remove_file(&copy);
        return Err(format!("The song is in use, so it was not changed ({e}). Pause it and try again."));
    }
    if let Err(e) = std::fs::rename(&copy, path) {
        let _ = std::fs::rename(&spare, path);
        let _ = std::fs::remove_file(&copy);
        return Err(e.to_string());
    }
    log("Removing the spare copy");
    let _ = std::fs::remove_file(&spare);
    Ok(())
}

/// The copy gets the tags and has to read back with the same length and the new title.
fn write_tags(copy: &Path, meta: &Meta, cover: Option<&[u8]>, length: f64, log: &dyn Fn(&str)) -> Result<(), String> {
    let mut file = lofty::read_from_path(copy).map_err(|e| e.to_string())?;
    if file.primary_tag().is_none() {
        let tag = Tag::new(file.primary_tag_type());
        file.insert_tag(tag);
    }
    let tag = file.primary_tag_mut().ok_or("The file has no place for tags")?;
    if !meta.title.is_empty() {
        tag.set_title(meta.title.clone());
    }
    if !meta.artist.is_empty() {
        tag.set_artist(meta.artist.clone());
        tag.insert_text(ItemKey::AlbumArtist, meta.artist.clone());
    }
    if !meta.album.is_empty() {
        tag.set_album(meta.album.clone());
    }
    if !meta.genre.is_empty() {
        tag.set_genre(meta.genre.clone());
    }
    if let Some(year) = meta.year {
        tag.insert_text(ItemKey::RecordingDate, year.to_string());
    }
    if let Some(n) = meta.track {
        tag.set_track(n);
    }
    if let Some(n) = meta.track_count {
        tag.set_track_total(n);
    }
    if let Some(n) = meta.disc {
        tag.set_disk(n);
    }
    if !meta.lyrics.is_empty() {
        tag.insert_text(ItemKey::Lyrics, meta.lyrics.clone());
    }
    if let Some(bytes) = cover {
        if let Ok(mut picture) = Picture::from_reader(&mut &bytes[..]) {
            picture.set_pic_type(PictureType::CoverFront);
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(picture);
        }
    }
    log("Writing the new info");
    file.save_to_path(copy, WriteOptions::default()).map_err(|e| e.to_string())?;

    log("Testing the song");
    let check = lofty::read_from_path(copy).map_err(|e| e.to_string())?;
    if (check.properties().duration().as_secs_f64() - length).abs() > 1.0 {
        return Err("The tagged copy has a different length".into());
    }
    let read_back = check.primary_tag().ok_or("The tags were not written")?;
    if !meta.title.is_empty() && read_back.title().as_deref() != Some(meta.title.as_str()) {
        return Err("The tags did not read back".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_marks_leave_only_the_words() {
        assert_eq!(strip_lrc("[00:12.30] First line\n[00:15.00][00:40.10]Second line\nplain"), "First line\nSecond line\nplain");
    }
}
