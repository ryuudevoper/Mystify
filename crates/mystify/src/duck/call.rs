//! Follows the voice call of the Discord app on this computer, through the pipe it offers.
use super::{hearing::Hearing, Ducker, Preferences};
use mystify_core::discord;
use mystify_player::{Player, PlayerCommand};
use serde_json::{json, Value};
use std::{
    os::windows::io::AsRawHandle,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::{mpsc, watch, Notify},
};
use windows::Win32::{Foundation::HANDLE, System::Pipes::GetNamedPipeServerProcessId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    /// The Discord app is not open.
    Closed,
    /// It was never allowed, or not any more.
    Unlinked,
    /// Discord shows its question.
    Asking,
    Refused,
    Linked,
    InCall,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Someone {
    pub id: String,
    pub name: String,
    pub talks: bool,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub status: Status,
    pub people: Vec<Someone>,
    /// Windows can not listen to Discord alone, so noise counts as well.
    pub deaf: bool,
}

pub struct Call {
    prefs: watch::Sender<Preferences>,
    link: Arc<Notify>,
    view: Arc<Mutex<View>>,
    task: tokio::task::JoinHandle<()>,
}

impl Call {
    pub fn follow(prefs: Preferences, player: Player) -> Self {
        let (tx, rx) = watch::channel(prefs);
        let (link, view) = (Arc::new(Notify::new()), Arc::new(Mutex::new(View::default())));
        let task = tokio::spawn(run(rx, link.clone(), view.clone(), player));
        Self { prefs: tx, link, view, task }
    }
    /// A call that is only shown, for pictures of the settings.
    #[cfg(all(test, feature = "lab"))]
    pub fn pretend(view: View) -> Self {
        Self { prefs: watch::channel(Preferences::default()).0, link: Arc::default(), view: Arc::new(Mutex::new(view)), task: tokio::spawn(async {}) }
    }
    pub fn set(&self, prefs: &Preferences) {
        self.prefs.send_if_modified(|now| {
            let changed = now != prefs;
            if changed {
                *now = prefs.clone();
            }
            changed
        });
    }
    /// Asks for the permission. Discord shows the question.
    pub fn link(&self) {
        self.link.notify_one()
    }
    pub fn view(&self) -> View {
        lock(&self.view).clone()
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.task.abort()
    }
}

fn lock(view: &Mutex<View>) -> MutexGuard<'_, View> {
    view.lock().unwrap_or_else(|e| e.into_inner())
}

async fn run(mut prefs: watch::Receiver<Preferences>, link: Arc<Notify>, view: Arc<Mutex<View>>, player: Player) {
    loop {
        *lock(&view) = View::default();
        if prefs.wait_for(|p| p.on).await.is_err() {
            return;
        }
        if let Some(pipe) = pipe() {
            let mut session = Session::new(pipe, prefs.clone(), link.clone(), view.clone(), player.clone());
            let ended = session.follow().await;
            player.send(PlayerCommand::SetDuckGain(1.));
            if let Err(e) = ended {
                crate::crash::record_error("discord", &e);
            }
        }
        if prefs.borrow().on {
            let refused = lock(&view).status == Status::Refused;
            *lock(&view) = View { status: if refused { Status::Refused } else { Status::Closed }, ..Default::default() };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(if refused { 3600 } else { 8 })) => (),
                _ = prefs.changed() => (),
                _ = link.notified() => link.notify_one(),
            }
        }
    }
}

fn pipe() -> Option<NamedPipeClient> {
    (0..10).find_map(|n| ClientOptions::new().open(format!(r"\\.\pipe\discord-ipc-{n}")).ok())
}

struct Session {
    write: WriteHalf<NamedPipeClient>,
    read: mpsc::Receiver<Value>,
    prefs: watch::Receiver<Preferences>,
    link: Arc<Notify>,
    view: Arc<Mutex<View>>,
    player: Player,
    process: u32,
    nonce: u64,
    me: String,
    channel: Option<String>,
    hearing: Option<Hearing>,
    ducker: Ducker,
    gain: f32,
}

