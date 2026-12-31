//! Translations of lyrics that listeners wrote for Musixmatch, asked for without an account.

use crate::catalog::Track;
use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::lyrics::{artists_compatible, clean_search_title, letters, likeness, pairs, titles_compatible, LyricLine, Lyrics, Syllable};
use crate::user_data::data_dir;
use crate::util::replace_file;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const HOST: &str = "https://apic-appmobile.musixmatch.com/ws/1.1/";
const APP: &str = "mac-ios-v2.0";
const AGENT: &str = concat!("Mystify/", env!("CARGO_PKG_VERSION"));
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// How long it is left alone after it refused to answer.
const PAUSE: Duration = Duration::from_secs(120);
/// Lines written down differently are the same from here on.
const ALIKE: f32 = 0.82;
/// The same for a translation that no line has taken: likely the line that was heard differently.
const ALIKE_LEFT: f32 = 0.65;
/// How many other editions of a song are asked for.
const EDITIONS: usize = 3;
/// How many lines here can be one line there.
const SPREAD: usize = 3;
/// Ways to write what sounds the same.
const SPOKEN: [(&str, &str); 38] = [
    ("tryna", "trying to"), ("gonna", "going to"), ("wanna", "want to"), ("gotta", "got to"),
    ("cause", "because"), ("cuz", "because"), ("coz", "because"), ("em", "them"), ("til", "until"), ("till", "until"),
    ("zero", "0"), ("one", "1"), ("two", "2"), ("three", "3"), ("four", "4"), ("five", "5"), ("six", "6"),
    ("seven", "7"), ("eight", "8"), ("nine", "9"), ("ten", "10"), ("eleven", "11"), ("twelve", "12"),
    ("thirteen", "13"), ("fourteen", "14"), ("fifteen", "15"), ("sixteen", "16"), ("seventeen", "17"),
    ("eighteen", "18"), ("nineteen", "19"), ("twenty", "20"), ("thirty", "30"), ("forty", "40"), ("fifty", "50"),
    ("sixty", "60"), ("seventy", "70"), ("eighty", "80"), ("ninety", "90"),
];

#[derive(Default)]
struct Access {
    token: Option<String>,
    paused: Option<Instant>,
}
static ACCESS: Mutex<Access> = Mutex::new(Access { token: None, paused: None });

/// The answer to one call, or the status it was refused with.
async fn ask(api: &ApiClient, method: &str, query: &[(&str, &str)]) -> Result<Value, u16> {
    let fixed = [("app_id", APP), ("format", "json")];
    let url = reqwest::Url::parse_with_params(&format!("{HOST}{method}"), fixed.iter().chain(query)).map_err(|_| 0u16)?;
    let bytes = match api.get_public_bytes_limited(url.as_str(), &[("User-Agent", AGENT)], MAX_BYTES).await {
        Ok(bytes) => bytes,
        Err(SpotifyError::Status { status, .. }) => return Err(status),
        Err(_) => return Err(0),
    };
    let mut answer: Value = serde_json::from_slice(&bytes).map_err(|_| 0u16)?;
    match answer["message"]["header"]["status_code"].as_u64() {
        Some(200) => Ok(answer["message"]["body"].take()),
        // Too many calls, and no fault of the token.
        Some(401) if answer["message"]["header"]["hint"] == "captcha" => Err(429),
        status => Err(status.unwrap_or(0) as u16),
    }
}

/// How long it is still left alone.
pub fn resting() -> Option<Duration> {
    PAUSE.checked_sub(ACCESS.lock().ok()?.paused?.elapsed())
}

/// Few new tokens are given out, so one is kept for the next start.
fn token_file() -> std::path::PathBuf {
    data_dir().join("lyrics_token")
}

fn forget_token() {
    if let Ok(mut access) = ACCESS.lock() {
        access.token = None
    }
    let _ = std::fs::remove_file(token_file());
}

async fn token(api: &ApiClient) -> Option<String> {
    {
        let access = ACCESS.lock().ok()?;
        if access.paused.is_some_and(|at| at.elapsed() < PAUSE) {
            return None;
        }
        if access.token.is_some() {
            return access.token.clone();
        }
    }
    if let Some(kept) = std::fs::read_to_string(token_file()).ok().filter(|t| !t.is_empty()) {
        ACCESS.lock().ok()?.token = Some(kept.clone());
        return Some(kept);
    }
    let answer = ask(api, "token.get", &[]).await;
    let token = answer.ok().and_then(|b| Some(b["user_token"].as_str()?.to_owned())).filter(|t| !t.is_empty());
    if let Some(token) = &token {
        replace_file(&token_file(), token)
    }
    let mut access = ACCESS.lock().ok()?;
    access.paused = token.is_none().then(Instant::now);
    access.token = token.clone();
    token
}

