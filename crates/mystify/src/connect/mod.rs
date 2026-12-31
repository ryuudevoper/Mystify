//! Same-account Spotify Connect receiver. No LAN listener or pairing credentials.
mod ab_repeat;
pub(crate) use ab_repeat::{AbKey, RemoteAbRepeat};
mod commands;
mod event_sender;
pub use event_sender::History;
mod state;
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
include!(concat!(env!("OUT_DIR"), "/connect/mod.rs"));
use protobuf::{Message, MessageField};
use session::now_ms;
use serde_json::{json, Value};
use std::future::Future;
use std::io::Read;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::{
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        http::HeaderValue,
        protocol::Role,
        Message as Frame,
    },
    WebSocketStream,
};
use uuid::Uuid;
use wire::*;

/// The time at Spotify, and when it was that here. Clocks of two devices can differ by many
/// seconds, and the position of a song is told with the time it was measured at.
static SERVER_TIME: std::sync::Mutex<Option<(i64, Instant)>> = std::sync::Mutex::new(None);

fn note_server_time(ms: i64) {
    if ms <= 0 {
        return;
    }
    let mut known = SERVER_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // It is on its way for a while, so the latest time is the closest one.
    if known.is_none_or(|(then, at)| ms > then + at.elapsed().as_millis() as i64) {
        *known = Some((ms, Instant::now()))
    }
}

/// The `Date` of an answer in milliseconds, such as `Tue, 29 Dec 2026 10:41:47 GMT`.
fn http_date(text: &str) -> Option<i64> {
    let mut rest = text.split_once(", ")?.1.split(' ');
    let day = rest.next()?.parse::<i64>().ok()?;
    let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(rest.next()?)? as i64 / 3 + 1;
    let year = rest.next()?.parse::<i64>().ok()?;
    let mut clock = rest.next()?.split(':').map(|n| n.parse::<i64>().ok());
    let (h, m, s) = (clock.next()??, clock.next()??, clock.next()??);
    // Days since 1970, with years that begin in March.
    let (y, m0) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m0 + 2) / 5 + day - 1 - 719_468;
    Some((days * 86400 + h * 3600 + m * 60 + s) * 1000)
}

/// Milliseconds since 1970 as Spotify counts them, or by the clock of this device until that is known.
pub fn server_ms() -> u64 {
    let known = *SERVER_TIME.lock().unwrap_or_else(|e| e.into_inner());
    known.map_or_else(now_ms, |(then, at)| then as u64 + at.elapsed().as_millis() as u64)
}

const BASE: &str = "https://spclient.wg.spotify.com/connect-state/v1";
type Socket = WebSocketStream<reqwest::Upgraded>;
type Result<T> = std::result::Result<T, &'static str>;

// Only static labels and numbers. Transport errors may contain the access token.
fn diagnostic(event: &'static str, detail: u64) {
    if cfg!(debug_assertions) && !cfg!(test) {
        eprintln!("connect: {event} {detail}");
    }
}

pub(super) fn device_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let env = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default();
        let env = env.trim();
        if !env.is_empty() {
            return env.to_owned();
        }
        #[cfg(not(windows))]
        if let Ok(host) = std::fs::read_to_string("/etc/hostname") {
            let host = host.trim();
            if !host.is_empty() {
                return host.to_owned();
            }
        }
        "PC".to_owned()
    })
}

/// What this device is called where the devices are listed. To be translated.
pub fn this_device() -> &'static str {
    if phone::handheld() { "This phone" } else { "This computer" }
}