/// What a message of a call means here.
#[derive(Debug, PartialEq)]
enum News {
    Channel(Option<String>),
    Here(Someone),
    Gone(String),
    Opened(String),
    Closed(String),
    Nothing,
}

fn news(m: &Value) -> News {
    let d = &m["data"];
    let user = || d["user_id"].as_str().map(str::to_owned);
    match m["evt"].as_str() {
        Some("VOICE_CHANNEL_SELECT") => News::Channel(d["channel_id"].as_str().map(str::to_owned)),
        Some("VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE") => someone(d).map_or(News::Nothing, News::Here),
        Some("VOICE_STATE_DELETE") => d["user"]["id"].as_str().map_or(News::Nothing, |id| News::Gone(id.into())),
        Some("SPEAKING_START") => user().map_or(News::Nothing, News::Opened),
        Some("SPEAKING_STOP") => user().map_or(News::Nothing, News::Closed),
        _ => News::Nothing,
    }
}

/// Somebody in the call. Bots play music, they do not talk.
fn someone(state: &Value) -> Option<Someone> {
    let u = &state["user"];
    if u["bot"].as_bool() == Some(true) {
        return None;
    }
    let name = [&state["nick"], &u["global_name"], &u["username"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty())?;
    Some(Someone { id: u["id"].as_str()?.into(), name: name.into(), talks: false })
}

impl Session {
    fn new(pipe: NamedPipeClient, prefs: watch::Receiver<Preferences>, link: Arc<Notify>, view: Arc<Mutex<View>>, player: Player) -> Self {
        let mut process = 0;
        let _ = unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut process) };
        let (read, write) = tokio::io::split(pipe);
        let (tx, rx) = mpsc::channel(64);
        // Ends with the pipe, or when nobody takes what it reads.
        tokio::spawn(receive(read, tx));
        Self {
            write, read: rx, prefs, link, view, player, process, nonce: 0, me: String::new(), channel: None, hearing: None,
            ducker: Ducker::default(), gain: 1.,
        }
    }

    async fn send(&mut self, op: u32, message: &Value) -> Result<(), String> {
        let text = message.to_string();
        let mut frame = Vec::with_capacity(8 + text.len());
        frame.extend_from_slice(&op.to_le_bytes());
        frame.extend_from_slice(&(text.len() as u32).to_le_bytes());
        frame.extend_from_slice(text.as_bytes());
        self.write.write_all(&frame).await.map_err(|e| e.to_string())
    }

    async fn command(&mut self, cmd: &str, evt: Option<&str>, args: Value) -> Result<String, String> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let mut m = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(evt) = evt {
            m["evt"] = evt.into();
        }
        self.send(1, &m).await?;
        Ok(nonce)
    }

    /// Sends a command and waits for its answer. `Err` in the inner result is a refusal.
    async fn ask(&mut self, cmd: &str, args: Value, wait: Duration) -> Result<Result<Value, String>, String> {
        let nonce = self.command(cmd, None, args).await?;
        let answer = async {
            loop {
                let mut m = self.read.recv().await.ok_or("Discord closed the connection")?;
                if m["nonce"].as_str() == Some(&nonce) {
                    let data = m["data"].take();
                    let refused = m["evt"].as_str() == Some("ERROR");
                    return Ok::<_, String>(if refused { Err(format!("{cmd}: {} {}", data["code"], data["message"].as_str().unwrap_or_default())) } else { Ok(data) });
                }
            }
        };
        tokio::time::timeout(wait, answer).await.map_err(|_| format!("{cmd}: no answer"))?
    }

    fn set(&self, status: Status) {
        lock(&self.view).status = status;
        crate::tray::wake();
    }

    async fn follow(&mut self) -> Result<(), String> {
        self.send(0, &json!({ "v": 1, "client_id": discord::APP })).await?;
        let ready = tokio::time::timeout(Duration::from_secs(10), self.read.recv()).await.ok().flatten().ok_or("Discord did not answer")?;
        if ready["evt"].as_str() != Some("READY") {
            return Err(format!("not ready: {} {}", ready["code"], ready["message"].as_str().unwrap_or_default()));
        }
        loop {
            let permission = match discord::permission().await? {
                Some(p) => p,
                None => match self.permit().await? {
                    Some(p) => p,
                    None => return Ok(()),
                },
            };
            match self.ask("AUTHENTICATE", json!({ "access_token": permission.access_token }), Duration::from_secs(15)).await? {
                Ok(me) => {
                    self.me = me["user"]["id"].as_str().unwrap_or_default().into();
                    break;
                }
                Err(e) => {
                    crate::crash::record_error("discord", &e);
                    discord::forget();
                }
            }
        }
        self.set(Status::Linked);
        self.command("SUBSCRIBE", Some("VOICE_CHANNEL_SELECT"), json!({})).await?;
        self.enter().await?;
        self.stay().await
    }

    /// Waits until the listener wants it, then lets Discord ask them.
    async fn permit(&mut self) -> Result<Option<discord::Permission>, String> {
        self.set(Status::Unlinked);
        loop {
            tokio::select! {
                _ = self.link.notified() => break,
                changed = self.prefs.changed() => if changed.is_err() || !self.prefs.borrow().on { return Ok(None) },
                m = self.read.recv() => if m.is_none() { return Err("Discord closed the connection".into()) },
            }
        }
        self.set(Status::Asking);
        let (verifier, challenge) = discord::proof().ok_or("no random numbers")?;
        let args = json!({ "client_id": discord::APP, "scopes": discord::SCOPES, "code_challenge": challenge, "code_challenge_method": "S256" });
        let permission = match self.ask("AUTHORIZE", args, Duration::from_secs(300)).await? {
            Ok(data) => discord::agreed(data["code"].as_str().unwrap_or_default(), &verifier).await,
            Err(e) => Err(e),
        };
        permission.map(Some).inspect_err(|_| self.set(Status::Refused))
    }

    /// Looks at the call the listener is in now.
    async fn enter(&mut self) -> Result<(), String> {
        self.leave().await?;
        let found = self.ask("GET_SELECTED_VOICE_CHANNEL", json!({}), Duration::from_secs(10)).await?;
        let channel = match found {
            Ok(c) => c,
            Err(e) => {
                self.set(Status::Refused);
                return Err(e);
            }
        };
        let Some(id) = channel["id"].as_str() else { return Ok(()) };
        for evt in EVENTS {
            self.command("SUBSCRIBE", Some(evt), json!({ "channel_id": id })).await?;
        }
        self.channel = Some(id.into());
        let people = channel["voice_states"].as_array().into_iter().flatten().filter_map(someone).filter(|s| s.id != self.me).collect();
        let process = self.process;
        self.hearing = tokio::task::spawn_blocking(move || Hearing::of(process)).await.ok().flatten();
        *lock(&self.view) = View { status: Status::InCall, people, deaf: self.hearing.is_none() };
        crate::tray::wake();
        Ok(())
    }

    async fn leave(&mut self) -> Result<(), String> {
        self.hearing = None;
        self.ducker.left();
        if let Some(id) = self.channel.take() {
            for evt in EVENTS {
                self.command("UNSUBSCRIBE", Some(evt), json!({ "channel_id": id })).await?;
            }
        }
        *lock(&self.view) = View { status: Status::Linked, ..Default::default() };
        crate::tray::wake();
        Ok(())
    }

    async fn stay(&mut self) -> Result<(), String> {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let busy = self.channel.is_some() || self.gain < 1.;
            tokio::select! {
                m = self.read.recv() => {
                    let m = m.ok_or("Discord closed the connection")?;
                    match news(&m) {
                        News::Channel(id) => if id != self.channel { self.enter().await? },
                        News::Here(s) if s.id != self.me => {
                            let mut v = lock(&self.view);
                            match v.people.iter_mut().find(|p| p.id == s.id) {
                                Some(p) => p.name = s.name,
                                None => v.people.push(s),
                            }
                        }
                        News::Gone(id) => {
                            self.ducker.closed(&id);
                            lock(&self.view).people.retain(|p| p.id != id);
                        }
                        // Bots and the listener are not in the list.
                        News::Opened(id) => if lock(&self.view).people.iter().any(|p| p.id == id) { self.ducker.opened(&id) },
                        News::Closed(id) => self.ducker.closed(&id),
                        _ => (),
                    }
                }
                changed = self.prefs.changed() => if changed.is_err() || !self.prefs.borrow().on { return Ok(()) },
                _ = tick.tick(), if busy => self.beat(),
            }
        }
    }

    fn beat(&mut self) {
        let now = Instant::now();
        let voice = self.channel.is_some() && self.hearing.as_ref().is_none_or(Hearing::voice);
        let gain = self.ducker.tick(&self.prefs.borrow(), voice, now);
        if gain != self.gain {
            self.gain = gain;
            self.player.send(PlayerCommand::SetDuckGain(gain));
        }
        let mut v = lock(&self.view);
        let mut changed = false;
        for p in &mut v.people {
            let talks = self.ducker.talks(&p.id, now);
            changed |= std::mem::replace(&mut p.talks, talks) != talks;
        }
        drop(v);
        if changed {
            crate::tray::wake()
        }
    }
}