/// Like [`ask`], with a token that is renewed once.
async fn ask_known(api: &ApiClient, method: &str, query: &[(&str, &str)]) -> Option<Value> {
    for _ in 0..2 {
        let token = token(api).await?;
        let mut all = query.to_vec();
        all.push(("usertoken", &token));
        match ask(api, method, &all).await {
            Ok(body) => return Some(body),
            Err(401) => forget_token(),
            // Not there, which is an answer too.
            Err(404) => return Some(Value::Null),
            Err(402 | 403 | 429) => {
                ACCESS.lock().ok()?.paused = Some(Instant::now());
                return None;
            }
            Err(_) => return None,
        }
    }
    ACCESS.lock().ok()?.paused = Some(Instant::now());
    None
}

/// The lead and the supporting voice of a line, or what they mean.
pub type Voices<T> = (T, Option<String>);

/// Lines as they are written there, with what they mean.
type Pairs = Vec<(String, String)>;

/// Asked again after this long, as someone may have written or improved a translation since.
const KEPT: Duration = Duration::from_secs(60 * 24 * 60 * 60);
/// The same for a song that is not translated, or only in part.
const KEPT_WITHOUT: Duration = Duration::from_secs(5 * 24 * 60 * 60);
/// About 12 MB.
const MOST_KEPT: usize = 3000;

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Kept {
    Now {
        editions: Pairs,
        /// Whether the song was looked for as well when this is another version of it.
        #[serde(default)]
        versions: bool,
    },
    Before(Pairs),
}

fn kept_file(uri: &str, language: &str) -> Option<std::path::PathBuf> {
    let id = uri.strip_prefix("spotify:track:")?;
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (plain(id) && plain(language)).then(|| data_dir().join("translations").join(format!("{id}.{language}.json")))
}

/// What was kept, and whether it is still good without asking again. `enough` says whether it is all of the song.
fn read_kept(file: &std::path::Path, version: bool, enough: impl Fn(&Pairs) -> bool) -> Option<(Pairs, bool)> {
    let kept: Kept = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let age = std::fs::metadata(file).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    Some(match kept {
        // Only one edition was looked at then.
        Kept::Before(known) => (known, false),
        Kept::Now { editions, versions } => {
            let good = (versions || !version) && age < if enough(&editions) { KEPT } else { KEPT_WITHOUT };
            (editions, good)
        }
    })
}

fn keep(file: &std::path::Path, known: &Pairs) {
    let (Some(dir), Ok(text)) = (file.parent(), serde_json::to_string(&serde_json::json!({ "editions": known, "versions": true }))) else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    replace_file(file, &text);
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    if all.len() > MOST_KEPT {
        all.sort_by_key(|f| f.metadata().and_then(|m| m.modified()).ok());
        for old in &all[..MOST_KEPT / 10] {
            let _ = std::fs::remove_file(old.path());
        }
    }
}

/// `None` if there was no answer. `enough` says whether other editions of the song are not needed.
async fn fetch_known(api: &ApiClient, track: &Track, language: &str, enough: impl Fn(&Pairs) -> bool) -> Option<Pairs> {
    let title = song_of(&track.title);
    let artist = track.artists.first().map_or(&track.artist_names, |a| &a.name);
    let found = find_track(api, track).await?;
    let Some(id) = found["track_id"].as_u64() else { return Some(Vec::new()) };
    let mut known = fetch_edition(api, id, language).await?;
    if enough(&known) {
        return Some(known);
    }
    // Listeners translate each edition by itself, and the album may have what the single has not.
    let query = [("q_track", title.as_str()), ("q_artist", artist), ("f_has_lyrics", "1"), ("page_size", "20")];
    let Some(found) = ask_known(api, "track.search", &query).await else { return Some(known) };
    for other in editions(&found, &found_song(&title, artist), id) {
        let Some(more) = fetch_edition(api, other, language).await else { break };
        add_edition(&mut known, more);
        if enough(&known) {
            break;
        }
    }
    Some(known)
}

async fn fetch_edition(api: &ApiClient, id: u64, language: &str) -> Option<Pairs> {
    let id = id.to_string();
    let query = [("track_id", id.as_str()), ("selected_language", language), ("translation_fields_set", "minimal"), ("comment_format", "text")];
    let body = ask_known(api, "crowd.track.translations.get", &query).await?;
    let list = body["translations_list"].as_array().map(Vec::as_slice).unwrap_or_default();
    Some(list.iter().flat_map(|t| {
        let t = &t["translation"];
        // The two can differ by a word, and either may be how the line is written here.
        ["matched_line", "snippet"].into_iter().filter_map(|k| Some((t[k].as_str()?.to_owned(), t["description"].as_str()?.trim().to_owned())))
    }).collect())
}

/// The number a song has there, and what tells whether it is the right one.
async fn find_track(api: &ApiClient, track: &Track) -> Option<Value> {
    // Lyrics and their translation are asked for one after the other.
    static LAST: Mutex<Option<(String, Value)>> = Mutex::new(None);
    if let Some((_, found)) = LAST.lock().ok()?.as_ref().filter(|(uri, _)| *uri == track.uri && !uri.is_empty()) {
        return Some(found.clone());
    }
    let title = clean_search_title(&track.title);
    let artist = track.artists.first().map_or(&track.artist_names, |a| &a.name);
    let seconds = (track.duration_ms as f64 / 1000.).round().to_string();
    let mut query = vec![("q_track", title.as_str()), ("q_artist", artist), ("q_duration", &seconds)];
    if let Some(id) = track.uri.strip_prefix("spotify:track:") {
        query.push(("track_spotify_id", id))
    }
    let found = ask_known(api, "matcher.track.get", &query).await?["track"].take();
    *LAST.lock().ok()? = Some((track.uri.clone(), found.clone()));
    Some(found)
}