fn device(id: &str, volume: f32) -> DeviceInfo {
    DeviceInfo {
        name: device_name().into(),
        device_id: id.into(),
        device_type: if cfg!(target_os = "android") { DeviceType::SMARTPHONE } else { DeviceType::COMPUTER }.into(),
        device_software_version: mystify_core::client::SPOTIFY_DESKTOP_VERSION.into(),
        spirc_version: "3.2.6".into(),
        volume: (volume.clamp(0., 1.) * 65535.).round() as u32,
        can_play: true,
        is_private_session: false,
        client_id: "65b708073fc0480ea92a077233ca87bd".into(),
        brand: "spotify".into(),
        model: if cfg!(target_os = "android") { "Android" } else { "PC desktop" }.into(),
        license: "premium".into(),
        capabilities: MessageField::some(Capabilities {
            can_be_player: true,
            is_controllable: true,
            is_observable: true,
            volume_steps: 100,
            command_acks: true,
            needs_full_player_state: true,
            supports_playlist_v2: true,
            supports_transfer_command: true,
            supports_command_request: true,
            supports_set_options_command: true,
            supports_gzip_pushes: true,
            supports_ping_request: true,
            supported_types: vec!["audio/track".into(), "audio/episode".into()],
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DeviceKind {
    #[default]
    Unknown,
    Computer,
    Tablet,
    Phone,
    Speaker,
    Tv,
    Avr,
    Stb,
    AudioDongle,
    GameConsole,
    CastVideo,
    CastAudio,
    Automobile,
    Smartwatch,
    Chromebook,
    CarThing,
    Observer,
    HomeThing,
    Other,
}

impl DeviceKind {
    fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::Computer,
            2 => Self::Tablet,
            3 => Self::Phone,
            4 => Self::Speaker,
            5 => Self::Tv,
            6 => Self::Avr,
            7 => Self::Stb,
            8 => Self::AudioDongle,
            9 => Self::GameConsole,
            10 => Self::CastVideo,
            11 => Self::CastAudio,
            12 => Self::Automobile,
            13 => Self::Smartwatch,
            14 => Self::Chromebook,
            101 => Self::CarThing,
            102 => Self::Observer,
            103 => Self::HomeThing,
            100 => Self::Other,
            _ => Self::Unknown,
        }
    }
    fn from_web_type(kind: &str) -> Self {
        match kind.to_ascii_lowercase().as_str() {
            "computer" => Self::Computer,
            "tablet" => Self::Tablet,
            "smartphone" => Self::Phone,
            "speaker" => Self::Speaker,
            "tv" => Self::Tv,
            "avr" => Self::Avr,
            "stb" => Self::Stb,
            "audiodongle" => Self::AudioDongle,
            "gameconsole" => Self::GameConsole,
            "castvideo" => Self::CastVideo,
            "castaudio" => Self::CastAudio,
            "automobile" => Self::Automobile,
            "smartwatch" => Self::Smartwatch,
            "chromebook" => Self::Chromebook,
            "carthing" => Self::CarThing,
            "homething" => Self::HomeThing,
            _ => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Computer => "Computer",
            Self::Tablet => "Tablet",
            Self::Phone => "Phone",
            Self::Speaker => "Speaker",
            Self::Tv | Self::CastVideo => "TV",
            Self::Avr => "Receiver",
            Self::Stb => "Set-top box",
            Self::AudioDongle | Self::CastAudio => "Audio device",
            Self::GameConsole => "Game console",
            Self::Automobile | Self::CarThing => "Car",
            Self::Smartwatch => "Smartwatch",
            Self::Chromebook => "Chromebook",
            Self::Observer => "Observer",
            Self::HomeThing => "Smart home device",
            Self::Other | Self::Unknown => "Device",
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub volume_raw: u32,
    pub is_active: bool,
    pub is_self: bool,
    pub is_offline: bool,
    pub can_play: bool,
    pub can_be_controlled: bool,
    pub can_transfer: bool,
    pub disable_volume: bool,
    pub brand: String,
    pub model: String,
}

impl DeviceView {
    pub fn volume(&self) -> f32 {
        (self.volume_raw as f32 / 65535.).clamp(0., 1.)
    }
    pub fn subtitle(&self) -> String {
        if self.is_self {
            return tr(this_device()).into();
        }
        if self.is_offline {
            return tr("Offline").into();
        }
        let kind = self.kind.label();
        let hardware = [self.brand.trim(), self.model.trim()]
            .into_iter()
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("spotify"))
            .collect::<Vec<_>>()
            .join(" ");
        let label = tr(kind);
        if hardware.is_empty() || hardware.eq_ignore_ascii_case(kind) {
            label.into()
        } else {
            format!("{label} · {hardware}")
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct RemoteTrackView {
    pub uri: String,
    pub uid: String,
    pub provider: String,
    pub metadata: HashMap<String, String>,
    pub album_uri: String,
    pub artist_uri: String,
}
#[derive(Clone, Default, Copy, Debug)]
pub struct RemoteRestrictions {
    pub pause: bool,
    pub resume: bool,
    pub seek: bool,
    pub skip_prev: bool,
    pub skip_next: bool,
    pub remote_control: bool,
}
#[derive(Clone, Default, Debug)]
pub struct RemotePlayerView {
    pub context_uri: String,
    pub context_metadata: HashMap<String, String>,
    pub page_metadata: HashMap<String, String>,
    pub track: RemoteTrackView,
    pub next: Vec<RemoteTrackView>,
    pub index_track: u32,
    pub timestamp_ms: i64,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub playback_speed: f64,
    pub is_playing: bool,
    pub is_paused: bool,
    pub is_buffering: bool,
    pub playback_id: String,
    pub session_id: String,
    pub shuffle: bool,
    pub repeat_context: bool,
    pub repeat_track: bool,
    pub restrictions: RemoteRestrictions,
}

impl RemotePlayerView {
    pub fn is_active_playing(&self) -> bool {
        self.is_playing && !self.is_paused
    }
    pub fn position_at(&self, now_ms: u64) -> u64 {
        let mut pos = self.position_ms.max(0) as f64;
        if self.is_active_playing() && self.playback_speed > 0. {
            let elapsed = now_ms as i64 - self.timestamp_ms;
            if elapsed > 0 && elapsed < 86_400_000 {
                pos += elapsed as f64 * self.playback_speed;
            }
        }
        pos.clamp(0., self.duration_ms.max(0) as f64) as u64
    }
}
#[derive(Clone, Default, Debug)]
pub struct ClusterView {
    pub active_device_id: String,
    pub player: RemotePlayerView,
    pub devices: Vec<DeviceView>,
    pub changed_timestamp_ms: i64,
}

impl ClusterView {
    pub fn device(&self, id: &str) -> Option<&DeviceView> {
        self.devices.iter().find(|d| d.id == id)
    }
    pub fn active(&self) -> Option<&DeviceView> {
        self.device(&self.active_device_id)
    }
    pub fn active_is_remote(&self, local_id: &str) -> bool {
        !self.active_device_id.is_empty() && self.active_device_id != local_id
    }
}

#[derive(Clone, Debug, Default)]
pub struct ConnectState {
    pub local_id: String,
    pub connection_id: String,
    pub enabled: bool,
    pub connected: bool,
    pub status: String,
    pub cluster: Option<ClusterView>,
    pub revision: u64,
    pub error_seq: u64,
    pub error: Option<String>,
    /// When the connection broke off, or was tried anew after a long time.
    pub lost: Option<Instant>,
}

/// A connection that broke off comes back within this time, and what was asked for then still goes out.
const COMES_BACK: Duration = Duration::from_secs(20);

impl ConnectState {
    /// Whether other devices can be controlled, now or in a moment.
    pub fn reachable(&self) -> bool {
        self.connected || self.lost.is_some_and(|at| at.elapsed() < COMES_BACK)
    }
}

fn remote_track(t: &ProvidedTrack) -> RemoteTrackView {
    RemoteTrackView {
        uri: t.uri.clone(),
        uid: t.uid.clone(),
        provider: t.provider.clone(),
        metadata: t
            .metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        album_uri: t.album_uri.clone(),
        artist_uri: t.artist_uri.clone(),
    }
}

fn restrictions(r: &Restrictions) -> RemoteRestrictions {
    RemoteRestrictions {
        pause: !r.disallow_pausing_reasons.is_empty(),
        resume: !r.disallow_resuming_reasons.is_empty(),
        seek: !r.disallow_seeking_reasons.is_empty(),
        skip_prev: !r.disallow_skipping_prev_reasons.is_empty(),
        skip_next: !r.disallow_skipping_next_reasons.is_empty(),
        remote_control: !r.disallow_remote_control_reasons.is_empty(),
    }
}

fn remote_player(p: &RemoteState) -> RemotePlayerView {
    let opts = &p.options;
    RemotePlayerView {
        context_uri: p.context_uri.clone(),
        context_metadata: p
            .context_metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        page_metadata: p
            .page_metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        track: remote_track(&p.track),
        next: p.next_tracks.iter().map(remote_track).collect(),
        index_track: p.index.track,
        timestamp_ms: p.timestamp,
        position_ms: p.position_as_of_timestamp,
        duration_ms: p.duration,
        playback_speed: if p.playback_speed <= 0. {
            1.
        } else {
            p.playback_speed
        },
        is_playing: p.is_playing,
        is_paused: p.is_paused,
        is_buffering: p.is_buffering,
        playback_id: p.playback_id.clone(),
        session_id: p.session_id.clone(),
        shuffle: opts.shuffling_context,
        repeat_context: opts.repeating_context,
        repeat_track: opts.repeating_track,
        restrictions: restrictions(&p.restrictions),
    }
}

fn device_view(id: &str, d: &DeviceInfo, active: &str, local_id: &str) -> DeviceView {
    let caps = &d.capabilities;
    let offline = d.is_offline;
    let controllable = caps.is_controllable && !offline && !caps.connect_disabled;
    DeviceView {
        id: id.into(),
        name: if d.name.is_empty() {
            tr("Device").into()
        } else {
            d.name.clone()
        },
        kind: DeviceKind::from_raw(d.device_type.enum_value_or_default() as i32),
        volume_raw: d.volume.min(65535),
        is_active: id == active,
        is_self: id == local_id,
        is_offline: offline,
        can_play: d.can_play,
        can_be_controlled: controllable,
        can_transfer: d.can_play
            && !offline
            && d.disallow_transfer_reasons.is_empty()
            && !caps.connect_disabled,
        disable_volume: caps.disable_volume,
        brand: d.brand.clone(),
        model: d.model.clone(),
    }
}

fn cluster_view(c: &Cluster, local_id: &str) -> ClusterView {
    let mut devices: Vec<DeviceView> = c
        .device
        .iter()
        .map(|(id, d)| device_view(id, d, &c.active_device_id, local_id))
        .collect();
    devices.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| a.is_offline.cmp(&b.is_offline))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    ClusterView {
        active_device_id: c.active_device_id.clone(),
        player: remote_player(&c.player_state),
        devices,
        changed_timestamp_ms: c.changed_timestamp_ms,
    }
}

fn parse_web_devices(v: &Value, active: &str, local_id: &str) -> Vec<DeviceView> {
    let Some(arr) = v.get("devices").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|d| {
            let id = d.get("id").and_then(Value::as_str)?.trim();
            if id.is_empty() {
                return None;
            }
            if d.get("is_private_session").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let name = d
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tr("Device"));
            let kind = d
                .get("type")
                .and_then(Value::as_str)
                .map(DeviceKind::from_web_type)
                .unwrap_or_default();
            let restricted = d
                .get("is_restricted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let supports_volume = d
                .get("supports_volume")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let volume_pct = d
                .get("volume_percent")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(100) as u32;
            let is_active = d.get("is_active").and_then(Value::as_bool).unwrap_or(false)
                || (!active.is_empty() && id == active);
            Some(DeviceView {
                id: id.into(),
                name: name.into(),
                kind,
                volume_raw: (volume_pct * 65535 + 50) / 100,
                is_active,
                is_self: id == local_id,
                is_offline: false,
                can_play: true,
                can_be_controlled: !restricted,
                can_transfer: !restricted,
                disable_volume: !supports_volume,
                brand: String::new(),
                model: String::new(),
            })
        })
        .collect()
}

fn merge_web_devices(view: &mut ClusterView, web: &[DeviceView], local_id: &str) {
    let mut added = false;
    for d in web {
        if d.id == local_id || view.devices.iter().any(|existing| existing.id == d.id) {
            continue;
        }
        let mut entry = d.clone();
        entry.is_active = (!view.active_device_id.is_empty() && entry.id == view.active_device_id)
            || (view.active_device_id.is_empty() && d.is_active);
        view.devices.push(entry);
        added = true;
    }
    if added {
        view.devices.sort_by(|a, b| {
            b.is_active
                .cmp(&a.is_active)
                .then_with(|| a.is_offline.cmp(&b.is_offline))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }
}

fn payload(value: &Value) -> Option<Vec<u8>> {
    const LIMIT: usize = 2 * 1024 * 1024;
    let encoded = value.as_str()?;
    if encoded.len() > LIMIT * 2 {
        return None;
    }
    let data = STANDARD.decode(encoded).ok()?;
    if !data.starts_with(&[0x1f, 0x8b]) {
        return (data.len() <= LIMIT).then_some(data);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&data[..])
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() <= LIMIT).then_some(out)
}

/// Opens a WebSocket through `http`, because tungstenite knows no proxies.
async fn dealer_socket(http: &reqwest::Client, url: reqwest::Url) -> Result<Socket> {
    let key = generate_key();
    // Never propagate transport errors: the handshake URL contains a bearer token.
    let response = http
        .get(url)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", &key)
        .header("User-Agent", mystify_core::client::SPOTIFY_USER_AGENT)
        .header("App-Platform", "Win32")
        .header("Spotify-App-Version", mystify_core::client::SPOTIFY_DESKTOP_VERSION)
        .send()
        .await
        .map_err(|_| "Dealer unavailable")?;
    let accept = response.headers().get("Sec-WebSocket-Accept");
    if response.status() != reqwest::StatusCode::SWITCHING_PROTOCOLS
        || accept.is_none_or(|a| a.as_bytes() != derive_accept_key(key.as_bytes()).as_bytes())
    {
        return Err("Dealer unavailable");
    }
    let upgraded = response.upgrade().await.map_err(|_| "Dealer unavailable")?;
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await)
}

async fn receive(socket: &mut Socket) -> Result<Value> {
    loop {
        match socket.next().await {
            Some(Ok(Frame::Text(text))) => {
                if let Ok(value) = serde_json::from_str(&text) {
                    return Ok(value);
                }
            }
            Some(Ok(Frame::Ping(_))) => socket.flush().await.map_err(|_| "Disconnected")?,
            Some(Ok(Frame::Pong(_))) => return Ok(json!({"type":"pong"})),
            Some(Ok(Frame::Close(frame))) => {
                diagnostic(
                    "Dealer close code",
                    frame.map_or(0, |f| u16::from(f.code) as u64),
                );
                return Err("Dealer closed connection");
            }
            Some(Ok(_)) => continue,
            _ => return Err("Disconnected"),
        }
    }
}

#[derive(Clone)]
struct Client {
    connection: String,
    id: String,
    session: AuthSession,
    http: reqwest::Client,
}

struct Link {
    socket: Socket,
    client: Client,
}

impl Link {
    async fn open(session: &AuthSession, id: &str) -> Result<Self> {
        let token = session.token().await.map_err(|_| "Sign in again")?;
        let mut url = reqwest::Url::parse("https://dealer.g2.spotify.com:443/").unwrap();
        url.query_pairs_mut().append_pair("access_token", &token);
        // No redirects: the next request would carry this URL as its referer.
        let http = mystify_core::proxy::client_builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "HTTP unavailable")?;
        let mut socket = dealer_socket(&http, url).await?;
        let hello = receive(&mut socket).await?;
        let connection = hello["headers"]["Spotify-Connection-Id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing connection ID")?;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("app-platform", HeaderValue::from_static("Win32"));
        let http = mystify_core::proxy::client_builder()
            .timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(headers)
            .user_agent(mystify_core::client::SPOTIFY_USER_AGENT)
            .build()
            .map_err(|_| "HTTP unavailable")?;
        Ok(Self {
            socket,
            client: Client {
                connection: connection.into(),
                id: id.into(),
                session: session.clone(),
                http,
            },
        })
    }

    // Not `async`: the future would hold the socket, which is not `Sync`, and could not be spawned.
    fn put<'a>(&'a self, state: &'a PutStateRequest) -> impl Future<Output = Result<Cluster>> + 'a {
        self.client.put(state)
    }

    fn cluster(&self) -> impl Future<Output = Result<Cluster>> + '_ {
        self.client.cluster()
    }

    async fn close(&mut self) -> Result<()> {
        let result = self
            .client
            .request(
                reqwest::Method::DELETE,
                &format!("devices/{}", self.client.id),
                vec![],
            )
            .await;
        let _ = self.socket.close(None).await;
        result.map(|_| ())
    }
}

impl Client {
    async fn request(&self, method: reqwest::Method, path: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let token = self.session.token().await.map_err(|_| "Sign in again")?;
        let kind = match method.as_str() {
            "PUT" if path.contains("/inactive") => "Inactive HTTP",
            "PUT" => "State HTTP",
            "DELETE" => "Delete HTTP",
            _ => "Cluster HTTP",
        };
        let resp = self
            .http
            .request(method, format!("{BASE}/{path}"))
            .bearer_auth(&token)
            .header("X-Spotify-Connection-Id", &self.connection)
            .header("Content-Type", "application/x-protobuf")
            .header("Accept", "application/x-protobuf")
            .header(reqwest::header::CONTENT_LENGTH, body.len())
            .body(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "State request timed out"
                } else {
                    "Connect unavailable"
                }
            })?;
        if let Some(ms) = resp.headers().get("date").and_then(|d| http_date(d.to_str().ok()?)) {
            note_server_time(ms)
        }
        if !resp.status().is_success() {
            diagnostic(kind, resp.status().as_u16() as u64);
        }
        match resp.status().as_u16() {
            200..=299 => resp
                .bytes()
                .await
                .map(|b| b.to_vec())
                .map_err(|_| "Incomplete response"),
            401 => {
                let _ = self.session.refresh_after_unauthorized(&token).await;
                Err("Refreshing session")
            }
            403 => Err("Connect access denied"),
            429 => Err("Rate limited"),
            _ => Err("Connect request failed"),
        }
    }

    async fn put(&self, state: &PutStateRequest) -> Result<Cluster> {
        let body = state.write_to_bytes().map_err(|_| "Invalid state")?;
        let data = self
            .request(reqwest::Method::PUT, &format!("devices/{}", self.id), body)
            .await?;
        Cluster::parse_from_bytes(&data).map_err(|_| "Invalid cluster")
    }

    async fn cluster(&self) -> Result<Cluster> {
        let data = self
            .request(
                reqwest::Method::GET,
                &format!("cluster?device_id={}", self.id),
                vec![],
            )
            .await?;
        Cluster::parse_from_bytes(&data).map_err(|_| "Invalid cluster")
    }

    /// Tries once more what surely had no effect: the session had to be renewed, or nothing was
    /// sent. With `again`, also what does no harm when it happens twice.
    async fn json_request(&self, method: reqwest::Method, path: &str, body: &Value, again: bool) -> Result<Vec<u8>> {
        match self.json_once(method.clone(), path, body).await {
            Err("Refreshing session" | "Not sent") => (),
            Err("Connect unavailable") if again => (),
            r => return r,
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.json_once(method, path, body).await.map_err(|e| if e == "Not sent" { "Connect unavailable" } else { e })
    }

    async fn json_once(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &Value,
    ) -> Result<Vec<u8>> {
        let token = self.session.token().await.map_err(|_| "Sign in again")?;
        let resp = self
            .http
            .request(method, format!("{BASE}/{path}"))
            .bearer_auth(&token)
            .header("X-Spotify-Connection-Id", &self.connection)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    "Not sent"
                } else if e.is_timeout() {
                    "Connect request timed out"
                } else {
                    "Connect unavailable"
                }
            })?;
        let status = resp.status().as_u16();
        if !(200..=299).contains(&status) {
            let kind = if path.contains("/transfer/") {
                "Transfer HTTP"
            } else if path.contains("/volume/") {
                "Volume HTTP"
            } else {
                "Command HTTP"
            };
            diagnostic(kind, status as u64);
        }
        match status {
            200..=299 => resp
                .bytes()
                .await
                .map(|b| b.to_vec())
                .map_err(|_| "Incomplete response"),
            400 => {
                let text = resp.text().await.unwrap_or_default();
                if text.contains("DEVICE_DOES_NOT_SUPPORT_COMMAND") {
                    Err("Volume is controlled on the device")
                } else {
                    Err("Connect request failed")
                }
            }
            401 => {
                let _ = self.session.refresh_after_unauthorized(&token).await;
                Err("Refreshing session")
            }
            403 => Err("Connect access denied"),
            429 => Err("Rate limited"),
            _ => Err("Connect request failed"),
        }
    }

    async fn send_command(&self, target: &str, cmd: &Value) -> Result<()> {
        let body = json!({
            "command": cmd,
            "connection_type": "CONNECT",
            "intent_id": Uuid::new_v4().to_string(),
        });
        self.json_request(
            reqwest::Method::POST,
            &format!("player/command/from/{}/to/{}", self.id, target),
            &body,
            !matches!(cmd["endpoint"].as_str(), Some("skip_next" | "skip_prev" | "add_to_queue" | "play_as_next_in_queue")),
        )
        .await
        .map(|_| ())
    }

    async fn web_devices(&self, active: &str) -> Result<Vec<DeviceView>> {
        let mut token = self.session.token().await.map_err(|_| "Sign in again")?;
        for attempt in 0..2 {
            let resp = self
                .http
                .get("https://api.spotify.com/v1/me/player/devices")
                .bearer_auth(&token)
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|_| "Connect unavailable")?;
            match resp.status().as_u16() {
                200..=299 => {
                    let body: Value = resp.json().await.map_err(|_| "Incomplete response")?;
                    return Ok(parse_web_devices(&body, active, &self.id));
                }
                401 if attempt == 0 => {
                    diagnostic("Web devices HTTP", 401);
                    let _ = self.session.refresh_after_unauthorized(&token).await;
                    token = self.session.token().await.map_err(|_| "Sign in again")?;
                }
                429 => {
                    diagnostic("Web devices HTTP", 429);
                    return Err("Rate limited");
                }
                403 | 404 => return Ok(Vec::new()),
                status => {
                    diagnostic("Web devices HTTP", status as u64);
                    return Ok(Vec::new());
                }
            }
        }
        Ok(Vec::new())
    }

    async fn web_transfer(&self, to: &str, paused: bool) -> Result<()> {
        let token = self.session.token().await.map_err(|_| "Sign in again")?;
        let resp = self
            .http
            .put("https://api.spotify.com/v1/me/player")
            .bearer_auth(&token)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&json!({
                "device_ids": [to],
                "play": !paused,
            }))
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "Connect request timed out"
                } else {
                    "Connect unavailable"
                }
            })?;
        match resp.status().as_u16() {
            200..=299 => Ok(()),
            401 => {
                let _ = self.session.refresh_after_unauthorized(&token).await;
                Err("Refreshing session")
            }
            403 => Err("Connect access denied"),
            429 => Err("Rate limited"),
            _ => Err("Connect request failed"),
        }
    }

    async fn transfer(&self, from: &str, to: &str, paused: bool) -> Result<()> {
        if !from.is_empty() {
            let body = json!({
                "transfer_options": {
                    "restore_paused": if paused { "pause" } else { "resume" },
                    "restore_position": "extrapolate",
                }
            });
            match self
                .json_request(
                    reqwest::Method::POST,
                    &format!("connect/transfer/from/{}/to/{}", from, to),
                    &body,
                    true,
                )
                .await
            {
                Ok(_) => return Ok(()),
                Err("Rate limited") => return Err("Rate limited"),
                Err(_) => {}
            }
        }
        self.web_transfer(to, paused).await
    }

    async fn set_volume(&self, target: &str, raw: u32) -> Result<()> {
        let body = json!({
            "volume": raw.min(65535),
            "connection_type": "CONNECT",
        });
        self.json_request(
            reqwest::Method::PUT,
            &format!("connect/volume/from/{}/to/{}", self.id, target),
            &body,
            true,
        )
        .await
        .map(|_| ())
    }
}

