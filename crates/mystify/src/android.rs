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
use std::sync::{mpsc, Mutex, OnceLock};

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
        })
    });
    main()
}

/// What the activity says.
fn told(message: &Value) -> Option<()> {
    let send = rust_glass::android::send;
    let (kind, value) = message.as_object()?.iter().next()?;
    match kind.as_str() {
        "insets" => {
            let px = |n: usize| value.get(n).and_then(Value::as_u64).unwrap_or(0) as u32;
            phone::set_insets(px(0), px(1), px(2));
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
        "control" => {
            let player = PLAYER.lock().unwrap();
            player.as_ref()?.send(match value.as_str()? {
                "play" => PlayerCommand::SetPaused(false),
                "pause" => PlayerCommand::SetPaused(true),
                "next" => PlayerCommand::Next,
                "previous" => PlayerCommand::Previous,
                _ => return None,
            })
        }
        "seek" => PLAYER.lock().unwrap().as_ref()?.send(PlayerCommand::SeekMs(value.as_u64()?)),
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
}

#[derive(PartialEq)]
struct Shown {
    song: String,
    playing: bool,
    /// When the song would have begun, had it played without a pause.
    began: i64,
}

impl Media {
    pub fn start(_: &Window, player: &Player) -> Option<Self> {
        *PLAYER.lock().unwrap() = Some(player.clone());
        Some(Self { direction: Default::default(), shown: None })
    }

    pub fn sync(&mut self, a: &PlayerState) -> Result<(), ()> {
        let Some(song) = &a.now_playing else { return Ok(()) };
        let playing = a.is_playing() || a.audio_loading;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let next = Shown { song: song.uri.clone(), playing, began: if playing { now - a.position_ms as i64 } else { a.position_ms as i64 } };
        // Android counts on by itself, so only a jump is news.
        if self.shown.as_ref().is_some_and(|s| s.song == next.song && s.playing == next.playing && (s.began - next.began).abs() < 1500) {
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