const EVENTS: [&str; 5] = ["VOICE_STATE_CREATE", "VOICE_STATE_UPDATE", "VOICE_STATE_DELETE", "SPEAKING_START", "SPEAKING_STOP"];

async fn receive(mut read: ReadHalf<NamedPipeClient>, tx: mpsc::Sender<Value>) {
    loop {
        let (Ok(op), Ok(len)) = (read.read_u32_le().await, read.read_u32_le().await) else { return };
        if len > 4 << 20 {
            return;
        }
        let mut text = vec![0; len as usize];
        if read.read_exact(&mut text).await.is_err() {
            return;
        }
        let Ok(message) = serde_json::from_slice(&text) else { continue };
        // 2 says goodbye and why.
        if tx.send(message).await.is_err() || op == 2 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_understood() {
        let m = |evt: &str, data: Value| json!({ "cmd": "DISPATCH", "evt": evt, "data": data });
        assert_eq!(news(&m("VOICE_CHANNEL_SELECT", json!({ "channel_id": "5", "guild_id": null }))), News::Channel(Some("5".into())));
        assert_eq!(news(&m("VOICE_CHANNEL_SELECT", json!({ "channel_id": null }))), News::Channel(None));
        assert_eq!(news(&m("SPEAKING_START", json!({ "user_id": "7" }))), News::Opened("7".into()));
        assert_eq!(news(&m("SPEAKING_STOP", json!({ "user_id": "7" }))), News::Closed("7".into()));
        let ana = json!({ "nick": "Ana", "user": { "id": "7", "username": "ana_1", "bot": false } });
        assert_eq!(news(&m("VOICE_STATE_CREATE", ana)), News::Here(Someone { id: "7".into(), name: "Ana".into(), talks: false }));
        let bot = json!({ "nick": "Music", "user": { "id": "8", "username": "music", "bot": true } });
        assert_eq!(news(&m("VOICE_STATE_UPDATE", bot.clone())), News::Nothing);
        assert_eq!(news(&m("VOICE_STATE_DELETE", bot)), News::Gone("8".into()));
        assert_eq!(news(&json!({ "cmd": "SUBSCRIBE", "data": { "evt": "SPEAKING_START" }, "evt": null })), News::Nothing);
    }
}