fn initial(id: &str, volume: f32) -> PutStateRequest {
    PutStateRequest {
        member_type: MemberType::CONNECT_STATE.into(),
        put_state_reason: PutStateReason::NEW_CONNECTION.into(),
        client_side_timestamp: server_ms(),
        message_id: 1,
        device: MessageField::some(Device {
            device_info: MessageField::some(device(id, volume)),
            player_state: MessageField::some(RemoteState::new()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

enum Request {
    Refresh,
    Command {
        target: String,
        command: Value,
    },
    AbSeek {
        key: AbKey,
        ms: u64,
        queued: Instant,
        valid: Arc<std::sync::atomic::AtomicBool>,
        completion: mpsc::Sender<Option<u64>>,
    },
    Transfer {
        from: String,
        to: String,
        paused: bool,
    },
    Volume {
        target: String,
        raw: u32,
    },
}

pub struct Receiver {
    enabled: watch::Sender<bool>,
    private_session: watch::Sender<bool>,
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
    state: watch::Receiver<ConnectState>,
    seen: bool,
    session: AuthSession,
}

fn set_status(tx: &watch::Sender<ConnectState>, status: &str) {
    if tx.borrow().status != status {
        tx.send_modify(|s| s.status = status.into());
    }
}

fn set_error(tx: &watch::Sender<ConnectState>, error: &str) {
    tx.send_modify(|s| {
        s.error_seq = s.error_seq.wrapping_add(1);
        s.error = Some(error.into());
    });
}

type WebDevicesCache = Arc<std::sync::Mutex<(Vec<DeviceView>, Option<Instant>)>>;

fn cached_web_devices(cache: &WebDevicesCache) -> Vec<DeviceView> {
    cache.lock().ok().map(|g| g.0.clone()).unwrap_or_default()
}

fn publish_cluster(
    tx: &watch::Sender<ConnectState>,
    cluster: &Cluster,
    local_id: &str,
    status: Option<&str>,
    web: &[DeviceView],
) -> bool {
    note_server_time(cluster.server_timestamp_ms);
    let mut view = cluster_view(cluster, local_id);
    merge_web_devices(&mut view, web, local_id);
    let remote = view.active_is_remote(local_id);
    tx.send_modify(|s| {
        s.connected = true;
        s.enabled = true;
        if let Some(status) = status {
            s.status = status.into();
        }
        s.cluster = Some(view);
        s.revision = s.revision.wrapping_add(1);
    });
    remote
}

fn apply_web_devices(tx: &watch::Sender<ConnectState>, web: &[DeviceView], local_id: &str) {
    tx.send_modify(|s| {
        if let Some(cluster) = s.cluster.as_mut() {
            merge_web_devices(cluster, web, local_id);
            s.revision = s.revision.wrapping_add(1);
        }
    });
}

async fn refresh_web_devices_if_due(
    client: &Client,
    view: &watch::Sender<ConnectState>,
    cache: &WebDevicesCache,
    force: bool,
) {
    let cooldown = if force {
        Duration::from_secs(3)
    } else {
        Duration::from_secs(30)
    };
    let due = cache
        .lock()
        .ok()
        .is_some_and(|g| g.1.is_none_or(|at| at.elapsed() >= cooldown));
    if !due {
        return;
    }
    let active = view
        .borrow()
        .cluster
        .as_ref()
        .map(|c| c.active_device_id.clone())
        .unwrap_or_default();
    if let Ok(devices) = client.web_devices(&active).await {
        if let Ok(mut g) = cache.lock() {
            *g = (devices.clone(), Some(Instant::now()));
        }
        apply_web_devices(view, &devices, &client.id);
    } else if let Ok(mut g) = cache.lock() {
        g.1 = Some(Instant::now());
    }
}

fn optimistic_command(tx: &watch::Sender<ConnectState>, target: &str, cmd: &Value) {
    let endpoint = cmd["endpoint"].as_str().unwrap_or_default();
    let now = server_ms();
    tx.send_modify(|s| {
        let Some(cluster) = s.cluster.as_mut() else {
            return;
        };
        if cluster.active_device_id != target {
            return;
        }
        let p = &mut cluster.player;
        match endpoint {
            "pause" | "resume" => {
                let pos = p.position_at(now);
                p.position_ms = pos.min(i64::MAX as u64) as i64;
                p.timestamp_ms = now as i64;
                let paused = endpoint == "pause";
                p.is_paused = paused;
                p.is_playing = !paused;
            }
            "play" => {
                if let Some(uri) = cmd["options"]["skip_to"]["track_uri"].as_str() {
                    p.track = RemoteTrackView { uri: uri.into(), ..Default::default() };
                    p.position_ms = cmd["options"]["seek_to"].as_i64().unwrap_or(0);
                    (p.duration_ms, p.timestamp_ms) = (0, now as i64);
                    (p.is_playing, p.is_paused, p.is_buffering) = (true, false, true);
                }
            }
            "seek_to" => {
                if let Some(ms) = cmd["value"].as_u64().or_else(|| cmd["position"].as_u64()) {
                    p.position_ms = ms.min(p.duration_ms.max(0) as u64) as i64;
                    p.timestamp_ms = now as i64;
                }
            }
            "set_shuffling_context" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.shuffle = v;
                }
            }
            "set_repeating_context" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.repeat_context = v;
                }
            }
            "set_repeating_track" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.repeat_track = v;
                }
            }
            _ => {
                return;
            }
        }
        s.revision = s.revision.wrapping_add(1);
    });
}

