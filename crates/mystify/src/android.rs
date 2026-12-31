//! The way into the app on Android, and what the activity in `android/` and the app tell each
//! other: small JSON objects, one queue for each direction.
use super::*;
use jni_sys::{jclass, jstring, JNIEnv};
use rust_glass::{
    android::{AndroidApp, Request},
    input::Event as Input,
};
use mystify_player::{Player, PlayerCommand, PlayerState};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering::Relaxed, mpsc, Mutex, OnceLock};

static OUT: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);
static NEXT: OnceLock<Mutex<mpsc::Receiver<String>>> = OnceLock::new();
static PLAYER: Mutex<Option<Player>> = Mutex::new(None);
/// Why Android did not install an update.
static REFUSED: Mutex<Option<String>> = Mutex::new(None);

fn queue() -> &'static Mutex<mpsc::Receiver<String>> {
    NEXT.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        *OUT.lock().unwrap() = Some(tx);
        Mutex::new(rx)
    })
}

fn ask(message: Value) {
    queue();
    if let Some(out) = OUT.lock().unwrap().as_ref() {
        let _ = out.send(message.to_string());
    }
}

/// Hands a downloaded app to Android, which asks before it installs it over this one.
pub fn install(apk: &std::path::Path) {
    ask(json!({ "install": apk.to_string_lossy() }))
}

/// Lets the listener send a link with another app.
pub fn share(link: &str) {
    ask(json!({ "share": link }))
}

/// Puts a picture into the gallery and lets the listener send it.
pub fn picture(file: &std::path::Path) {
    ask(json!({ "picture": file.to_string_lossy() }))
}

/// Opens the question of Android. It erases what the app has kept as well.
pub fn uninstall() {
    ask(json!({ "uninstall": true }))
}

/// Lets the phone answer a finger, as far as its owner wants that.
pub fn buzz(what: phone::Buzz) {
    let what = match what {
        phone::Buzz::Far => "far",
        phone::Buzz::Done => "done",
        phone::Buzz::Held => "held",
    };
    ask(json!({ "buzz": what }))
}

pub fn refused() -> Option<String> {
    REFUSED.lock().unwrap().take()
}

static MUSIC: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);

/// The music on the device, once Android lets the app read it. Call it where waiting is fine.
pub fn music_folder() -> Option<String> {
    let (tx, rx) = mpsc::channel();
    *MUSIC.lock().unwrap() = Some(tx);
    ask(json!({ "music": true }));
    let allowed = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
    let folder = "/storage/emulated/0/Music";
    (allowed && std::path::Path::new(folder).is_dir()).then(|| folder.to_owned())
}

/// Goes to the background, as there is nothing left to go back to.
pub fn leave() {
    ask(json!({ "leave": true }))
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    if ALONE.load(Relaxed) {
        // Only the music is left here. The activity starts the app anew.
        return;
    }
    // Everything that is kept lies in the folder of the app, which others cannot read.
    if let Some(dir) = app.internal_data_path() {
        std::env::set_var("HOME", &dir);
        std::env::set_var("XDG_DATA_HOME", dir.join("data"));
        std::env::set_var("XDG_CACHE_HOME", dir.join("cache"));
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var("TMPDIR", dir.join("tmp"));
        let _ = std::fs::create_dir_all(dir.join("tmp"));
    }
    // Frame times are written to this file if someone put it there, see `docs/android.md`.
    if let Some(trace) = app.external_data_path().map(|dir| dir.join("trace.txt")).filter(|file| file.is_file()) {
        std::env::set_var("RUST_GLASS_TRACE", trace);
    }
    // Drawing goes before the work in the background, as in any other app.
    // SAFETY: only changes the priority of this thread.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -8) };
    let config = app.config();
    if let (Some(language), country) = (config.language(), config.country().unwrap_or_default()) {
        std::env::set_var("LANG", format!("{language}_{country}.UTF-8"));
    }
    rust_glass::android::start(app, |request| {
        ask(match request {
            Request::Keyboard(on) => json!({ "keyboard": on }),
            Request::Copy(text) => json!({ "copy": text }),
            Request::Paste => json!({ "paste": true }),
            Request::Open(url) => json!({ "open": url }),
            Request::Leave => json!({ "leave": true }),
            Request::MediaKey(key) => return headset::pressed(key, headset_does),
        })
    });
    main()
}