/// Lyrics with a time for every word, which people have tapped along with the song.
pub(crate) async fn load_word_times(api: &ApiClient, track: &Track) -> Option<Lyrics> {
    let found = find_track(api, track).await?;
    let same = titles_compatible(&track.title, found["track_name"].as_str()?) && artists_compatible(&track.artist_names, found["artist_name"].as_str()?);
    let length = found["track_length"].as_f64()?;
    if !same || (length - track.duration_ms as f64 / 1000.).abs() > 4. || found["has_richsync"].as_u64() != Some(1) {
        return None;
    }
    let id = found["track_id"].as_u64()?.to_string();
    let body = ask_known(api, "track.richsync.get", &[("track_id", &id)]).await?;
    word_times(body["richsync"]["richsync_body"].as_str()?)
}

fn word_times(body: &str) -> Option<Lyrics> {
    let lines: Vec<Value> = serde_json::from_str(body).ok()?;
    let ms = |seconds: f64| (seconds.max(0.) * 1000.).round() as u64;
    let lines: Vec<LyricLine> = lines.iter().filter_map(|line| {
        let (from, until) = (line["ts"].as_f64()?, line["te"].as_f64()?);
        let parts = line["l"].as_array()?;
        let (mut words, mut syllables) = (String::new(), Vec::<Syllable>::new());
        for (n, part) in parts.iter().enumerate() {
            let (text, at) = (part["c"].as_str()?, part["o"].as_f64()?);
            if !text.trim().is_empty() {
                let end = parts.get(n + 1).and_then(|p| p["o"].as_f64()).map_or(until, |o| from + o);
                syllables.push(Syllable { start: words.len(), start_ms: ms(from + at), end_ms: Some(ms(end.max(from + at))) });
            }
            words.push_str(text);
        }
        words.truncate(words.trim_end().len());
        (!syllables.is_empty() && !words.starts_with(char::is_whitespace)).then(|| LyricLine { start_ms: ms(from), end_ms: Some(ms(until)), words, syllables, ..Default::default() })
    }).collect();
    let ordered = lines.windows(2).all(|l| l[0].start_ms <= l[1].start_ms);
    (!lines.is_empty() && ordered).then(|| Lyrics { sync_type: "SYLLABLE_SYNCED".into(), lines, provider: Some("musixmatch".into()), provider_display_name: Some("Musixmatch".into()), ..Default::default() })
}

/// The title without what tells a version of a song from the song: "Harbor - Acoustic" is "Harbor".
/// What is sung is mostly the same, and only one of them may have a translation.
fn song_of(title: &str) -> String {
    const VERSIONS: [&str; 16] = ["acoustic", "stripped", "live", "sped", "slowed", "nightcore", "demo", "remix", "mix", "edit", "version", "session", "sessions", "unplugged", "instrumental", "mixed"];
    let mut s = clean_search_title(title);
    loop {
        let cut = if let Some(n) = s.rfind(" - ") {
            Some((n, n + 3))
        } else if s.ends_with([')', ']']) {
            s.rfind(['(', '[']).map(|n| (n, n + 1))
        } else {
            None
        };
        let Some((end, from)) = cut else { return s };
        let version = s[from..].to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| VERSIONS.contains(&w));
        if !version || s[..end].trim().is_empty() {
            return s;
        }
        s = clean_search_title(&s[..end])
    }
}

type Song = (Vec<char>, Vec<char>);
fn found_song(title: &str, artist: &str) -> Song {
    (letters(&clean_search_title(title)), letters(artist))
}

/// Other editions of a song among what a search found, the same title before remixes and concerts.
fn editions(found: &Value, song: &Song, first: u64) -> Vec<u64> {
    let mut seen = Vec::new();
    let mut out: Vec<(bool, u64)> = found["track_list"].as_array().into_iter().flatten().filter_map(|t| {
        let t = &t["track"];
        let id = t["track_id"].as_u64()?;
        let (title, artist) = found_song(t["track_name"].as_str()?, t["artist_name"].as_str()?);
        let whose = !song.1.is_empty() && artist.windows(song.1.len()).any(|a| a == song.1);
        if id == first || song.0.is_empty() || !whose || !title.starts_with(&song.0) {
            return None;
        }
        // Several entries can be one recording.
        let recording = t["commontrack_id"].as_u64().unwrap_or(id);
        (!seen.contains(&recording)).then(|| {
            seen.push(recording);
            (title != song.0, id)
        })
    }).collect();
    out.sort_by_key(|(other, _)| *other);
    out.into_iter().take(EDITIONS).map(|(_, id)| id).collect()
}

/// What was there first stays, so a line does not change its meaning.
fn add_edition(known: &mut Pairs, more: Pairs) {
    let had: std::collections::HashSet<_> = known.iter().map(|(from, _)| letters(&plain(from))).collect();
    known.extend(more.into_iter().filter(|(from, _)| !had.contains(&letters(&plain(from)))));
}