fn optimistic_volume(tx: &watch::Sender<ConnectState>, target: &str, raw: u32) {
    tx.send_modify(|s| {
        let changed = s
            .cluster
            .as_mut()
            .and_then(|c| c.devices.iter_mut().find(|d| d.id == target))
            .map(|device| {
                device.volume_raw = raw.min(65535);
            })
            .is_some();
        if changed {
            s.revision = s.revision.wrapping_add(1);
        }
    });
}

impl Receiver {
    pub fn spawn(
        session: AuthSession,
        jobs: Jobs,
        player: Player,
        id: String,
        on: bool,
        private_session: bool,
    ) -> Self {
        let (enabled, mut flag) = watch::channel(on);
        let (private_tx, mut private_rx) = watch::channel(private_session);
        let initial = ConnectState {
            local_id: id.clone(),
            enabled: on,
            status: if on { "Connecting…" } else { "Off" }.into(),
            ..Default::default()
        };
        let (tx, state) = watch::channel(initial);
        let (commands, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let account = session.clone();
        tokio::spawn(async move {
            loop {
                if !*flag.borrow() {
                    tx.send_modify(|s| {
                        s.enabled = false;
                        s.connected = false;
                        s.status = "Off".into();
                        s.cluster = None;
                    });
                    if flag.changed().await.is_err() {
                        break;
                    }
                    continue;
                }
                let mut delay = 1;
                // What was asked for while there was no connection.
                let mut held: Vec<(Instant, Request)> = Vec::new();
                let mut publisher = state::Publisher::new(&id, player.snapshot());
                publisher.set_private_session(*private_rx.borrow());
                while *flag.borrow() {
                    tx.send_modify(|s| {
                        s.enabled = true;
                        s.connected = false;
                        s.status = "Connecting…".into();
                    });
                    let opened = tokio::select! {
                        biased;
                        _ = flag.changed() => break,
                        r = timeout(Duration::from_secs(15), Link::open(&session, &id)) => r.unwrap_or(Err("Connection timed out")),
                    };
                    let err = match opened {
                        Err(e) => e,
                        Ok(mut link) => {
                            let start = Instant::now();
                            while let Ok(req) = cmd_rx.try_recv() {
                                held.push((start, req))
                            }
                            let waiting = held.drain(..).filter(|(at, _)| at.elapsed() < COMES_BACK).map(|(_, r)| r).collect();
                            let result = tokio::select! {
                                biased;
                                _ = flag.changed() => None,
                                r = link.listen(&jobs, &player, &tx, &mut publisher, &mut cmd_rx, &mut private_rx, waiting) => Some(r),
                            };
                            let Some(result) = result else {
                                diagnostic("Disabled", 0);
                                let _ = timeout(Duration::from_secs(3), link.close()).await;
                                break;
                            };
                            if start.elapsed().as_secs() > 30 {
                                delay = 1;
                            }
                            result.err().unwrap_or("Disconnected")
                        }
                    };
                    if !*flag.borrow() {
                        break;
                    }
                    if tx.borrow().connected {
                        tx.send_modify(|s| s.lost = Some(Instant::now()))
                    }
                    tx.send_modify(|s| {
                        s.connected = false;
                        s.status = err.into();
                    });
                    if matches!(err, "Rate limited" | "Connect access denied") {
                        delay = 120;
                    }
                    diagnostic(err, delay);
                    let wait = tokio::time::sleep(Duration::from_secs(delay));
                    tokio::pin!(wait);
                    let mut wake_retry = false;
                    let refused = delay == 120;
                    loop {
                        tokio::select! {
                            _ = flag.changed() => break,
                            Some(req) = cmd_rx.recv() => {
                                let refresh = matches!(req, Request::Refresh);
                                if refresh {
                                    // Someone is there again. What was known last holds until it is known better.
                                    tx.send_modify(|s| s.lost = Some(Instant::now()));
                                } else {
                                    held.push((Instant::now(), req));
                                }
                                if refresh || !refused {
                                    wake_retry = true;
                                    break;
                                }
                            }
                            _ = &mut wait => {
                                delay = (delay * 2).min(15);
                                break;
                            }
                        }
                    }
                    if wake_retry {
                        delay = 1;
                        continue;
                    }
                }
            }
        });
        Self {
            enabled,
            private_session: private_tx,
            commands,
            state,
            seen: false,
            session: account,
        }
    }

    pub fn enable(&self, on: bool) {
        self.enabled.send_replace(on);
    }
    pub fn set_private_session(&self, on: bool) {
        self.private_session.send_replace(on);
    }
    pub fn close(&self) {
        if !*self.enabled.borrow() {
            return;
        }
        self.enabled.send_replace(false);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(700) {
            if self.state.borrow().status == "Off" {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn status(&self) -> String {
        self.state.borrow().status.clone()
    }
    pub fn snapshot(&self) -> ConnectState {
        self.state.borrow().clone()
    }
    pub fn changed(&mut self) -> Option<ConnectState> {
        if self.seen && !self.state.has_changed().unwrap_or(false) {
            return None;
        }
        self.seen = true;
        Some(self.state.borrow_and_update().clone())
    }
    fn command(&self, target: &str, command: Value) {
        if target.is_empty() {
            return;
        }
        let _ = self.commands.send(Request::Command {
            target: target.into(),
            command,
        });
    }
    pub fn refresh(&self) {
        let _ = self.commands.send(Request::Refresh);
    }
    pub fn set_paused(&self, target: &str, paused: bool) {
        self.command(
            target,
            json!({"endpoint": if paused { "pause" } else { "resume" }}),
        );
    }
    pub fn seek(&self, target: &str, ms: u64) {
        self.command(
            target,
            json!({"endpoint": "seek_to", "value": ms, "position": ms}),
        );
    }
    pub(crate) fn seek_ab(&self, key: AbKey, ms: u64) -> ab_repeat::SeekReceipt {
        let (tx, rx) = mpsc::channel();
        let valid = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let _ = self.commands.send(Request::AbSeek {
            key, ms, queued: Instant::now(), valid: valid.clone(), completion: tx,
        });
        ab_repeat::SeekReceipt { completion: rx, valid }
    }
    pub fn skip(&self, target: &str, step: i8) {
        self.command(
            target,
            json!({"endpoint": if step < 0 { "skip_prev" } else { "skip_next" }}),
        );
    }
    pub fn set_shuffle(&self, target: &str, on: bool) {
        self.command(
            target,
            json!({"endpoint": "set_shuffling_context", "value": on}),
        );
    }
    pub fn set_repeat(&self, target: &str, track: bool, context: bool) {
        self.command(
            target,
            json!({"endpoint": "set_repeating_track", "value": track}),
        );
        self.command(
            target,
            json!({"endpoint": "set_repeating_context", "value": context}),
        );
    }
    pub fn queue(&self, target: &str, uri: &str, next: bool) {
        self.command(
            target,
            json!({
                "endpoint": if next { "play_as_next_in_queue" } else { "add_to_queue" },
                "track": { "uri": uri }
            }),
        );
    }
    /// Starts `tracks[index]` on another device, and the rest of the list after it.
    pub fn play(&self, target: &str, label: &str, uri: &str, tracks: &[Track], index: usize, position_ms: u64, shuffle: Option<bool>) {
        if let Some(command) = play_command(self.session.username(), label, uri, tracks, index, position_ms, shuffle) {
            self.command(target, command)
        }
    }
    /// Goes on with this song out of what comes next there.
    pub fn skip_to(&self, target: &str, next: &RemoteTrackView) {
        self.command(target, json!({"endpoint": "skip_next", "track": {"uri": next.uri, "uid": next.uid}}));
    }
    /// Lets the media keys and the notifications control the device that plays, if it is not this one.
    pub fn share(&self, away: Option<(&str, bool)>) {
        let mut now = AWAY.lock().unwrap_or_else(|e| e.into_inner());
        match (now.as_mut(), away) {
            (Some(a), Some((id, playing))) if a.id == id => a.playing = playing,
            (None, None) => (),
            (_, next) => *now = next.map(|(id, playing)| Away { id: id.into(), playing, commands: self.commands.clone() }),
        }
    }
    pub fn transfer(&self, from: &str, to: &str, paused: bool) {
        if to.is_empty() || from == to {
            return;
        }
        let _ = self.commands.send(Request::Transfer {
            from: from.into(),
            to: to.into(),
            paused,
        });
    }
    pub fn set_volume(&self, target: &str, volume: f32) {
        if target.is_empty() {
            return;
        }
        let raw = (volume.clamp(0., 1.) * 65535.).round() as u32;
        let _ = self.commands.send(Request::Volume {
            target: target.into(),
            raw,
        });
    }
}

struct Away {
    id: String,
    playing: bool,
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
}
static AWAY: std::sync::Mutex<Option<Away>> = std::sync::Mutex::new(None);

/// Whether another device plays, if one is controlled from here.
pub fn away_plays() -> Option<bool> {
    AWAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| a.playing)
}

/// Does on the other device what a media key asks for. `false` if this device plays itself.
pub fn control_away(cmd: &mystify_player::PlayerCommand) -> bool {
    use mystify_player::PlayerCommand::*;
    let mut away = AWAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(a) = away.as_mut() else { return false };
    let request = match cmd {
        SetPaused(paused) => {
            a.playing = !paused;
            json!({"endpoint": if *paused { "pause" } else { "resume" }})
        }
        TogglePause => {
            a.playing = !a.playing;
            json!({"endpoint": if a.playing { "resume" } else { "pause" }})
        }
        Stop => json!({"endpoint": "pause"}),
        Next => json!({"endpoint": "skip_next"}),
        Previous => json!({"endpoint": "skip_prev"}),
        SeekMs(ms) => json!({"endpoint": "seek_to", "value": ms, "position": ms}),
        SetVolume(v) => {
            let raw = (v.clamp(0., 1.) * 65535.).round() as u32;
            let _ = a.commands.send(Request::Volume { target: a.id.clone(), raw });
            return true;
        }
        _ => return false,
    };
    let _ = a.commands.send(Request::Command { target: a.id.clone(), command: request });
    true
}

/// How many songs go along with a command, for lists that the other device cannot load by itself.
const ALONG: usize = 120;
/// Those songs in the metadata of a list that it can load, should that take too long.
const ALONG_KEY: &str = "mystify.tracks";

fn play_command(user: Option<String>, label: &str, uri: &str, tracks: &[Track], index: usize, position_ms: u64, shuffle: Option<bool>) -> Option<Value> {
    let track = tracks.get(index).filter(|t| state::item(&t.uri))?;
    let from = index.saturating_sub(20);
    let along: Vec<&str> = tracks[from..].iter().map(|t| t.uri.as_str()).filter(|u| state::item(u)).take(ALONG).collect();
    let mut metadata = json!({"context_description": label});
    let known = commands::route(uri).is_some();
    let context = if known {
        let uri = match user.filter(|u| uri == LIKED && !u.is_empty()) {
            Some(user) => format!("spotify:user:{user}:collection"),
            None => uri.to_owned(),
        };
        metadata[ALONG_KEY] = along.iter().filter_map(|u| u.strip_prefix("spotify:")).collect::<Vec<_>>().join(" ").into();
        json!({"uri": uri, "url": format!("context://{uri}"), "metadata": metadata})
    } else if tracks.len() == 1 {
        json!({"uri": track.uri, "url": format!("context://{}", track.uri), "metadata": metadata})
    } else {
        let list: Vec<Value> = along.iter().map(|u| json!({"uri": u})).collect();
        json!({"uri": "", "url": "", "metadata": metadata, "pages": [{"tracks": list}]})
    };
    let mut skip_to = json!({"track_uri": track.uri});
    if !known && tracks.len() > 1 {
        skip_to["track_index"] = along.iter().position(|u| *u == track.uri).into();
    }
    let mut options = json!({"skip_to": skip_to, "seek_to": position_ms, "initially_paused": false, "license": "premium", "player_options_override": {}});
    if let Some(on) = shuffle {
        options["player_options_override"]["shuffling_context"] = on.into();
    }
    Some(json!({
        "endpoint": "play",
        "context": context,
        "play_origin": {"feature_identifier": "playlist", "referrer_identifier": "your_library"},
        "options": options,
    }))
}

fn command(v: &Value) -> Option<Value> {
    if let Some(data) = v["payload"].get("compressed") {
        serde_json::from_slice(&payload(data)?).ok()
    } else {
        v["payload"].as_object().map(|_| v["payload"].clone())
    }
}

impl Link {
    async fn send(&mut self, value: Value) -> Result<()> {
        timeout(
            Duration::from_secs(5),
            self.socket.send(Frame::text(value.to_string())),
        )
        .await
        .map_err(|_| "Send timed out")?
        .map_err(|_| "Disconnected")
    }

    async fn listen(
        &mut self,
        jobs: &Jobs,
        player: &Player,
        view: &watch::Sender<ConnectState>,
        state: &mut state::Publisher,
        commands_rx: &mut tokio::sync::mpsc::UnboundedReceiver<Request>,
        private_rx: &mut watch::Receiver<bool>,
        waiting: Vec<Request>,
    ) -> Result<()> {
        let id = self.client.id.clone();
        let conn_id = self.client.connection.clone();
        view.send_modify(|s| s.connection_id = conn_id.clone());
        let mut init_req = initial(&id, player.snapshot().volume);
        let is_private = *private_rx.borrow_and_update();
        init_req
            .device
            .mut_or_insert_default()
            .device_info
            .mut_or_insert_default()
            .is_private_session = is_private;
        state.set_private_session(is_private);
        let cluster = self.put(&init_req).await?;
        if cluster.device.get(&id).is_none_or(|d| d.is_offline) {
            return Err("Device registration failed");
        }
        diagnostic("Registered", 0);
        if state.registered(&cluster) {
            diagnostic("Handoff during reconnect", 0);
            player.send(PlayerCommand::SetPaused(true));
        }
        let web_cache: WebDevicesCache = Arc::new(std::sync::Mutex::new((Vec::new(), None)));
        let mut remote_active = publish_cluster(
            view,
            &cluster,
            &id,
            Some(tr("Ready · Select Mystify in Spotify on your phone")),
            &[],
        );
        jobs.jam_refresh(Some(id.clone()), Some(conn_id));
        let (wire_tx, mut wire_rx) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let worker = self.client.clone();
        let worker_view = view.clone();
        let worker_web = web_cache.clone();
        tokio::spawn(async move {
            refresh_web_devices_if_due(&worker, &worker_view, &worker_web, true).await;
            let mut moving: Option<tokio::task::JoinHandle<()>> = None;
            while let Some(req) = wire_rx.recv().await {
                // Only the last choice counts.
                if matches!(&req, Request::Transfer { .. }) || matches!(&req, Request::Command { command, .. } if command["endpoint"] == "play") {
                    if let Some(old) = moving.take() {
                        old.abort()
                    }
                }
                if let Request::Transfer { from, to, paused } = req {
                    let (client, view, web) = (worker.clone(), worker_view.clone(), worker_web.clone());
                    moving = Some(tokio::spawn(async move { move_playback(&client, &view, &from, &to, paused, &web).await }));
                } else {
                    handle_request(req, &worker, &worker_view, &worker_web).await;
                }
            }
        });
        for req in waiting {
            let _ = wire_tx.send(req);
        }
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_check = Instant::now();
        let mut last_refresh = Instant::now();
        let mut refresh_backoff = None::<Instant>;
        let mut ping = None::<Instant>;
        let mut patience = Duration::from_secs(10);
        let mut last_state = None;
        let mut last_key = String::new();
        loop {
            let v = tokio::select! {
                _ = heartbeat.tick() => {
                    if ping.is_some() { continue; }
                    self.send(json!({"type":"ping"})).await?;
                    ping = Some(Instant::now());
                    continue;
                }
                Some(req) = commands_rx.recv() => {
                    if matches!(req, Request::Refresh) && ping.is_none() {
                        // A phone that slept does not know that its connection is gone.
                        self.send(json!({"type":"ping"})).await?;
                        ping = Some(Instant::now());
                        patience = Duration::from_secs(3);
                    }
                    let _ = wire_tx.send(req);
                    continue;
                }
                Ok(()) = private_rx.changed() => {
                    state.set_private_session(*private_rx.borrow_and_update());
                    continue;
                }
                _ = tick.tick() => {
                    if ping.is_some_and(|p| p.elapsed() > patience) {
                        return Err("Dealer heartbeat timed out");
                    }
                    let snapshot = player.snapshot();
                    if state.update(snapshot) {
                        if state.request.put_state_reason.enum_value_or_default() == PutStateReason::BECAME_INACTIVE {
                            self.client.request(reqwest::Method::PUT, &format!("devices/{}/inactive?notify=false",id), vec![]).await?;
                        } else {
                            let cluster = self.put(&state.request).await?;
                            state.delivered();
                            let web = cached_web_devices(&web_cache);
                            remote_active = publish_cluster(view, &cluster, &id, None, &web);
                            if state.observe(&cluster) {
                                diagnostic("Handoff after state update", 0);
                                player.send(PlayerCommand::SetPaused(true));
                            }
                        }
                        last_check = Instant::now();
                        last_refresh = Instant::now();
                        let current = (state.request.is_active, state.request.device.player_state.is_paused);
                        if last_state != Some(current) {
                            diagnostic(match current {
                                (false, _) => "Inactive",
                                (true, true) => "Paused",
                                (true, false) => "Playing",
                            }, 0);
                            last_state = Some(current);
                        }
                        set_status(view, if state.request.is_active {
                            tr("Connected · Control Mystify from Spotify")
                        } else { tr("Ready · Select Mystify in Spotify on your phone") });
                    } else {
                        if state.request.is_active && state.request.device.player_state.is_paused
                            && last_check.elapsed() >= Duration::from_secs(60) {
                            last_check = Instant::now();
                            let cluster = match self.cluster().await {
                                Ok(c) => c,
                                Err(e) => {
                                    diagnostic(e, 0);
                                    continue;
                                }
                            };
                            let web = cached_web_devices(&web_cache);
                            remote_active = publish_cluster(view, &cluster, &id, None, &web);
                            if state.observe(&cluster) {
                                diagnostic("Handoff on pause", 0);
                                player.send(PlayerCommand::SetPaused(true));
                            }
                            if cluster.device.get(&id).is_none_or(|d| d.is_offline) {
                                return Err("Device missing on pause");
                            }
                        }
                        let every = if remote_active {
                            Duration::from_secs(12)
                        } else {
                            Duration::from_secs(60)
                        };
                        let backed_off = refresh_backoff.is_some_and(|until| Instant::now() < until);
                        if !backed_off && last_refresh.elapsed() >= every {
                            last_refresh = Instant::now();
                            match self.cluster().await {
                                Ok(cluster) => {
                                    refresh_backoff = None;
                                    let web = cached_web_devices(&web_cache);
                                    remote_active = publish_cluster(view, &cluster, &id, None, &web);
                                    if state.observe(&cluster) {
                                        diagnostic("Handoff on refresh", 0);
                                        player.send(PlayerCommand::SetPaused(true));
                                    }
                                }
                                Err("Rate limited") => {
                                    refresh_backoff = Some(Instant::now() + Duration::from_secs(120));
                                }
                                Err(_) => {}
                            }
                        }
                    }
                    continue;
                }
                r = receive(&mut self.socket) => r?,
            };
            match v["type"].as_str() {
                Some("pong") => (ping, patience) = (None, Duration::from_secs(10)),
                Some("ping") => self.send(json!({"type":"pong"})).await?,
                Some("message") => {
                    let Some(raw_uri) = v["uri"].as_str() else {
                        continue;
                    };
                    if mystify_core::jam::is_jam_dealer_uri(raw_uri) {
                        let raw_payload = &v["payloads"][0];
                        let bytes = if raw_payload.is_object() || raw_payload.is_array() {
                            serde_json::to_vec(raw_payload).ok()
                        } else if let Some(s) = raw_payload.as_str() {
                            if s.trim_start().starts_with('{') {
                                Some(s.as_bytes().to_vec())
                            } else {
                                payload(raw_payload)
                            }
                        } else {
                            None
                        };
                        if let Some(bytes) = bytes {
                            if let Some(update) =
                                mystify_core::jam::parse_dealer_session_update(raw_uri, &bytes)
                            {
                                jobs.send(Event::JamPush(update));
                            }
                        }
                        continue;
                    }
                    let Some(uri) = raw_uri.strip_prefix("hm://connect-state/v1/") else {
                        continue;
                    };
                    let Some(bytes) = payload(&v["payloads"][0]) else {
                        continue;
                    };
                    if uri == "cluster" {
                        if let Ok(update) = ClusterUpdate::parse_from_bytes(&bytes) {
                            let web = cached_web_devices(&web_cache);
                            remote_active = publish_cluster(view, &update.cluster, &id, None, &web);
                            if state.observe(&update.cluster) {
                                diagnostic("Handoff to another device", 0);
                                player.send(PlayerCommand::SetPaused(true));
                            }
                        }
                    } else if uri == "connect/volume" {
                        if let Ok(cmd) = SetVolumeCommand::parse_from_bytes(&bytes) {
                            player.set_volume(cmd.volume.clamp(0, 65535) as f32 / 65535.);
                            state.acknowledge(
                                cmd.sent_by_device_id,
                                cmd.command_options.message_id as u32,
                            );
                        }
                    }
                }
                Some("request") => {
                    let Some(key) = v["key"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let mut success =
                        key == last_key || v["message_ident"] == "hm://connect-state/v1/ping";
                    if !success && v["message_ident"] == "hm://connect-state/v1/player/command" {
                        if let Some(body) = command(&v) {
                            let cmd = &body["command"];
                            let start =
                                matches!(cmd["endpoint"].as_str(), Some("transfer" | "play"));
                            let cluster = view.borrow().cluster.clone();
                            let before = player.snapshot();
                            if (start || (state.request.is_active && !state.yielding))
                                && timeout(
                                    Duration::from_secs(8),
                                    commands::apply(cmd, jobs, player, cluster.as_ref()),
                                )
                                .await
                                .ok()
                                .flatten()
                                .is_some()
                            {
                                state.acknowledge(
                                    body["sent_by_device_id"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .into(),
                                    body["message_id"].as_u64().unwrap_or_default() as u32,
                                );
                                if start {
                                    state.activate(before);
                                }
                                last_key = key.into();
                                success = true;
                            }
                        }
                    }
                    self.send(json!({"type":"reply","key":key,"payload":{"success":success}}))
                        .await?;
                }
                _ => {}
            }
        }
    }
}

/// Moves what plays to another device, and asks again when that did not take it up: a phone or a
/// computer that slept only comes back with the first request.
async fn move_playback(client: &Client, view: &watch::Sender<ConnectState>, from: &str, to: &str, paused: bool, web_cache: &WebDevicesCache) {
    let mut seen = view.subscribe();
    let mut problem = "Device did not answer";
    for _ in 0..3 {
        match client.transfer(from, to, paused).await {
            Ok(()) => (),
            Err(e @ ("Connect access denied" | "Rate limited")) => return set_error(view, e),
            Err(e) => problem = e,
        }
        for _ in 0..4 {
            if seen.borrow_and_update().cluster.as_ref().is_some_and(|c| c.active_device_id == to) {
                return;
            }
            if timeout(Duration::from_millis(900), seen.changed()).await.is_err() {
                if let Ok(cluster) = client.cluster().await {
                    publish_cluster(view, &cluster, &client.id, None, &cached_web_devices(web_cache));
                }
            }
            let state = view.borrow();
            let Some(cluster) = &state.cluster else { continue };
            let active = cluster.active_device_id.as_str();
            // Someone chose yet another device meanwhile.
            if !active.is_empty() && active != to && active != from {
                return;
            }
        }
    }
    set_error(view, problem)
}

async fn handle_request(
    req: Request,
    client: &Client,
    view: &watch::Sender<ConnectState>,
    web_cache: &WebDevicesCache,
) {
    match req {
        Request::Refresh => {
            match client.cluster().await {
                Ok(cluster) => {
                    let web = cached_web_devices(web_cache);
                    publish_cluster(view, &cluster, &client.id, None, &web);
                }
                Err(e) => set_error(view, e),
            }
            refresh_web_devices_if_due(client, view, web_cache, true).await;
        }
        Request::Command { target, command } => {
            match client.send_command(&target, &command).await {
                Ok(()) => optimistic_command(view, &target, &command),
                Err(e) => set_error(view, e),
            }
        }
        Request::AbSeek { key, ms, queued, valid, completion } => {
            // Use the existing seek command only after rechecking the currently
            // published playback occurrence and permission. Queued stale seeks
            // are discarded without dispatch; in-flight seeks cannot be recalled.
            let still_current = || valid.load(std::sync::atomic::Ordering::Acquire)
                && AbKey::current(&view.borrow(), &key.device).as_ref() == Some(&key);
            let mut ack = None;
            if queued.elapsed() < ab_repeat::SEEK_TIMEOUT && still_current() {
                let command = json!({"endpoint": "seek_to", "value": ms, "position": ms});
                match timeout(ab_repeat::SEEK_TIMEOUT.saturating_sub(queued.elapsed()), client.send_command(&key.device, &command)).await {
                    Ok(Ok(())) if still_current() => {
                        optimistic_command(view, &key.device, &command);
                        ack = Some(view.borrow().revision);
                    }
                    Ok(Err(e)) => set_error(view, e),
                    _ => {}
                }
            }
            let _ = completion.send(ack);
        }
        // Goes on beside the others, see `move_playback`.
        Request::Transfer { from, to, paused } => move_playback(client, view, &from, &to, paused, web_cache).await,
        Request::Volume { target, raw } => match client.set_volume(&target, raw).await {
            Ok(()) => optimistic_volume(view, &target, raw),
            Err("Volume is controlled on the device") => {}
            Err(e) => set_error(view, e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mystify_core::proxy::{ProxyMode, ProxySettings};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    #[test]
    fn the_time_of_spotify_is_read() {
        assert_eq!(http_date("Tue, 29 Dec 2026 10:41:47 GMT"), Some(1_798_540_907_000));
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(http_date("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199_000));
        assert_eq!(http_date("yesterday"), None);
    }
    #[test]
    fn merge_web_devices_preserves_active_flag_when_cluster_active_is_empty() {
        let mut view = ClusterView {
            active_device_id: String::new(),
            devices: Vec::new(),
            ..Default::default()
        };
        let web = vec![
            DeviceView {
                id: "echo".into(),
                name: "Echo Dot".into(),
                kind: DeviceKind::Speaker,
                is_active: true,
                can_play: true,
                can_transfer: true,
                ..Default::default()
            },
            DeviceView {
                id: "local".into(),
                name: "This PC".into(),
                kind: DeviceKind::Computer,
                is_active: false,
                can_play: true,
                can_transfer: true,
                ..Default::default()
            },
        ];
        merge_web_devices(&mut view, &web, "local");
        assert_eq!(view.devices.len(), 1);
        assert_eq!(view.devices[0].id, "echo");
        assert!(view.devices[0].is_active);
    }

    #[test]
    fn dealer_gzip_and_invalid_request() {
        use std::io::Write;
        let body = json!({"command":{"endpoint":"skip_next"},"message_id":12});
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(body.to_string().as_bytes()).unwrap();
        let request = json!({"payload":{"compressed":STANDARD.encode(gz.finish().unwrap())}});
        assert_eq!(command(&request), Some(body));
        assert!(command(&json!({"payload":{"compressed":"!"}})).is_none());
    }

    /// Serves one SOCKS5 client without a login and returns after it disconnects.
    async fn socks5_proxy(listener: TcpListener) {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut greeting = [0; 2];
        client.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting[0], 5);
        client.read_exact(&mut vec![0; greeting[1] as usize]).await.unwrap();
        client.write_all(&[5, 0]).await.unwrap();
        let mut request = [0; 4];
        client.read_exact(&mut request).await.unwrap();
        assert_eq!(request[..3], [5, 1, 0]);
        let host = if request[3] == 1 {
            std::net::Ipv4Addr::from(client.read_u32().await.unwrap()).to_string()
        } else {
            assert_eq!(request[3], 3);
            let mut name = vec![0; client.read_u8().await.unwrap() as usize];
            client.read_exact(&mut name).await.unwrap();
            String::from_utf8(name).unwrap()
        };
        let port = client.read_u16().await.unwrap();
        let mut server = TcpStream::connect((host, port)).await.unwrap();
        client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
    }

    #[tokio::test]
    async fn dealer_socket_goes_through_the_proxy() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/?access_token=test", server.local_addr().unwrap());
        let http = ProxySettings {
            mode: ProxyMode::Socks5,
            host: "127.0.0.1".into(),
            port: proxy.local_addr().unwrap().port(),
            ..Default::default()
        }
        .client_builder()
        .http1_only()
        .build()
        .unwrap();
        let proxy = tokio::spawn(socks5_proxy(proxy));
        let server = tokio::spawn(async move {
            let (stream, _) = server.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket.send(Frame::text(r#"{"type":"hello"}"#)).await.unwrap();
            socket.next().await.unwrap().unwrap()
        });
        timeout(Duration::from_secs(10), async {
            let mut socket = dealer_socket(&http, url.parse().unwrap()).await.unwrap();
            assert_eq!(receive(&mut socket).await.unwrap()["type"], "hello");
            socket.send(Frame::text("reply")).await.unwrap();
            assert_eq!(server.await.unwrap(), Frame::text("reply"));
            drop(socket);
            // Ends without a panic only after it carried the connection.
            proxy.await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn dealer_socket_refuses_a_failed_handshake() {
        for answer in [
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: wrong\r\n\r\n",
        ] {
            let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", server.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut stream, _) = server.accept().await.unwrap();
                let _ = stream.read(&mut [0; 4096]).await.unwrap();
                stream.write_all(answer.as_bytes()).await.unwrap();
                stream
            });
            let http = ProxySettings { mode: ProxyMode::Off, ..Default::default() }
                .client_builder()
                .http1_only()
                .build()
                .unwrap();
            let opened = timeout(Duration::from_secs(10), dealer_socket(&http, url.parse().unwrap()));
            assert_eq!(opened.await.unwrap().err(), Some("Dealer unavailable"));
            server.await.unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses two temporary devices on a signed-in account; requires no active device"]
    async fn live_connect_command() {
        let session = AuthSession::from_default()
            .await
            .map_err(|_| "session unavailable")
            .expect("signed-in session");
        let id = Uuid::new_v4().simple().to_string();
        let controller = Uuid::new_v4().simple().to_string();
        let mut target = Link::open(&session, &id).await.unwrap();
        let mut phone = Link::open(&session, &controller).await.unwrap();
        let player = Player::spawn(session.clone());
        player.set_volume(0.);
        let jobs = Jobs {
            api: ApiClient::from_session(&session),
            user: session.username().unwrap_or_default(),
            tx: mpsc::channel().0,
            woken: Default::default(),
            limit: Arc::new(tokio::sync::Semaphore::new(1)),
            tracks: Default::default(),
            show_sort: Default::default(),
            cache: AudioCache::default_dir(),
            net_online: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let (tx, mut status) = watch::channel(ConnectState::default());
        let (_cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (interrupt, disconnect) = tokio::sync::oneshot::channel();
        let (reopened, ready) = tokio::sync::oneshot::channel();
        let scenario = async {
            let cluster = phone.put(&initial(&controller, 0.)).await?;
            if !cluster.active_device_id.is_empty() {
                return Err("Another device is active");
            }
            status.changed().await.map_err(|_| "No receiver")?;
            let token = session.token().await.map_err(|_| "No session")?;
            let uri = "spotify:track:3zOYmiNOuyDL0ClxJcEJ0T";
            let send = |cmd: Value| {
                phone.client.http.post(format!("{BASE}/player/command/from/{controller}/to/{id}"))
                .bearer_auth(&token).header("X-Spotify-Connection-Id", &phone.client.connection)
                .json(&json!({"command":cmd,"connection_type":"CONNECT","intent_id":Uuid::new_v4().to_string()}))
            };
            let play = json!({"endpoint":"play","context":{"uri":uri,"url":format!("context://{uri}")},
                "play_origin":{"feature_identifier":"test"},"options":{"initially_paused":true,"seek_to":5000}});
            let resp = send(play)
                .send()
                .await
                .map_err(|_| "Command request failed")?;
            if !resp.status().is_success() {
                eprintln!("play HTTP {}", resp.status());
                return Err("Command refused");
            }
            let _ = status
                .wait_for(|s| s.status.starts_with("Connected"))
                .await
                .map_err(|_| "No state update")?;
            let s = player.snapshot();
            if !s.paused
                || s.position_ms != 5000
                || s.now_playing.as_ref().is_none_or(|t| t.uri != uri)
            {
                return Err("Paused selection did not reach player");
            }
            let cluster = phone.put(&initial(&controller, 0.)).await?;
            if cluster.active_device_id != id || cluster.player_state.track.uri != uri {
                return Err("Controller did not see track");
            }
            interrupt.send(()).map_err(|_| "Receiver stopped")?;
            ready.await.map_err(|_| "Reconnect failed")?;
            let _ = status
                .wait_for(|s| s.status.starts_with("Connected"))
                .await
                .map_err(|_| "No reconnect")?;
            let restored = phone.cluster().await?;
            if restored.active_device_id != id
                || !restored.player_state.is_paused
                || restored.player_state.position_as_of_timestamp != 5000
                || restored.player_state.playback_id != cluster.player_state.playback_id
            {
                return Err("Paused playback lost on reconnect");
            }
            let seek = json!({"endpoint":"seek_to","value":12345,"position":12345});
            let resp = send(seek).send().await.map_err(|_| "Seek request failed")?;
            if !resp.status().is_success() {
                return Err("Seek refused");
            }
            status.changed().await.map_err(|_| "No seek update")?;
            if player.snapshot().position_ms != 12345 {
                return Err("Seek did not reach player");
            }
            for endpoint in ["resume", "pause"] {
                let resp = send(json!({"endpoint":endpoint}))
                    .send()
                    .await
                    .map_err(|_| "Transport error")?;
                if !resp.status().is_success() {
                    return Err("Transport command refused");
                }
                loop {
                    status.changed().await.map_err(|_| "No update")?;
                    let s = player.snapshot();
                    if s.error.is_some() {
                        return Err("Audio unavailable");
                    }
                    if (endpoint == "resume" && s.is_playing()) || (endpoint == "pause" && s.paused)
                    {
                        break;
                    }
                }
            }
            let cluster = phone.put(&initial(&controller, 0.)).await?;
            if cluster.active_device_id != id
                || !cluster.player_state.is_paused
                || cluster.player_state.position_as_of_timestamp < 12000
            {
                return Err("Controller did not see paused playback");
            }
            let mut source = state::Publisher::new(&controller, Arc::new(PlayerState::default()));
            let mut playing = (*player.snapshot()).clone();
            playing.playing = true;
            playing.paused = false;
            playing.position_ms = 27000;
            source.update(Arc::new(playing));
            let cluster = phone.put(&source.request).await?;
            if cluster.active_device_id != controller {
                return Err("Transfer source not active");
            }
            let _ = status
                .wait_for(|s| s.status.starts_with("Ready"))
                .await
                .map_err(|_| "No handoff")?;
            let resp = phone.client.http.post(format!("{BASE}/connect/transfer/from/{controller}/to/{id}"))
                .bearer_auth(&token).header("X-Spotify-Connection-Id",&phone.client.connection)
                .json(&json!({"transfer_options":{"restore_paused":"pause","restore_position":"last_known"}}))
                .send().await.map_err(|_| "Transfer request failed")?;
            if !resp.status().is_success() {
                eprintln!("transfer HTTP {}", resp.status());
                return Err("Transfer refused");
            }
            let _ = status
                .wait_for(|s| s.status.starts_with("Connected"))
                .await
                .map_err(|_| "No transfer")?;
            if !player.snapshot().paused || player.snapshot().position_ms.abs_diff(27000) > 2000 {
                return Err("Transfer position incorrect");
            }
            let volume = phone
                .client
                .http
                .put(format!("{BASE}/connect/volume/from/{controller}/to/{id}"))
                .bearer_auth(&token)
                .header("X-Spotify-Connection-Id", &phone.client.connection)
                .json(&json!({"volume": 1024, "connection_type":"CONNECT"}))
                .send()
                .await
                .map_err(|_| "Volume request failed")?;
            if !volume.status().is_success() {
                eprintln!("volume HTTP {}", volume.status());
                return Err("Volume refused");
            }
            status.changed().await.map_err(|_| "No volume update")?;
            if (player.snapshot().volume * 65535. - 1024.).abs() > 1. {
                return Err("Incorrect player volume");
            }
            // Stay paused through four Dealer heartbeats and the registration check.
            tokio::time::sleep(Duration::from_secs(65)).await;
            let check = Link::open(&session, &Uuid::new_v4().simple().to_string())
                .await?
                .cluster()
                .await?;
            if check.active_device_id != id
                || !check.player_state.is_paused
                || check.device.get(&id).is_none_or(|d| d.is_offline)
                || check.player_state.position_as_of_timestamp.abs_diff(27000) > 2000
            {
                return Err("Paused receiver disappeared");
            }
            Ok(())
        };
        let mut state = state::Publisher::new(&id, player.snapshot());
        let (_private_tx, mut private_rx) = watch::channel(false);
        let receiver = async {
            tokio::select! {
                r = target.listen(&jobs,&player,&tx,&mut state,&mut cmd_rx,&mut private_rx,Vec::new()) => return r,
                _ = disconnect => {}
            }
            target.close().await?;
            target = Link::open(&session, &id).await?;
            tx.send_modify(|s| s.status = "Connecting…".into());
            let _ = reopened.send(());
            target
                .listen(&jobs, &player, &tx, &mut state, &mut cmd_rx, &mut private_rx, Vec::new())
                .await
        };
        let outcome = tokio::select! {
            r = receiver => r,
            r = timeout(Duration::from_secs(100), scenario) => r.unwrap_or(Err("Timed out")),
        };
        player.stop();
        let _ = tokio::join!(target.close(), phone.close());
        outcome.unwrap();
    }

    #[tokio::test]
    #[ignore = "registers a temporary inactive device in the signed-in Spotify account"]
    async fn live_connect_registration() {
        let s = AuthSession::from_default()
            .await
            .map_err(|_| "session unavailable")
            .expect("signed-in session");
        let id = Uuid::new_v4().simple().to_string();
        let mut link = timeout(Duration::from_secs(15), Link::open(&s, &id))
            .await
            .unwrap()
            .unwrap();
        let registered = link.put(&initial(&id, 0.0)).await;
        let removed = link.close().await;
        let cluster = registered.unwrap();
        assert!(cluster
            .device
            .get(&id)
            .is_some_and(|d| d.name == "Mystify" && d.can_play));
        assert!(cluster.active_device_id != id);
        removed.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires Mystify running with Spotify Connect enabled"]
    async fn live_running_receiver() {
        let prefs: Extras = serde_json::from_slice(
            &std::fs::read(user_data::data_dir().join("interface.json")).unwrap(),
        )
        .unwrap();
        let s = AuthSession::from_default()
            .await
            .map_err(|_| "session unavailable")
            .unwrap();
        let id = Uuid::new_v4().simple().to_string();
        let link = Link::open(&s, &id).await.unwrap();
        let cluster = link.cluster().await.unwrap();
        eprintln!(
            "desktop active={}, paused={}, other active={}",
            cluster.active_device_id == prefs.connect_id,
            cluster.player_state.is_paused,
            !cluster.active_device_id.is_empty() && cluster.active_device_id != prefs.connect_id
        );
        let desktop = cluster
            .device
            .get(&prefs.connect_id)
            .expect("desktop missing from cluster");
        assert!(
            !desktop.is_offline
                && desktop.can_play
                && desktop.name == "Mystify"
                && desktop.capabilities.is_controllable
        );
    }

    #[test]
    fn parses_and_merges_idle_web_api_echo_devices_without_duplicates() {
        let body = json!({
            "devices": [
                {
                    "id": "echo-1",
                    "is_active": false,
                    "is_private_session": false,
                    "is_restricted": false,
                    "name": "Living Room Echo",
                    "supports_volume": true,
                    "type": "Speaker",
                    "volume_percent": 50
                },
                {
                    "id": "existing-1",
                    "is_active": false,
                    "is_private_session": false,
                    "is_restricted": false,
                    "name": "Duplicate Name",
                    "supports_volume": true,
                    "type": "Computer",
                    "volume_percent": 100
                },
                {
                    "id": "private-1",
                    "is_private_session": true,
                    "name": "Hidden",
                    "type": "Smartphone"
                }
            ]
        });
        let web = parse_web_devices(&body, "existing-1", "desk-1");
        assert_eq!(web.len(), 2);
        assert_eq!(web[0].name, "Living Room Echo");
        assert_eq!(web[0].kind, DeviceKind::Speaker);
        assert!(web[0].can_transfer && !web[0].disable_volume);
        assert_eq!(web[0].volume_raw, 32768);

        let mut cluster = ClusterView {
            active_device_id: "existing-1".into(),
            devices: vec![DeviceView {
                id: "existing-1".into(),
                name: "Live PC".into(),
                is_active: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        merge_web_devices(&mut cluster, &web, "desk-1");
        assert_eq!(cluster.devices.len(), 2);
        assert_eq!(cluster.devices[0].id, "existing-1");
        assert_eq!(cluster.devices[0].name, "Live PC");
        assert_eq!(cluster.devices[1].id, "echo-1");
        assert_eq!(cluster.devices[1].name, "Living Room Echo");
    }
}