/// The music goes on without an interface.
static ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SLEEP: Mutex<Option<std::time::Instant>> = Mutex::new(None);
/// Paused for this long, nothing is left to go on for.
const LEFT_PAUSED: Duration = Duration::from_secs(10 * 60);
/// What plays, for the app that takes over from this one.
const HANDOFF: &str = "handoff.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct Handoff {
    at: u64,
    label: String,
    uri: String,
    tracks: Vec<Track>,
    position_ms: u64,
}

/// Remembers when to stop, should the interface be gone by then.
pub fn sleep_at(at: Option<std::time::Instant>) {
    *SLEEP.lock().unwrap() = at
}

/// Keeps the notification right while there is no interface that does.
fn go_on() {
    let Some(player) = PLAYER.lock().unwrap().clone() else { return };
    if ALONE.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        let mut media = Media { direction: Default::default(), shown: None, liked: false, stops: false };
        let mut played = std::time::Instant::now();
        while played.elapsed() < LEFT_PAUSED {
            let a = player.snapshot();
            if a.is_playing() || a.audio_loading {
                played = std::time::Instant::now()
            }
            if SLEEP.lock().unwrap().take_if(|at| *at <= std::time::Instant::now()).is_some() {
                player.send(PlayerCommand::SetPaused(true))
            }
            let _ = media.sync(&a);
            std::thread::sleep(Duration::from_millis(500))
        }
        ask(json!({ "quit": true }))
    });
}

/// Writes down what plays, before the app starts anew.
fn hand_over() -> Option<()> {
    let player = PLAYER.lock().unwrap().clone()?;
    let a = player.snapshot();
    let playing = a.is_playing() || a.audio_loading;
    player.send(PlayerCommand::SetPaused(true));
    let song = a.now_playing.clone().filter(|t| playing && t.narration.is_none())?;
    let next = a.upcoming.iter().map(|u| u.track.clone()).filter(|t| t.narration.is_none()).take(300);
    let handoff = Handoff { at: session::now_ms(), label: a.context_label.clone(), uri: a.context_uri.clone(), tracks: std::iter::once(song).chain(next).collect(), position_ms: a.position_ms };
    std::fs::write(mystify_core::user_data::data_dir().join(HANDOFF), serde_json::to_vec(&handoff).ok()?).ok()
}

/// What played when this app was started in place of one without an interface.
pub fn taken_over() -> Option<PlayerCommand> {
    let file = mystify_core::user_data::data_dir().join(HANDOFF);
    let handoff: Handoff = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    let _ = std::fs::remove_file(file);
    (session::now_ms().saturating_sub(handoff.at) < 60_000).then_some(PlayerCommand::Transfer {
        label: handoff.label,
        uri: handoff.uri,
        tracks: handoff.tracks,
        index: 0,
        position_ms: handoff.position_ms,
        paused: false,
    })
}

/// Turns the screen on its side, or lets it be as the phone is held.
pub fn rotate(side: bool) {
    ask(json!({ "rotate": side }))
}