/// Whether most lines have a translation. The rest is often only sounds.
fn covers(lines: &[Voices<String>], known: &Pairs) -> bool {
    let placed = place_voices(lines, known);
    let words = lines.iter().zip(&placed).filter(|(l, _)| !letters(&l.0).is_empty());
    let (all, some) = words.fold((0, 0), |(all, some), (_, p)| (all + 1, some + usize::from(p.0.is_some())));
    some * 10 >= all * 8
}

/// What each of `lines` means in `language`, where someone has translated it. Kept, so that it is
/// there at once the next time, also without a connection.
pub async fn load_translation(api: &ApiClient, track: &Track, language: &str, lines: &[Voices<String>]) -> Option<Vec<Voices<Option<String>>>> {
    let file = kept_file(&track.uri, language);
    let kept = file.as_deref().and_then(|f| read_kept(f, song_of(&track.title) != clean_search_title(&track.title), |known| covers(lines, known)));
    let known = match kept {
        Some((known, true)) => known,
        old => match fetch_known(api, track, language, |known| covers(lines, known)).await {
            Some(new) => {
                // An empty answer does not take away what was there.
                let known = match old {
                    Some((old, _)) if new.is_empty() => old,
                    _ => new,
                };
                if let Some(file) = &file {
                    keep(file, &known)
                }
                known
            }
            None => old?.0,
        },
    };
    let placed = place_voices(lines, &known);
    placed.iter().any(|(lead, other)| lead.is_some() || other.is_some()).then_some(placed)
}

/// Like [`place`], for lines that a second voice may answer. There both are often one line, as in
/// "I went away (don't go)".
fn place_voices(lines: &[Voices<String>], known: &[(String, String)]) -> Vec<Voices<Option<String>>> {
    let leads: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
    let placed = place(&leads, known, ALIKE_LEFT);
    let known_whole = prepare(known);
    lines.iter().enumerate().map(|(i, (lead, other))| {
        let Some(other) = other.as_deref().filter(|o| !letters(o).is_empty()) else { return (placed[i].clone(), None) };
        let bracketed = |text: &str| {
            let text = text.trim_matches(|c: char| c.is_whitespace() || "(),".contains(c));
            if other.trim_start().starts_with('(') { format!("({text})") } else { text.to_owned() }
        };
        let (alone, both) = (plain(lead), plain(&format!("{lead} {other}")));
        let whole = known_whole.iter().find(|k| k.letters == letters(&both)).or_else(|| {
            let (alone, both) = (pairs(&alone), pairs(&both));
            known_whole.iter().map(|k| (likeness(&both, &k.pairs), k))
                // Not when it is the lead alone.
                .filter(|(alike, k)| *alike >= ALIKE && *alike > likeness(&alone, &k.pairs))
                .max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k)
        });
        if let Some(k) = whole.filter(|k| !k.same && !letters(&alone).is_empty()) {
            if let Some((a, b)) = k.text.split_once('(').filter(|(a, b)| !letters(a).is_empty() && !letters(b).is_empty()) {
                return (Some(a.trim().to_owned()), Some(bracketed(b)));
            }
            if let [a, b] = &spread(k.text, &[letters(lead).len(), letters(other).len()])[..] {
                return (Some(a.clone()), Some(bracketed(b)));
            }
        }
        // It often repeats a line of the lead. Few words are easily taken for others, so they have to fit well.
        let echo = leads.iter().position(|l| letters(l) == letters(other)).and_then(|j| placed[j].clone());
        let own = echo.or_else(|| place(&[other.to_owned()], known, ALIKE).remove(0));
        (placed[i].clone(), own.map(|t| bracketed(&t)))
    }).collect()
}