/// Whether the app takes the whole screen, without the bars of Android, whether it has to stay on, and whether anyone looks at how the phone is tilted.
pub fn needs(whole: bool, awake: bool, tilt: bool) {
    static LAST: Mutex<Option<(bool, bool, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if *last != Some((whole, awake, tilt)) {
        *last = Some((whole, awake, tilt));
        ask(json!({ "needs": { "whole": whole, "awake": awake, "tilt": tilt } }))
    }
}

/// Play was pressed on the home screen before there was a player.
static RESUME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn resumes() -> bool {
    RESUME.swap(false, Relaxed)
}

/// Sends it to the device that plays.
fn control(cmd: PlayerCommand) -> Option<()> {
    if !connect::control_away(&cmd) {
        PLAYER.lock().unwrap().as_ref()?.send(cmd)
    }
    Some(())
}

/// What the button on headphones asks for.
fn headset_does(does: headset::Does) {
    use headset::Does;
    let paused = match does {
        Does::Next => return drop(control(PlayerCommand::Next)),
        Does::Previous => return drop(control(PlayerCommand::Previous)),
        Does::Play => false,
        Does::Pause => true,
        Does::Toggle => connect::away_plays().unwrap_or_else(|| {
            PLAYER.lock().unwrap().as_ref().is_some_and(|p| {
                let a = p.snapshot();
                a.is_playing() || a.audio_loading
            })
        }),
    };
    control(PlayerCommand::SetPaused(paused));
}

static JOBS: Mutex<Option<Jobs>> = Mutex::new(None);

/// Shows the library in a car. Call it as often as you like.
pub fn shelf(jobs: &Jobs, items: &[LibraryItem]) {
    static LAST: Mutex<(usize, usize)> = Mutex::new((0, 0));
    let mut last = LAST.lock().unwrap();
    let now = (items.as_ptr() as usize, items.len());
    if *last == now || items.is_empty() {
        return;
    }
    *last = now;
    *JOBS.lock().unwrap() = Some(jobs.clone());
    let group = |id: &str, name: &str, fits: &dyn Fn(&LibraryItem) -> bool| {
        let items: Vec<Value> = items.iter().filter(|i| fits(i)).take(120).map(|i| {
            let art = i.art.pick_ref(300).unwrap_or("");
            json!({ "uri": i.uri, "name": i.name, "by": i18n::label(&i.subtitle), "art": art })
        }).collect();
        json!({ "id": id, "name": name, "items": items })
    };
    let starts = |i: &LibraryItem, with: &str| i.uri.starts_with(with);
    ask(json!({ "shelf": {
        "closed": tr("Open Mystify on your phone"),
        "groups": [
            group("lists", tr("Playlists"), &|i| starts(i, "spotify:playlist:") || i.uri == crate::model::LIKED),
            group("albums", tr("Albums"), &|i| starts(i, "spotify:album:")),
            group("artists", tr("Artists"), &|i| starts(i, "spotify:artist:")),
        ],
    }}))
}

/// Plays what was chosen or asked for in the car. There may be nobody who draws a page meanwhile.
fn play_from_car(route: Route) -> Option<()> {
    let jobs = JOBS.lock().unwrap().clone()?;
    let player = PLAYER.lock().unwrap().clone()?;
    std::thread::spawn(move || {
        let found = crate::block_on(async { tokio::time::timeout(Duration::from_secs(30), jobs.fetch(&route)).await });
        let Ok(Ok(page)) = found else { return };
        if let Some((label, uri, tracks)) = page.playback() {
            let tracks: Vec<Track> = tracks.iter().filter(|t| t.is_playable()).cloned().collect();
            if !tracks.is_empty() {
                player.play_context(label.into(), uri.into(), tracks, 0)
            }
        }
    });
    Some(())
}

/// Whether the heart in the notification was pressed since the last call.
pub fn like_pressed() -> bool {
    LIKED.swap(false, Relaxed)
}
static LIKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the activity says.
fn told(message: &Value) -> Option<()> {
    let send = rust_glass::android::send;
    let (kind, value) = message.as_object()?.iter().next()?;
    match kind.as_str() {
        "insets" => {
            let px = |n: usize| value.get(n).and_then(Value::as_u64).unwrap_or(0) as u32;
            phone::set_insets([px(0), px(1), px(2), px(3), px(4)]);
            send(Input::Focus(true))
        }
        "text" => send(Input::Text(value.as_str()?.into())),
        "draft" => {
            let text = value.as_str()?;
            send(Input::Preedit(text.into(), (!text.is_empty()).then_some((text.len(), text.len()))))
        }
        "pasted" => send(Input::Paste(value.as_str()?.into())),
        "key" => send(Input::Key(match value.as_str()? {
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "enter" => Key::Enter,
            "left" => Key::Left,
            "right" => Key::Right,
            _ => return None,
        })),
        "control" => match value.as_str()? {
            "play" => control(PlayerCommand::SetPaused(false))?,
            "pause" => control(PlayerCommand::SetPaused(true))?,
            "next" => control(PlayerCommand::Next)?,
            "previous" => control(PlayerCommand::Previous)?,
            "like" => {
                LIKED.store(true, Relaxed);
                tray::wake()
            }
            // Something else on this phone wants to be heard. That is no reason to stop another device.
            "hush" if connect::away_plays().is_none() => control(PlayerCommand::SetPaused(true))?,
            _ => return None,
        },
        "headset" => headset::pressed(value.as_u64()? as u32, headset_does),
        "seek" => control(PlayerCommand::SeekMs(value.as_u64()?))?,
        // The keys on the side of the phone, while another device plays.
        "volume" => control(PlayerCommand::SetVolume(value.as_u64()? as f32 / 100.))?,
        "network" => mystify_core::spclient::set_metered(value.as_str()? == "metered"),
        "play_uri" => play_from_car(Route::item(value.as_str()?))?,
        "play_search" => play_from_car(Route::Search(value.as_str()?.into()))?,
        "saving" => {
            phone::set_saving(value.as_bool()?);
            tray::wake()
        }
        "end" => {
            let goes_on = value.as_bool()?;
            if goes_on {
                go_on()
            }
            rust_glass::android::end(goes_on)
        }
        "hand_over" => hand_over()?,
        "resume" => {
            RESUME.store(true, Relaxed);
            tray::wake()
        }
        "music" => drop(MUSIC.lock().unwrap().take()?.send(value.as_bool()?)),
        "install_failed" => {
            *REFUSED.lock().unwrap() = Some(value.as_str()?.into());
            tray::wake()
        }
        _ => return None,
    }
    Some(())
}

/// The controls in the notifications and on the lock screen.
pub struct Media {
    pub direction: Arc<std::sync::atomic::AtomicI8>,
    shown: Option<Shown>,
    /// Whether the song is in the Liked Songs, and whether closing the app ends the music.
    pub liked: bool,
    pub stops: bool,
}

#[derive(PartialEq)]
struct Shown {
    song: String,
    playing: bool,
    /// When the song would have begun, had it played without a pause.
    began: i64,
    liked: bool,
    stops: bool,
    /// The volume of the other device that plays, in percent.
    away: Option<u32>,
}

impl Media {
    pub fn start(_: &Window, player: &Player) -> Option<Self> {
        *PLAYER.lock().unwrap() = Some(player.clone());
        Some(Self { direction: Default::default(), shown: None, liked: false, stops: false })
    }

    pub fn sync(&mut self, a: &PlayerState) -> Result<(), ()> {
        let Some(song) = &a.now_playing else { return Ok(()) };
        let playing = a.is_playing() || a.audio_loading;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let next = Shown { song: song.uri.clone(), playing, began: if playing { now - a.position_ms as i64 } else { a.position_ms as i64 },
            liked: self.liked,
            stops: self.stops,
            away: connect::away_plays().map(|_| (a.volume * 100.).round() as u32),
        };
        // Android counts on by itself, so only a jump is news.
        if self.shown.as_ref().is_some_and(|s| s.song == next.song && s.playing == next.playing && s.liked == next.liked && s.stops == next.stops && s.away == next.away && (s.began - next.began).abs() < 1500) {
            return Ok(());
        }
        let art = song.art.sources.iter().max_by_key(|s| s.width.unwrap_or(0)).map_or("", |s| s.url.as_str());
        ask(json!({ "song": {
            "title": song.title,
            "artist": song.artist_names,
            "album": song.album.as_ref().map_or("", |a| a.name.as_str()),
            "art": art,
            "duration": a.duration_ms,
            "position": a.position_ms,
            "playing": playing,
            "liked": self.liked,
            "stops": self.stops,
            "away": next.away,
            "like": tr(if self.liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }),
        }}));
        self.shown = Some(next);
        Ok(())
    }
}

unsafe fn text_of(env: *mut JNIEnv, s: jstring) -> String {
    let f = &(**env).v1_1;
    let chars = (f.GetStringChars)(env, s, std::ptr::null_mut());
    if chars.is_null() {
        return String::new();
    }
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(chars, (f.GetStringLength)(env, s) as usize));
    (f.ReleaseStringChars)(env, s, chars);
    text
}

#[no_mangle]
extern "system" fn Java_vip_nyxz_mystify_Bridge_tell(env: *mut JNIEnv, _: jclass, message: jstring) {
    let text = unsafe { text_of(env, message) };
    if let Ok(message) = serde_json::from_str(&text) {
        told(&message);
    }
}

#[no_mangle]
extern "system" fn Java_vip_nyxz_mystify_Bridge_next(env: *mut JNIEnv, _: jclass) -> jstring {
    let Ok(text) = queue().lock().unwrap().recv() else { return std::ptr::null_mut() };
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { ((**env).v1_1.NewString)(env, text.as_ptr(), text.len() as i32) }
}


#[no_mangle]
extern "system" fn Java_vip_nyxz_mystify_Bridge_tilt(_: *mut JNIEnv, _: jclass, x: f32, y: f32) {
    phone::set_tilt(x, y)
}