/// A line with slang, shortened words and numbers written the same way everywhere.
fn plain(line: &str) -> String {
    let line = line.to_lowercase().replace('\u{2019}', "'");
    let words = line.split(|c: char| !c.is_alphanumeric() && c != '\'').map(|w| {
        let bare = w.trim_matches('\'');
        if let Some((_, long)) = SPOKEN.iter().find(|(short, _)| *short == bare) {
            (*long).to_owned()
        } else if w.ends_with("in'") {
            format!("{bare}g")
        } else {
            bare.to_owned()
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

struct Known<'a> {
    letters: Vec<char>,
    pairs: Vec<(char, char)>,
    text: &'a str,
    same: bool,
    /// Only what stands before or within the brackets of a line.
    part: bool,
}

/// The words before the brackets a line ends with, and those within.
fn brackets(line: &str) -> Option<(&str, &str)> {
    let (lead, echo) = line.trim_end().strip_suffix(')')?.split_once('(')?;
    (!letters(lead).is_empty() && !letters(echo).is_empty()).then(|| (lead.trim(), echo.trim()))
}

fn prepare(known: &[(String, String)]) -> Vec<Known<'_>> {
    let one = |from: &str, text, part| {
        let plain = plain(from);
        Known { letters: letters(&plain), pairs: pairs(&plain), text, same: letters(from) == letters(text), part }
    };
    let whole = known.iter().map(|(from, to)| one(from, to, false));
    // An echo in brackets is often left out here, or is a voice of its own.
    let parts = known.iter().filter_map(|(from, to)| Some((brackets(from)?, brackets(to)?)))
        .flat_map(|(from, to)| [one(from.0, to.0, true), one(from.1, to.1, true)]);
    whole.chain(parts).filter(|k| !k.letters.is_empty() && !letters(k.text).is_empty()).collect()
}

/// Puts translations of single lines below the lines of a song that someone else wrote down.
/// Those that no line has taken go to lines that are alike by `left`.
fn place(lines: &[String], known: &[(String, String)], left: f32) -> Vec<Option<String>> {
    let known = prepare(known);
    let plain: Vec<String> = lines.iter().map(|l| plain(l)).collect();
    let own: Vec<Vec<char>> = plain.iter().map(|l| letters(l)).collect();
    let closest = |line: &str, least: f32, among: &dyn Fn(&Known) -> bool| {
        let mine = pairs(line);
        known.iter().filter(|k| among(k))
            .map(|k| (likeness(&mine, &k.pairs), k))
            .filter(|(alike, _)| *alike >= least)
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let mut out = vec![None; lines.len()];
    let mut found = vec![false; lines.len()];
    let mut used: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &own[i];
        if line.is_empty() {
            i += 1;
            continue;
        }
        let exact = known.iter().find(|k| k.letters == *line);
        if let Some(parts) = exact.is_none().then(|| joined(line, &known)).flatten() {
            out[i] = Some(join(&lines[i], &parts));
            found[i] = true;
            used.extend(parts.iter().map(|k| stem(k.text)));
            i += 1;
            continue;
        }
        // One line there can be several here.
        let most = own[i..].iter().take(SPREAD).take_while(|l| !l.is_empty()).count();
        let best = exact.map(|k| (k, 1)).or_else(|| {
            let any = (1..=most).rev().filter_map(|n| closest(&plain[i..i + n].concat(), ALIKE, &|_| true).map(|(alike, k)| (alike, k, n)))
                // Not when it fits better without the line it would begin with.
                .filter(|&(alike, k, n)| n == 1 || likeness(&pairs(&plain[i + 1..i + n].concat()), &k.pairs) < alike);
            any.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k, n)| (k, n))
        });
        let Some((k, n)) = best else {
            i += 1;
            continue;
        };
        // A line that is the same in both languages needs nothing below it.
        if !k.same {
            let lengths: Vec<usize> = own[i..i + n].iter().map(Vec::len).collect();
            for (at, part) in spread(k.text, &lengths).into_iter().enumerate() {
                out[i + at] = Some(part)
            }
        }
        found[i..i + n].fill(true);
        used.push(stem(k.text));
        i += n
    }
    for i in (0..lines.len()).filter(|&i| !found[i] && !own[i].is_empty()) {
        // Half of a line there may come again without the other half.
        let again = (0..lines.len()).find(|&j| found[j] && own[j] == own[i]).map(|j| out[j].as_ref().map(|t| t.trim_end_matches(',').to_owned()));
        out[i] = again.unwrap_or_else(|| closest(&plain[i], left, &|k| !k.same && !k.part && !used.contains(&stem(k.text))).map(|(_, k)| k.text.to_owned()))
    }
    for (line, text) in lines.iter().zip(&mut out) {
        // One that is all in brackets stays so.
        if let Some(text) = text.as_mut().filter(|t| !t.starts_with('(') && line.starts_with('(') && line.ends_with(')')) {
            *text = format!("({})", text.replace(" (", ", ").replace(['(', ')'], ""))
        }
    }
    out
}

/// Divides a translation among lines of these lengths, at a pause close to where they break.
fn spread(text: &str, lengths: &[usize]) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < lengths.len() {
        return vec![text.to_owned()];
    }
    let size = |w: &[&str]| w.iter().map(|w| w.chars().count()).sum::<usize>() as f32;
    let (all, total) = (size(&words), lengths.iter().sum::<usize>() as f32);
    let (mut parts, mut from, mut before) = (Vec::new(), 0, 0);
    for (n, length) in lengths.iter().enumerate() {
        before += length;
        let left = lengths.len() - n - 1;
        let cost = |to: usize| {
            let last = words[to - 1];
            let pause = if last.ends_with([',', ';', ':', '.', '!', '?', '\u{2026}']) {
                -0.25
            } else if last.chars().count() <= 3 {
                0.1
            } else {
                0.
            };
            (size(&words[..to]) / all - before as f32 / total).abs() + pause
        };
        let to = if left == 0 {
            words.len()
        } else {
            (from + 1..=words.len() - left).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(from + 1)
        };
        parts.push(words[from..to].join(" "));
        from = to
    }
    parts
}

/// A translation without its echo, which tells whether it has been used.
fn stem(text: &str) -> &str {
    brackets(text).map_or(text, |b| b.0)
}

/// The translations of a line that is several lines there.
fn joined<'k, 'a>(line: &[char], known: &'k [Known<'a>]) -> Option<Vec<&'k Known<'a>>> {
    let mut rest = line;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        // Short exclamations would fit in the middle of words.
        let k = known.iter().filter(|k| k.letters.len() > 3 && rest.starts_with(&k.letters)).max_by_key(|k| k.letters.len())?;
        rest = &rest[k.letters.len()..];
        parts.push(k)
    }
    Some(parts)
}

/// Makes one line of `parts`, with commas and small letters where `line` has them.
fn join(line: &str, parts: &[&Known]) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for k in parts {
        let (mut before, mut comma, mut small) = (0, false, false);
        for word in line.split_whitespace() {
            if before >= at {
                small = word.starts_with(char::is_lowercase) || word == "I" || word.starts_with("I'") || word.starts_with("I\u{2019}");
                break;
            }
            before += letters(&plain(word)).len();
            comma = word.ends_with(',')
        }
        at += k.letters.len();
        if out.is_empty() {
            out.push_str(k.text);
            continue;
        }
        if comma && out.ends_with(char::is_alphanumeric) {
            out.push(',')
        }
        out.push(' ');
        let mut text = k.text.chars();
        match text.next().filter(|_| small) {
            Some(first) => out.extend(first.to_lowercase().chain(text)),
            None => out.push_str(k.text),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_found_is_kept_for_the_next_time() {
        let dir = std::env::temp_dir().join(format!("mystify-kept-{}", std::process::id()));
        let file = dir.join("a.pt.json");
        let all = |known: &Pairs| !known.is_empty();
        assert!(read_kept(&file, false, all).is_none());
        let known = vec![("Hold me".to_owned(), "Me abraça".to_owned())];
        keep(&file, &known);
        assert_eq!(read_kept(&file, false, all), Some((known.clone(), true)));
        // Part of a song is asked for again sooner, as listeners go on translating it.
        let week = std::time::SystemTime::now() - Duration::from_secs(7 * 24 * 60 * 60);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(week).unwrap();
        assert_eq!(read_kept(&file, false, all), Some((known.clone(), true)));
        assert_eq!(read_kept(&file, false, |_| false), Some((known.clone(), false)));
        // From when only one edition was looked at. Still there without a connection.
        std::fs::write(&file, r#"[["Hold me","Me abraça"]]"#).unwrap();
        assert_eq!(read_kept(&file, false, all), Some((known, false)));
        // A version of a song, from when the song itself was not looked for.
        std::fs::write(&file, r#"{"editions":[["Hold me","Me abraça"]]}"#).unwrap();
        assert!(read_kept(&file, false, all).unwrap().1 && !read_kept(&file, true, all).unwrap().1);
        // Songs without a translation are not asked for each time either.
        keep(&file, &Vec::new());
        assert_eq!(read_kept(&file, false, all), Some((Vec::new(), true)));
        std::fs::remove_dir_all(dir).unwrap();
        // Only names that stay inside the folder.
        assert!(kept_file("spotify:track:../../x", "pt").is_none());
        assert!(kept_file("spotify:local:a", "pt").is_none());
        assert!(kept_file("spotify:track:3zOYmiNOuyDL0ClxJcEJ0T", "pt").is_some());
    }

    #[test]
    fn words_tapped_along_have_their_times() {
        let l = word_times(r#"[{"ts":11.17,"te":13.0,"l":[{"c":"Row","o":0},{"c":" ","o":0.25},{"c":"é","o":0.45},{"c":" ","o":0.6},{"c":"on","o":0.9}],"x":"Row é on"},{"ts":14,"te":15,"l":[{"c":" ","o":0}],"x":""}]"#).unwrap();
        assert_eq!(l.lines.len(), 1);
        let line = &l.lines[0];
        assert_eq!((line.words.as_str(), line.start_ms, line.end_ms), ("Row é on", 11_170, Some(13_000)));
        let times: Vec<_> = line.syllables.iter().map(|s| (&line.words[s.start..], s.start_ms, s.end_ms.unwrap())).collect();
        assert_eq!(times, [("Row é on", 11_170, 11_420), ("é on", 11_620, 11_770), ("on", 12_070, 13_000)]);
        assert!(word_times("[]").is_none() && word_times("{").is_none());
    }

    #[test]
    fn other_editions_fill_what_is_missing() {
        let t = |id: u64, recording: u64, name: &str, artist: &str| serde_json::json!({ "track": { "track_id": id, "commontrack_id": recording, "track_name": name, "artist_name": artist } });
        let found = serde_json::json!({ "track_list": [
            t(1, 10, "Harbor", "The Rowers"), t(2, 20, "Harbor - Night Remix", "Someone feat. The Rowers"), t(3, 30, "Harbor", "Other Band"),
            t(4, 40, "Harbor (Remastered 2011)", "The Rowers"), t(5, 40, "Harbor", "The Rowers"), t(6, 60, "Old Harbor", "The Rowers"),
        ] });
        assert_eq!(editions(&found, &found_song("Harbor", "The Rowers"), 1), [4, 2]);
        assert!(editions(&Value::Null, &found_song("Harbor", "The Rowers"), 1).is_empty());
        // A version of it looks for the song.
        for title in ["Harbor (Old Town) - Stripped", "Harbor (Old Town) [Live at Home]", "Harbor (Old Town) (Acoustic) - Sped Up", "Harbor (Old Town)"] {
            assert_eq!(song_of(title), "Harbor (Old Town)");
        }
        assert_eq!((song_of("Live"), song_of("(Live)"), song_of("Alive - Olive")), ("Live".into(), "(Live)".into(), "Alive - Olive".into()));

        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let lines: Vec<Voices<String>> = ["Row until the morning", "The harbor is closed", "Hold the light"].map(|l| (l.to_owned(), None)).into();
        let mut known = vec![p("Row until the morning", "Reme até de manhã")];
        assert!(!covers(&lines, &known));
        add_edition(&mut known, vec![p("Row until the mornin'", "Remar até amanhecer"), p("The harbor is closed", "O porto está fechado"), p("Hold the light", "Segure a luz")]);
        assert!(covers(&lines, &known));
        assert_eq!(place_voices(&lines, &known)[0].0.as_deref(), Some("Reme até de manhã"));
    }

    #[test]
    fn translations_find_their_lines() {
        let known = [
            ("The river is cold tonight", "O rio está frio hoje"),
            ("I count the lamps", "Eu conto as luzes"),
            ("and walk along the stones", "e ando pelas pedras"),
            ("Nobody else is here, only me", "Ninguém mais aqui, só eu"),
            ("Oh la la", "Oh, la la"),
        ].map(|(a, b)| (a.to_string(), b.to_string()));
        let lines = [
            "The river is cold tonight,",
            "The rivers cold tonight",
            "I count the lamps and walk along the stones",
            "♪",
            "Nobody else is here,",
            "only me",
            "Oh la la",
            "Nothing they know",
            "THE RIVER IS COLD TONIGHT",
        ].map(String::from);
        let got = place(&lines, &known, ALIKE_LEFT);
        let got: Vec<_> = got.iter().map(Option::as_deref).collect();
        assert_eq!(got, [
            Some("O rio está frio hoje"),
            Some("O rio está frio hoje"),
            Some("Eu conto as luzes e ando pelas pedras"),
            None,
            Some("Ninguém mais aqui,"),
            Some("só eu"),
            None,
            None,
            Some("O rio está frio hoje"),
        ]);
        assert_eq!(place(&lines, &[], ALIKE_LEFT), vec![None; lines.len()]);
    }

    #[test]
    fn translations_left_over_find_lines_written_differently() {
        let known = [
            ("18, I'm tall enough to reach it", "18, tenho altura para alcançar"),
            ("The boats are leaving the harbor", "Os barcos saem do porto"),
        ].map(|(a, b)| (a.to_string(), b.to_string()));
        let lines = [
            "Eighteen, I'm tall enough to reach it",
            "The boats are leaving the harbor",
            "The boats were lost in the winter",
            "Eighteen, I'm tall enough to reach it",
        ].map(String::from);
        let got = place(&lines, &known, ALIKE_LEFT);
        let got: Vec<_> = got.iter().map(Option::as_deref).collect();
        assert_eq!(got, [
            Some("18, tenho altura para alcançar"),
            Some("Os barcos saem do porto"),
            None,
            Some("18, tenho altura para alcançar"),
        ]);
    }

    #[test]
    fn a_translation_is_divided_among_lines_that_are_one_there() {
        let known = [
            ("Paintin' all the walls, tryin' to stay awake", "Pintando todas as paredes, tentando ficar acordado"),
            ("Carry the lantern right over the bridge", "Leve a lanterna por cima da ponte"),
            ("Maybe I only started to hear a little thunder", "Talvez eu tenha começado a ouvir um trovão"),
        ].map(|(a, b)| (a.to_string(), b.to_string()));
        let lines = [
            "Painting all the walls",
            "Tryna stay awake",
            "Carry the lantern",
            "right over the bridge",
            "Maybe I only thought you'd hear a little thunder",
            "Painting all the walls",
            "Nobody knows",
            "right over the bridge",
        ].map(String::from);
        let got = place(&lines, &known, ALIKE_LEFT);
        let got: Vec<_> = got.iter().map(Option::as_deref).collect();
        assert_eq!(got, [
            Some("Pintando todas as paredes,"),
            Some("tentando ficar acordado"),
            Some("Leve a lanterna"),
            Some("por cima da ponte"),
            Some("Talvez eu tenha começado a ouvir um trovão"),
            Some("Pintando todas as paredes"),
            None,
            Some("por cima da ponte"),
        ]);
        assert_eq!(spread("Fim", &[4, 5]), ["Fim"]);
        // The first line is no part of what follows it.
        let known = [("I would never leave it on the table (leave it on the table)".to_string(), "Eu nunca deixaria na mesa (deixaria na mesa)".to_string())];
        let lines = ["(Back to the sea)", "I would never leave it on the table", "(Leave it on the table)"].map(String::from);
        let got = place(&lines, &known, ALIKE_LEFT);
        assert_eq!(got.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, Some("Eu nunca deixaria na mesa"), Some("(deixaria na mesa)")]);
    }

    #[test]
    fn an_echo_in_brackets_does_not_hide_the_line() {
        let known = [
            ("So wake me (Wake me)", "Então me acorde (Me acorde)"),
            ("Before we land (We land)", "Antes que a gente pouse (A gente pouse)"),
            ("So wake me", "Então me acorde"),
            ("I don't wanna sleep again (Again)", "Eu não quero dormir de novo (De novo)"),
            ("Somebody painted the ceiling blue (Blue)", "Alguém pintou o teto de azul (Azul)"),
        ].map(|(a, b)| (a.to_string(), b.to_string()));
        let lines = [
            ("So wake me before we land", None),
            ("So wake me, I don't wanna sleep again", None),
            ("Somebody painted the ceiling blue", None),
            ("Somebody painted the ceiling blue (blue)", None),
            ("Somebody painted the ceiling blue", Some("(Blue)")),
            ("So wake me before we land", Some("(We land)")),
        ].map(|(a, b): (&str, Option<&str>)| (a.to_string(), b.map(String::from)));
        let got = place_voices(&lines, &known);
        let got: Vec<_> = got.iter().map(|(a, b)| (a.as_deref().unwrap_or(""), b.as_deref())).collect();
        assert_eq!(got, [
            ("Então me acorde antes que a gente pouse", None),
            ("Então me acorde, eu não quero dormir de novo", None),
            ("Alguém pintou o teto de azul", None),
            ("Alguém pintou o teto de azul (Azul)", None),
            ("Alguém pintou o teto de azul", Some("(Azul)")),
            ("Então me acorde antes que a gente pouse", Some("(A gente pouse)")),
        ]);
    }

    #[test]
    fn a_second_voice_has_its_own_translation() {
        let known = [
            ("Maybe the lamp was out (we came too late)", "Talvez a luz estivesse apagada (nós chegamos tarde)"),
            ("Maybe the lamp was out (I came too late)", "Talvez a luz estivesse apagada (eu cheguei tarde)"),
            ("Maybe the lamp was out", "Talvez a luz estivesse apagada"),
            ("Row until the morning, row with me", "Reme até de manhã, reme comigo"),
            ("The harbor is closed", "O porto está fechado"),
        ].map(|(a, b)| (a.to_string(), b.to_string()));
        let lines = [
            ("Maybe the lamp was out", Some("(I came too late)")),
            ("Maybe the lamp was out", Some("(We came too late)")),
            ("Maybe the lamp was out", None),
            ("Maybe the lamp was out", Some("(Hey, hey)")),
            ("Row until the morning", Some("Row with me")),
            ("The harbor is closed", Some("(The harbor is closed)")),
        ].map(|(a, b)| (a.to_string(), b.map(String::from)));
        let got = place_voices(&lines, &known);
        let got: Vec<_> = got.iter().map(|(a, b)| (a.as_deref().unwrap_or(""), b.as_deref())).collect();
        assert_eq!(got, [
            ("Talvez a luz estivesse apagada", Some("(eu cheguei tarde)")),
            ("Talvez a luz estivesse apagada", Some("(nós chegamos tarde)")),
            ("Talvez a luz estivesse apagada", None),
            ("Talvez a luz estivesse apagada", None),
            ("Reme até de manhã,", Some("reme comigo")),
            ("O porto está fechado", Some("(O porto está fechado)")),
        ]);
    }

    #[tokio::test]
    #[ignore = "asks Musixmatch"]
    async fn a_song_with_line_times_elsewhere_has_word_times() {
        let track = Track {
            uri: "spotify:track:0Sn0hAaE5yQxyduDZuqWoY".into(),
            title: "Your Guilty Pleasure".into(),
            artist_names: "Henry Verus".into(),
            duration_ms: 174_149,
            ..Default::default()
        };
        let lyrics = load_word_times(&ApiClient::new(""), &track).await.unwrap();
        assert!(lyrics.lines.len() > 15 && lyrics.lines.iter().all(|l| l.syllables.len() > 1));
    }

    #[tokio::test]
    #[ignore = "asks Musixmatch"]
    async fn a_known_song_has_a_translation() {
        // The second one has only a few lines where it is looked for first.
        for (id, title, album, ms) in [("0VjIjW4GlUZAMYd2vXMi3b", "Blinding Lights", "After Hours", 200_040), ("4PhsKqMdgMEUSstTDAmMpg", "Often", "Beauty Behind The Madness", 249_040)] {
        let api = ApiClient::new("");
        let track = Track {
            uri: format!("spotify:track:{id}"),
            title: title.into(),
            artist_names: "The Weeknd".into(),
            duration_ms: ms,
            ..Default::default()
        };
        let lyrics = crate::lyrics::load_lrclib(&api, title, "The Weeknd", "The Weeknd", album, ms).await.unwrap().lyrics;
        let lines: Vec<_> = lyrics.lines.iter().map(|l| (l.words.clone(), l.background_words.clone())).collect();
        let found = load_translation(&api, &track, "pt", &lines).await.unwrap();
        let (some, all) = (found.iter().filter(|l| l.0.is_some()).count(), lines.iter().filter(|l| !letters(&l.0).is_empty()).count());
        eprintln!("{title}: {some} of {all} lines");
        assert!(some * 10 >= all * 6);
        }
    }
}
