//! GitHub Releases update checker, downloader and iOS-style update sheet.

use super::*;
use rust_glass::accessibility::Role;
use mystify_core::user_data;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_UPDATE_BYTES: u64 = 400 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct UpdateRelease {
    pub version: String,
    /// The version of living lyrics that comes with it.
    pub living: String,
    pub asset: String,
    /// The official program, unless it is here already.
    pub url: String,
    pub official: u64,
    pub sha256: String,
    /// What makes this program of it, and the checksum of that.
    pub change: adapted::Part,
    pub result: String,
    /// All that is downloaded.
    pub size: u64,
    pub notes: Vec<String>,
}
impl UpdateRelease {
    fn named(&self) -> String {
        adapted::named(&self.version, &self.living)
    }
    /// What of it is new, where there is little room.
    pub fn short(&self) -> String {
        if version_newer(&self.version, CURRENT_VERSION) { self.version.clone() } else { format!("{} {}", tr("Living lyrics"), self.living) }
    }
}

fn parse_version(raw: &str) -> (u32, u32, u32) {
    let raw = raw.trim().trim_start_matches(['v', 'V']);
    let core = raw.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub(super) fn version_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

#[cfg(test)]
fn checksum_from_sums(text: &str, asset: &str) -> Option<String> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else { continue };
        let Some(name) = fields.next() else { continue };
        let name = name.trim_start_matches('*');
        if name == asset && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(all(test, target_os = "windows"))]
fn asset_name(version: &str) -> String {
    format!("Mystify-{version}-Portable.exe")
}

/// `APPIMAGE` is inherited, so it can belong to the program that started us.
#[cfg(target_os = "linux")]
fn own_appimage() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    appimage_of(&std::env::current_exe().ok()?, var("APPIMAGE")?, &var("APPDIR")?)
}

#[cfg(target_os = "linux")]
fn appimage_of(exe: &Path, appimage: PathBuf, appdir: &Path) -> Option<PathBuf> {
    let inside = appdir.canonicalize().is_ok_and(|dir| dir != Path::new("/") && exe.starts_with(dir));
    inside.then_some(appimage)
}

#[cfg(all(test, target_os = "linux"))]
fn asset_name(version: &str) -> String {
    if own_appimage().is_some() {
        format!("Mystify-{version}-x86_64.AppImage")
    } else {
        format!("Mystify-{version}-linux-x86_64")
    }
}

#[cfg(all(test, target_os = "macos"))]
fn asset_name(version: &str) -> String {
    format!("Mystify-{version}-macos-universal.zip")
}

#[cfg(all(test, not(any(target_os = "windows", target_os = "linux", target_os = "macos"))))]
fn asset_name(version: &str) -> String {
    format!("Mystify-{version}-linux-x86_64")
}

fn http_client(seconds: u64) -> Result<reqwest::Client, String> {
    mystify_core::proxy::client_builder()
        .user_agent(format!("Mystify/{CURRENT_VERSION} {}", adapted::TAG))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(seconds))
        .build()
        .map_err(|e| format!("network client: {e}"))
}

fn fetch_latest(fresh: bool) -> Result<Option<UpdateRelease>, String> {
    adapted::prune();
    let client = http_client(18)?;
    crate::block_on(adapted::latest(&client, fresh))
}

fn update_dir() -> PathBuf {
    user_data::data_dir().join("updates")
}

fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ (std::process::id() as u128)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".mystify-write-{}", unique_suffix()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

struct DownloadProgress {
    bytes: AtomicU64,
    paused: AtomicBool,
    cancel: AtomicBool,
}
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum StagedInstall {
    /// Android replaces the app itself, after asking.
    #[cfg(target_os = "android")]
    Apk(PathBuf),
    ReplaceExe {
        stage: PathBuf,
        target: PathBuf,
        spawn: PathBuf,
        user_desktop: bool,
    },
    MacApp {
        new_app: PathBuf,
        target_app: PathBuf,
        script_dir: PathBuf,
    },
}

struct StagedUpdate {
    install: StagedInstall,
    cleanup: bool,
}

impl Drop for StagedUpdate {
    fn drop(&mut self) {
        if !self.cleanup {
            return;
        }
        match &self.install {
            #[cfg(target_os = "android")]
            StagedInstall::Apk(apk) => {
                let _ = fs::remove_file(apk);
            }
            StagedInstall::ReplaceExe { stage, .. } => {
                let _ = fs::remove_file(stage);
            }
            StagedInstall::MacApp {
                new_app,
                script_dir,
                ..
            } => {
                let _ = fs::remove_dir_all(new_app);
                let _ = fs::remove_dir_all(script_dir);
            }
        }
    }
}

/// `before` is what was downloaded for this update already.
fn download_to_part(
    release: &adapted::Part,
    part: &Path,
    progress: &DownloadProgress,
    before: u64,
) -> Result<(), String> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("updates folder: {e}"))?;
    }
    let client = http_client(1800)?;
    let mut response = crate::block_on(async {
        client
            .get(&release.url)
            .send()
            .await
            .map_err(|e| format!("download: {e}"))?
            .error_for_status()
            .map_err(|e| format!("download: {e}"))
    })?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(part)
        .map_err(|e| format!("create update file: {e}"))?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut total = 0u64;
    loop {
        while progress.paused.load(Ordering::Relaxed) && !progress.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if progress.cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Canceled").into());
        }
        let chunk = match crate::block_on(response.chunk()) {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(part);
                return Err(format!("download: {e}"));
            }
        };
        total = total.saturating_add(chunk.len() as u64);
        if total > release.size || total > MAX_UPDATE_BYTES {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Downloaded update has an unexpected size").into());
        }
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(format!("write update: {e}"));
        }
        hash.update(&chunk);
        progress.bytes.store(before + total, Ordering::Relaxed);
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(part);
        return Err(format!("write update: {e}"));
    }
    drop(file);
    if total != release.size {
        let _ = fs::remove_file(part);
        return Err(format!(
            "Update size mismatch ({} vs {} bytes)",
            total, release.size
        ));
    }
    let hex: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex != release.sha256 {
        let _ = fs::remove_file(part);
        return Err(tr("Update checksum mismatch").into());
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos", target_os = "android")))]
fn finalize_update(_r: &UpdateRelease, _part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    Err(tr("Automatic updates aren't supported on this platform").into())
}

#[cfg(target_os = "windows")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let stage = exe.with_file_name(format!(
        "{}.{}.update",
        exe.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Mystify.exe"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    Ok((stage, exe, false))
}

#[cfg(target_os = "linux")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    use std::os::unix::fs::PermissionsExt;
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let (target, user_desktop) = if let Some(app) = own_appimage() {
        (app, false)
    } else if exe.parent().is_some_and(dir_writable)
        && exe.parent().is_some_and(|p| p != Path::new("/usr/bin"))
        && exe.parent().is_some_and(|p| p != Path::new("/usr/sbin"))
    {
        (exe.clone(), false)
    } else {
        (update_dir().join("Mystify"), true)
    };
    let parent = target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(update_dir);
    fs::create_dir_all(&parent).map_err(|e| format!("updates folder: {e}"))?;
    let stage = parent.join(format!(
        ".{}.{}.update",
        target
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Mystify"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    let _ = fs::set_permissions(&stage, fs::Permissions::from_mode(0o755));
    Ok((stage, target, user_desktop))
}

#[cfg(target_os = "macos")]
fn mac_app_bundle() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    for ancestor in exe.ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
            return Ok(ancestor.to_path_buf());
        }
    }
    Err("Mystify is not running from a .app bundle".into())
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// Swaps the app once this process has ended. The old app is only moved aside
/// until the new one is in place, and comes back if that fails.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn mac_update_script(pid: u32, new_app: &Path, target: &Path, script_dir: &Path) -> String {
    let backup = target.with_extension(format!("{}.previous", unique_suffix()));
    format!(
        r#"#!/bin/sh
NEW={new}
APP={app}
OLD={old}
while kill -0 {pid} 2>/dev/null; do sleep 0.2; done
if [ -d "$NEW" ]; then
    mkdir -p "$(dirname "$APP")"
    if [ ! -e "$APP" ] || mv "$APP" "$OLD"; then
        if mv "$NEW" "$APP"; then
            rm -rf "$OLD"
        else
            rm -rf "$APP"
            [ ! -e "$OLD" ] || mv "$OLD" "$APP"
        fi
    fi
fi
open "$APP"
rm -rf {dir}
"#,
        new = sh_quote(new_app),
        app = sh_quote(target),
        old = sh_quote(&backup),
        dir = sh_quote(script_dir),
    )
}

#[cfg(target_os = "macos")]
fn finalize_update(r: &UpdateRelease, part: &Path) -> Result<StagedInstall, String> {
    let work = update_dir();
    fs::create_dir_all(&work).map_err(|e| format!("updates folder: {e}"))?;
    let extract = work.join(format!("extract-{}", unique_suffix()));
    fs::create_dir_all(&extract).map_err(|e| format!("updates folder: {e}"))?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(part)
        .arg(&extract)
        .status()
        .map_err(|e| format!("unzip update: {e}"))?;
    if !status.success() {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Couldn't unpack the update").into());
    }
    let mut app = None;
    if let Ok(entries) = fs::read_dir(&extract) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("app") {
                app = Some(path);
                break;
            }
        }
    }
    let Some(found) = app else {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Update archive has no Mystify.app").into());
    };
    let new_app = work.join(format!("Mystify-{}.app", r.version));
    if new_app.exists() {
        let _ = fs::remove_dir_all(&new_app);
    }
    fs::rename(&found, &new_app).map_err(|e| format!("stage app: {e}"))?;
    let _ = fs::remove_dir_all(&extract);
    let _ = fs::remove_file(part);

    let current = mac_app_bundle()?;
    let parent = current.parent().ok_or("invalid app location")?;
    let target_app = if dir_writable(parent) {
        current
    } else {
        let home = std::env::var("HOME").map_err(|_| "HOME is not set")?;
        let fallback = PathBuf::from(home).join("Applications").join("Mystify.app");
        fs::create_dir_all(fallback.parent().unwrap_or(Path::new("/Applications")))
            .map_err(|e| format!("Applications folder: {e}"))?;
        fallback
    };
    let script_dir = work.join(format!("helper-{}", unique_suffix()));
    fs::create_dir_all(&script_dir).map_err(|e| format!("updates folder: {e}"))?;
    let script = script_dir.join("update.sh");
    let content = mac_update_script(std::process::id(), &new_app, &target_app, &script_dir);
    fs::write(&script, content).map_err(|e| format!("write updater helper: {e}"))?;
    Ok(StagedInstall::MacApp {
        new_app,
        target_app,
        script_dir,
    })
}

#[cfg(target_os = "android")]
fn stage_update(
    _r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let apk = update_dir().join("Mystify.apk");
    fs::rename(part, &apk).map_err(|e| format!("stage update: {e}"))?;
    Ok(StagedUpdate { install: StagedInstall::Apk(apk), cleanup: true })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos", target_os = "android")))]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, desktop) = finalize_update(r, part)?;
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn: target.clone(),
            user_desktop: desktop,
        },
        cleanup: true,
    })
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn stage_update(
    _r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, user_desktop) = finalize_update(_r, part)?;
    let spawn = target.clone();
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn,
            user_desktop,
        },
        cleanup: true,
    })
}

#[cfg(target_os = "macos")]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    Ok(StagedUpdate {
        install: finalize_update(r, part)?,
        cleanup: true,
    })
}

/// Files that are gone once this is.
struct Scrap(Vec<PathBuf>);
impl Drop for Scrap {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

fn download_update(r: &UpdateRelease, progress: &DownloadProgress) -> Result<StagedUpdate, String> {
    #[cfg(target_os = "android")]
    {
        let part = update_dir().join(format!("{}.{}.part", r.asset, unique_suffix()));
        let _scrap = Scrap(vec![part.clone()]);
        download_to_part(&adapted::Part { url: r.url.clone(), size: r.size, sha256: r.sha256.clone() }, &part, progress, 0)?;
        return stage_update(r, &part, progress);
    }
    #[cfg(not(target_os = "android"))]
    download_program(r, progress)
}

#[cfg(not(target_os = "android"))]
fn download_program(r: &UpdateRelease, progress: &DownloadProgress) -> Result<StagedUpdate, String> {
    let part = |what: &str| update_dir().join(format!("{}.{what}.{}.part", r.asset, unique_suffix()));
    let (official, change, made) = (part("official"), part("change"), part("new"));
    let _scrap = Scrap(vec![official.clone(), change.clone(), made.clone()]);
    let kept = adapted::official_copy(&r.version);
    if r.official > 0 {
        let whole = adapted::Part { url: r.url.clone(), size: r.official, sha256: r.sha256.clone() };
        download_to_part(&whole, &official, progress, 0)?;
        // Kept, so that the official app can be brought back.
        kept.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::copy(&official, &kept)).map_err(|e| format!("keep the official version: {e}"))?;
    }
    if adapted::sum_of(&kept).is_none_or(|sum| sum != r.sha256) {
        return Err(tr("Update checksum mismatch").into());
    }
    download_to_part(&r.change, &change, progress, r.official)?;
    adapted::apply(&kept, &change, &made)?;
    if adapted::sum_of(&made).is_none_or(|sum| sum != r.result) {
        return Err(tr("Update checksum mismatch").into());
    }
    stage_update(r, &made, progress)
}

#[cfg(target_os = "linux")]
fn write_user_desktop(exe: &Path) {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        });
    let Some(base) = base else { return };
    let dir = base.join("applications");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let exec = exe.to_string_lossy().replace('"', "\\\"");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Mystify\nComment=Independent Spotify client\nExec=\"{exec}\"\nIcon=mystify\nTerminal=false\nCategories=AudioVideo;Audio;Player;\n"
    );
    let _ = fs::write(dir.join("mystify.desktop"), text);
}

fn prune_previous() {
    prune_stale_parts(&update_dir());
    // Backups are next to the .AppImage, not inside the mount.
    #[cfg(target_os = "linux")]
    if let Some(app) = own_appimage() {
        return prune_backups(&app);
    }
    if let Ok(exe) = std::env::current_exe() {
        prune_backups(&exe)
    }
}

/// Removes abandoned `.part` download files left behind after an abrupt crash or power loss.
fn prune_stale_parts(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let stale = Duration::from_secs(60 * 60);
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str() else { continue };
        if !name.ends_with(".part") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= stale);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn prune_backups(exe: &Path) {
    let Some(dir) = exe.parent() else { return };
    let Some(name) = exe.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let prefix = format!("{name}.");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str() else { continue };
        let own_backup = name.starts_with(&prefix) && (name.ends_with(".previous") || name.ends_with(".update"));
        let legacy_backup = name.to_ascii_lowercase().starts_with("stopify.exe.") && name.ends_with(".previous");
        if own_backup || legacy_backup {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl StagedUpdate {
    fn install(&mut self) -> Result<(), String> {
        match &self.install {
            #[cfg(target_os = "android")]
            StagedInstall::Apk(apk) => {
                android::install(apk);
                self.cleanup = false;
                Ok(())
            }
            StagedInstall::ReplaceExe {
                stage,
                target,
                spawn,
                user_desktop,
            } => {
                let backup = target.with_file_name(format!(
                    "{}.{}.previous",
                    target
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Mystify"),
                    unique_suffix()
                ));
                if target.exists() {
                    fs::rename(target, &backup).map_err(|e| format!("replace old version: {e}"))?;
                }
                if let Err(e) = fs::rename(stage, target) {
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("install update: {e}"));
                }
                if let Err(e) = std::process::Command::new(spawn)
                    .arg("--replace-instance")
                    .spawn()
                {
                    let _ = fs::remove_file(target);
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("launch updated version: {e}"));
                }
                #[cfg(target_os = "linux")]
                if *user_desktop {
                    write_user_desktop(target);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = user_desktop;
                self.cleanup = false;
                Ok(())
            }
            StagedInstall::MacApp {
                new_app,
                target_app,
                script_dir,
            } => {
                let script = script_dir.join("update.sh");
                std::process::Command::new("/bin/sh")
                    .arg(&script)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("launch updater helper: {e}"))?;
                self.cleanup = false;
                let _ = (new_app, target_app);
                Ok(())
            }
        }
    }
}

struct Transfer {
    progress: Arc<DownloadProgress>,
    rx: Receiver<Result<StagedUpdate, String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    Quiet,
    Offer,
    Download,
}

type CheckResult = Result<Option<UpdateRelease>, String>;

struct PendingCheck {
    kind: CheckKind,
    rx: Receiver<CheckResult>,
}

#[derive(Default)]
pub struct Updater {
    #[cfg(test)]
    simulated_update: Option<CheckResult>,
    check: Option<PendingCheck>,
    available: Option<UpdateRelease>,
    offer: Option<UpdateRelease>,
    transfer: Option<Transfer>,
    ready: Option<StagedUpdate>,
    /// The new version has started and takes over once this one is gone.
    pub installed: bool,
    failed: Option<String>,
    status: String,
    opened: f64,
    closing_at: Option<f64>,
    restarting: bool,
}

impl Drop for Updater {
    fn drop(&mut self) {
        if let Some(t) = &self.transfer {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Updater {
    /// Quietly checks GitHub Releases once on startup. Never auto-downloads or pops open a modal;
    /// if a newer release exists, it surfaces as a dismissible button in the sidebar.
    pub fn check_quiet(&mut self) {
        if self.checking() || self.offer.is_some() || self.available.is_some() || self.transfer.is_some() || self.restarting {
            return;
        }
        self.begin_check(CheckKind::Quiet);
    }

    /// Updates are no longer wanted.
    pub fn forget(&mut self) {
        self.check = None;
        self.available = None
    }

    /// The sidebar, Settings and the app menu all ask GitHub for the current release.
    pub fn check_now(&mut self) {
        if self.offer.is_some() || self.transfer.is_some() || self.restarting {
            return;
        }
        self.available = None;
        if let Some(check) = &mut self.check {
            check.kind = CheckKind::Offer;
        } else {
            self.begin_check(CheckKind::Offer);
        }
    }

    #[cfg(test)]
    pub(crate) fn simulate_update(&mut self, version: Option<&str>) {
        self.simulated_update = Some(Ok(version.map(|version| UpdateRelease {
            version: version.into(),
            asset: asset_name(version),
            size: 40_000_000,
            living: "9.0.0".into(),
            notes: if cfg!(feature = "lab") && version == "99.0.0" { ["Um verso repetido usa a mesma tradução de quando apareceu antes, mesmo que venha sozinho.", "Fundo mais leve."].map(Into::into).into() } else { Vec::new() },
            ..Default::default()
        })));
    }

    fn begin_check(&mut self, kind: CheckKind) {
        self.failed = None;
        let (tx, rx) = mpsc::channel();
        self.check = Some(PendingCheck { kind, rx });
        #[cfg(test)]
        if let Some(result) = self.simulated_update.take() {
            tx.send(result).unwrap();
            return;
        }
        std::thread::spawn(move || {
            if kind != CheckKind::Download {
                prune_previous();
            }
            let _ = tx.send(fetch_latest(kind == CheckKind::Download));
        });
    }

    /// What is new, for the buttons that open it, unless dismissed or already open.
    /// The second name tells versions apart.
    pub fn banner_version(&self, dismissed: &str) -> Option<(String, String)> {
        if self.offer.is_some() || self.transfer.is_some() || self.ready.is_some() || self.restarting {
            return None;
        }
        self.available
            .as_ref()
            .map(|r| (r.short(), format!("{}+{}", r.version, r.living)))
            .filter(|(_, id)| id != dismissed)
    }

    pub fn visible(&self) -> bool {
        self.offer.is_some() && self.closing_at.is_none()
    }

    pub fn checking(&self) -> bool {
        self.check.is_some()
    }

    pub fn restarting(&self) -> bool {
        self.restarting
    }

    pub fn summary(&self) -> String {
        if self.checking() {
            return tr("Checking for updates…").into();
        }
        if let Some(t) = &self.transfer {
            let total = self.offer.as_ref().map_or(1, |r| r.size.max(1));
            let pct = (t.progress.bytes.load(Ordering::Relaxed) as f32 / total as f32 * 100.)
                .clamp(0., 100.);
            return tf(
                "Downloading update… {pct}%",
                &[("pct", &format!("{pct:.0}"))],
            );
        }
        if self.ready.is_some() {
            return tr("Update ready to install").into();
        }
        if self.failed.is_some() {
            return tr("Couldn’t update. Try again.").into();
        }
        if let Some(r) = &self.available {
            return tf("Update available: Mystify {version}", &[("version", &r.named())]);
        }
        if self.status.is_empty() {
            format!("Mystify {}", adapted::named(CURRENT_VERSION, adapted::VERSION))
        } else {
            self.status.clone()
        }
    }

    pub fn dismiss(&mut self, now: f64) {
        if self.offer.is_none() || self.closing_at.is_some() {
            return;
        }
        // A late reply must not start a download after the sheet has closed.
        self.check = None;
        if let Some(t) = self.transfer.take() {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.ready = None;
        self.failed = None;
        self.status.clear();
        self.closing_at = Some(now);
    }

    fn start_download(&mut self, release: UpdateRelease) {
        if self.transfer.is_some() || self.ready.is_some() {
            return;
        }
        self.failed = None;
        let progress = Arc::new(DownloadProgress {
            bytes: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let p = progress.clone();
        std::thread::spawn(move || {
            let _ = tx.send(download_update(&release, &p));
        });
        self.transfer = Some(Transfer { progress, rx });
    }

    /// Returns a download only when the latest release still matches the confirmed offer.
    fn poll_check(&mut self, ctx: &mut Context) -> Option<UpdateRelease> {
        let check = self.check.as_ref()?;
        let result = match check.rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(120));
                return None;
            }
            Err(TryRecvError::Disconnected) => Err(tr("update check stopped").into()),
        };
        let kind = check.kind;
        self.check = None;
        match result {
            Ok(Some(release)) => {
                self.available = Some(release.clone());
                // The sheet may have stayed open across releases. Go to the last one at once, not to
                // one whose files may even be gone.
                if kind == CheckKind::Download && self.offer.is_some() {
                    self.offer = Some(release.clone());
                    return Some(release);
                }
                if kind != CheckKind::Quiet {
                    self.offer = Some(release);
                    self.opened = ctx.time;
                }
            }
            Ok(None) => {
                self.available = None;
                self.offer = None;
                if kind != CheckKind::Quiet {
                    self.status = tr("No new updates").into();
                    ctx.toast(Some(Icon::Check), &self.status);
                }
            }
            Err(e) if kind != CheckKind::Quiet => {
                self.available = None;
                self.status = tr("Couldn’t check for updates").into();
                if kind == CheckKind::Download {
                    self.failed = Some(e);
                } else {
                    ctx.toast(Some(Icon::Warning), &self.status);
                }
            }
            Err(_) => {}
        }
        None
    }

    pub fn show(&mut self, ctx: &mut Context, reduce: bool) -> bool {
        let now = ctx.time;
        #[cfg(target_os = "android")]
        if android::refused().is_some() {
            ctx.toast(Some(Icon::Warning), tr("Couldn’t install the update"))
        }
        if let Some(release) = self.poll_check(ctx) {
            self.start_download(release);
        }
        // Poll the active download.
        if self.transfer.is_some() {
            let polled = match self.transfer.as_ref().unwrap().rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(tr("update download stopped").to_string()))
                }
            };
            match polled {
                None => ctx.request_repaint_after(Duration::from_millis(50)),
                Some(result) => {
                    self.transfer = None;
                    match result {
                        Ok(staged) => {
                            self.ready = Some(staged);
                            self.failed = None;
                            self.status = tr("Update ready to install").into();
                        }
                        Err(e) => {
                            self.failed = Some(e);
                            self.status = tr("Couldn’t download the update").into();
                        }
                    }
                }
            }
        }
        if self.offer.is_none() {
            return false;
        }
        let open = self.closing_at.is_none();
        let t = if reduce {
            if open {
                1.
            } else {
                0.
            }
        } else if let Some(start) = self.closing_at {
            (1. - stage::phase(now, start, 0.20)).clamp(0., 1.)
        } else {
            stage::phase(now, self.opened, 0.24)
        };
        if !open && t <= 0.001 {
            self.offer = None;
            self.closing_at = None;
            self.failed = None;
            self.ready = None;
            self.status.clear();
            return false;
        }
        if t < 1. {
            ctx.request_repaint();
        }
        let release = self.offer.as_ref().unwrap();
        let screen = ctx.screen;
        let width = 440f32.min(screen.width() - 24.);
        // As tall as what there is to tell, and it scrolls where the window is small.
        let news: Vec<_> = release.notes.iter().map(|n| ctx.text.layout(n, &TextStyle::new(14.).wrap(width - 52. - 16.))).collect();
        let tall = news.iter().map(|l| l.size.y + 8.).sum::<f32>();
        let room = tall.min(screen.height() - 360.).clamp(0., 240.);
        let more = 34. + if tall > 0. { room + 44. } else { 0. };
        let area = Rect::from_center_size(screen.center(), vec2(width, 260. + more));
        let layer = ctx.layer(Id::new("update-modal-scrim"), Order::Modal);
        ctx.interact(
            Id::new("update-modal-block"),
            screen,
            screen,
            layer,
            Sense::Click,
        );
        {
            let mut p = ctx.painter(layer, screen);
            if !reduce && t > 0.01 {
                p.blur(screen, 0., 16. * t);
            }
            p.fill(screen, 0., Color::black(0.48 * t));
        }
        let panel_rect = area.scale_from_center(1. - 0.05 * (1. - t), 1. - 0.05 * (1. - t));
        let mut clicked_primary = false;
        let mut clicked_secondary = false;
        let checking = self.checking();
        let downloading = self.transfer.is_some();
        let ready = self.ready.is_some();
        let failed = self.failed.is_some();
        if open && !downloading && ctx.input.take_key(Key::Escape) {
            clicked_secondary = true;
        }
        let fraction = self
            .offer
            .as_ref()
            .map(|r| {
                self.transfer.as_ref().map_or(0., |t| {
                    (t.progress.bytes.load(Ordering::Relaxed) as f32 / r.size.max(1) as f32)
                        .clamp(0., 1.)
                })
            })
            .unwrap_or(0.);
        let paused = self
            .transfer
            .as_ref()
            .is_some_and(|t| t.progress.paused.load(Ordering::Relaxed));
        Panel::new(("update-modal", self.opened.to_bits()), panel_rect)
            .presence(t)
            .order(Order::Popup)
            .padding(26.)
            .corner(30.)
            .show(ctx, |ui| {
                ui.opacity = t;
                let a = ui.available();
                if ui.ctx.theme.flat.is_some() {
                    ui.painter().stroke(a.expand(26.), 8., 1., Color::white(0.08));
                }
                center(
                    ui,
                    sub(a, 0., 2., a.width(), 36.),
                    tr("Update Available"),
                    25.,
                    Weight::Bold,
                    WHITE,
                );
                let detail = if checking {
                    tr("Checking for updates…").into()
                } else if downloading {
                    format!(
                        "{}  ·  {:.0}%",
                        if paused {
                            tr("Paused")
                        } else {
                            tr("Downloading update")
                        },
                        fraction * 100.
                    )
                } else if ready {
                    tf(
                        "Mystify {version}  ·  Download complete",
                        &[("version", &release.version)],
                    )
                } else if failed {
                    self.status.clone()
                } else {
                    format!("{:.1} MB", release.size as f64 / 1_000_000.)
                };
                center(
                    ui,
                    sub(a, 0., 40., a.width(), 22.),
                    &detail,
                    14.,
                    Weight::Medium,
                    MUTED,
                );
                let step = |now: &str, next: &str| if now == next { now.to_owned() } else { format!("{now} → {next}") };
                let both = format!(
                    "Mystify {}   ·   {} {}",
                    step(CURRENT_VERSION, &release.version),
                    tr("Living lyrics"),
                    step(adapted::VERSION, &release.living)
                );
                center(ui, sub(a, 0., 66., a.width(), 22.), &both, 14., Weight::Semibold, WHITE);
                if tall > 0. {
                    text(ui, sub(a, 0., 100., a.width(), 22.), tr("What’s new"), 14., Weight::Bold, WHITE);
                    ui.in_rect("update-notes", sub(a, 0., 126., a.width(), room), |ui| {
                        ScrollArea::new().id("notes").height(room).show(ui, |ui| {
                            ui.spacing = 0.;
                            for l in &news {
                                let line = row(ui, l.size.y + 8.);
                                ui.painter().fill(rect(line.left() + 2., line.top() + 8., 5., 5.), Corner::Capsule, accent_color());
                                ui.painter().text(vec2(line.left() + 16., line.top()), l, text_color())
                            }
                        })
                    });
                }
                let a = sub(a, 0., more, a.width(), a.height() - more);
                let primary_label = if checking {
                    tr("Checking for updates…")
                } else if downloading {
                    if paused {
                        tr("Resume")
                    } else {
                        tr("Pause")
                    }
                } else if ready {
                    tr("Update & Restart")
                } else if failed {
                    tr("Try Again")
                } else {
                    tr("Update Now")
                };
                clicked_primary = ui.add_enabled(!checking, |ui| {
                    update_primary(
                        ui,
                        sub(a, 0., 84., a.width(), 50.),
                        primary_label,
                        checking || downloading,
                        fraction,
                        paused,
                    )
                });
                let secondary = if checking || downloading {
                    tr("Cancel")
                } else {
                    tr("Not Now")
                };
                clicked_secondary |=
                    update_secondary(ui, sub(a, 0., 146., a.width(), 46.), secondary);
            });
        if clicked_primary && open {
            if let Some(t) = &self.transfer {
                let now_paused = !t.progress.paused.load(Ordering::Relaxed);
                t.progress.paused.store(now_paused, Ordering::Relaxed);
            } else if self.ready.is_some() {
                let mut staged = self.ready.take().unwrap();
                match staged.install() {
                    // The question of Android comes up over the app, which goes on if it is refused.
                    Ok(()) if cfg!(target_os = "android") => self.dismiss(now),
                    Ok(()) => {
                        self.available = None;
                        self.offer = None;
                        self.installed = true;
                        self.restarting = true;
                        ctx.host_commands
                            .push(rust_glass::context::HostCommand::Close);
                    }
                    Err(e) => {
                        drop(staged);
                        self.failed = Some(e);
                        self.status = tr("Couldn’t install the update").into();
                    }
                }
            } else {
                self.begin_check(CheckKind::Download);
            }
            ctx.request_repaint();
        }
        if clicked_secondary && open {
            self.dismiss(now);
            ctx.request_repaint();
        }
        true
    }
}

pub(super) fn update_primary(
    ui: &mut Ui,
    slot: Rect,
    label: &str,
    downloading: bool,
    progress: f32,
    paused: bool,
) -> bool {
    let id = ui.make_id("update-primary");
    let t = ui
        .ctx
        .animate_bool(id.with("collapse"), downloading, Tuning::new(0.32, 1.0))
        .clamp(0., 1.);
    let side = slot.height();
    let r = Rect::from_center_size(
        slot.center(),
        vec2(slot.width() + (side - slot.width()) * t, side - 2. * t),
    );
    let response = ui.interact(id, r, Sense::Click);
    if ui.enabled {
        ui.ctx.focusable(id);
    }
    if let Some(n) = ui.access(id, Role::Button, r) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let f = ui
        .ctx
        .animate(id.with("progress"), progress, Tuning::new(0.18, 1.0))
        .clamp(0., 1.);
    let a = slot.center();
    let angle = if ui.ctx.theme.reduce_motion {
        0.
    } else {
        ui.ctx.time as f32 * 5.
    };
    if downloading && !paused && progress == 0. && !ui.ctx.theme.reduce_motion {
        ui.ctx.request_repaint();
    }
    let body = r.shrink(press * 1.5);
    let flat = ui.ctx.theme.flat.is_some();
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let fg = theme.button_active_color.unwrap_or(Color::WHITE).fade(op);
    let hover_tint = |c: Color| {
        if flat && c.luma() > 0.85 {
            c.lerp(Color::hex(0xe2e2e2), hover * 0.6)
        } else {
            c.lerp(Color::white(c.a), hover * 0.14)
        }
    };
    {
        let mut p = ui.painter();
        if t < 0.98 {
            let default_base = Color::hex(0x4f95ff).lerp(Color::hex(0x6cb2ff), hover);
            let default_bottom = Color::hex(0x2f70f2).lerp(Color::hex(0x4e92ff), hover);
            let base = theme
                .button_active_bg
                .map(hover_tint)
                .unwrap_or(default_base)
                .fade(op);
            let bottom = theme
                .button_active_bg_bottom
                .or(theme.button_active_bg)
                .map(hover_tint)
                .unwrap_or(default_bottom)
                .fade(op);
            if !flat {
                let glow = if base.luma() < 0.85 {
                    theme
                        .button_active_bg
                        .unwrap_or(Color::hex(0x3f7dff))
                        .fade((0.28 + 0.12 * hover) * (1. - t) * op)
                } else {
                    Color::black(0.22 * (1. - t) * op)
                };
                p.shadow(body, Corner::Capsule, 15., glow);
            }
            p.gradient(body, Corner::Capsule, base, bottom, vec2(0.15, 1.));
            if flat {
                if let Some(border) = theme.button_border.filter(|b| b.a > 0.) {
                    p.stroke(body, Corner::Capsule, 1., border.fade(op));
                }
            } else {
                let border = theme
                    .button_border
                    .unwrap_or_else(|| Color::white(0.18 * (1. - t)))
                    .fade(op);
                p.stroke(body, Corner::Capsule, 1., border);
            }
        }
        if t > 0.01 {
            let c = Color::white(t);
            let track = Color::white(0.20 * t);
            p.arc(a, 18., 3.4, 0., std::f32::consts::TAU, track, track);
            if downloading && progress == 0. && !paused {
                p.arc(a, 18., 3.4, angle, 1.5, Color::TRANSPARENT, c);
            } else {
                p.arc(
                    a,
                    18.,
                    3.4,
                    -std::f32::consts::FRAC_PI_2,
                    f * std::f32::consts::TAU,
                    c,
                    c,
                );
                let icon = if paused { Icon::Play } else { Icon::Pause };
                p.icon(a, 16., icon, c);
            }
        }
    }
    if t < 0.6 {
        let alpha = ((0.6 - t) / 0.6).clamp(0., 1.);
        center(
            ui,
            body.shrink2(vec2(14., 0.)),
            label,
            16.5,
            Weight::Bold,
            fg.fade(alpha),
        );
    }
    ui.focus_ring(id, r, Corner::Capsule);
    response.clicked()
}

pub(super) fn update_secondary(ui: &mut Ui, slot: Rect, label: &str) -> bool {
    let id = ui.make_id("update-secondary");
    let response = ui.interact(id, slot, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, slot) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let body = slot.shrink(press * 1.5);
    let flat = ui.ctx.theme.flat.is_some();
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let (top, bottom, border, fg) = if flat {
        let fill = Color::white(0.09 + 0.07 * hover).fade(op);
        let border = Color::white(0.14 + 0.10 * hover).fade(op);
        let fg = theme.button_color.unwrap_or_else(text_color).fade(op);
        (fill, fill, border, fg)
    } else {
        let base_top = theme
            .button_bg
            .unwrap_or_else(|| Color::white(0.13 + 0.07 * hover));
        let base_bottom = theme
            .button_bg_bottom
            .or(theme.button_bg)
            .unwrap_or_else(|| Color::white(0.085 + 0.06 * hover));
        let (top, bottom) = if let Some(hov) = theme.button_hover_bg {
            (base_top.lerp(hov, hover), base_bottom.lerp(hov, hover))
        } else {
            (base_top, base_bottom)
        };
        let border = theme
            .button_border
            .unwrap_or_else(|| Color::white(0.12 + 0.08 * hover))
            .fade(op);
        let fg = theme
            .button_color
            .unwrap_or_else(|| Color::WHITE.fade(0.94))
            .fade(op);
        (top.fade(op), bottom.fade(op), border, fg)
    };
    let mut p = ui.painter();
    p.gradient(body, Corner::Capsule, top, bottom, vec2(0.15, 1.));
    p.stroke(body, Corner::Capsule, 1., border);
    drop(p);
    center(
        ui,
        body.shrink2(vec2(14., 0.)),
        label,
        15.5,
        Weight::Semibold,
        fg,
    );
    ui.focus_ring(id, slot, Corner::Capsule);
    response.clicked()
}

fn strip_pr_refs(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        if let Some(rel_close) = rest[open + 1..].find(')') {
            let inside = &rest[open + 1..open + 1 + rel_close];
            let is_ref = inside.contains('#')
                && inside
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '#' | ',' | ' ' | '/'));
            if is_ref {
                out.push_str(rest[..open].trim_end());
                rest = &rest[open + 1 + rel_close + 1..];
                continue;
            }
        }
        out.push_str(&rest[..open + 1]);
        rest = &rest[open + 1..];
    }
    out.push_str(rest);
    out
}

fn clean_release_line(line: &str) -> String {
    let cleaned = line.replace('`', "").replace("**", "");
    strip_pr_refs(&cleaned).trim().to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangelogLine {
    text: String,
    nested: bool,
}

fn parse_changelog(markdown: &str) -> Vec<ChangelogLine> {
    let mut out: Vec<ChangelogLine> = Vec::new();
    let mut skip_nested = false;
    for raw in markdown.lines().take_while(|line| *line != "## Downloads") {
        if let Some(rest) = raw.strip_prefix("- ") {
            skip_nested = !cfg!(windows) && rest.starts_with("Windows:");
            if skip_nested {
                continue;
            }
            let text = clean_release_line(rest);
            if !text.is_empty() {
                out.push(ChangelogLine { text, nested: false });
            }
            continue;
        }
        let trimmed = raw.trim_start();
        let indent = raw.len() - trimmed.len();
        if indent > 0 {
            if let Some(rest) = trimmed.strip_prefix("- ") {
                if skip_nested {
                    continue;
                }
                let text = clean_release_line(rest);
                if !text.is_empty() {
                    if let Some(prev) = out.last_mut().filter(|p| !p.nested) {
                        if let Some(head) = prev.text.strip_suffix(':') {
                            prev.text = head.trim_end().to_owned();
                        }
                    }
                    out.push(ChangelogLine { text, nested: true });
                }
            }
        }
    }
    out
}

// Keep the full in-app changelog available offline, including for manual upgrades.
fn changelog_items() -> Vec<ChangelogLine> {
    let notes: HashMap<String, Vec<String>> = serde_json::from_str(include_str!("../../../LIVING_NOTES.json")).unwrap_or_default();
    let ours = notes.get(if i18n::current() == i18n::Language::Portuguese { "pt" } else { "en" });
    match ours.filter(|lines| !lines.is_empty()) {
        Some(lines) => lines.iter().map(|text| ChangelogLine { text: text.clone(), nested: false }).collect(),
        None => parse_changelog(include_str!("../../../RELEASE_NOTES.md")),
    }
}

/// Whether living lyrics are newer than at the last start. The first one has no news.
fn pending_living(dir: &Path) -> bool {
    let last = fs::read_to_string(dir.join("last-living")).ok();
    let _ = fs::write(dir.join("last-living"), adapted::VERSION);
    last.is_some_and(|old| version_newer(adapted::VERSION, old.trim()))
}

#[cfg(test)]
fn highlights() -> impl Iterator<Item = String> {
    changelog_items()
        .into_iter()
        .filter(|line| !line.nested)
        .take(3)
        .map(|line| line.text)
}

fn pending_news(dir: &Path, current: &str) -> bool {
    let path = dir.join("last-version");
    match fs::read_to_string(&path) {
        Ok(old) => version_newer(current, &old),
        // Versions through 0.1.2 saved preferences but no version marker.
        Err(_) if dir.join("interface.json").is_file() || dir.join("prefs.json").is_file() => true,
        Err(_) => {
            remember_version(dir, current);
            false
        }
    }
}

fn remember_version(dir: &Path, current: &str) {
    let tmp = dir.join(format!("last-version.{}.tmp", unique_suffix()));
    if fs::create_dir_all(dir)
        .and_then(|_| fs::write(&tmp, current))
        .and_then(|_| fs::rename(&tmp, dir.join("last-version")))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
    }
}

#[derive(Default)]
pub(super) struct News {
    opened: Option<f64>,
    closing: Option<f64>,
    pending: Option<PathBuf>,
}

impl News {
    pub fn startup() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let dir = user_data::data_dir();
        let living = pending_living(&dir);
        (pending_news(&dir, CURRENT_VERSION) || living).then_some(Self {
            pending: Some(dir),
            ..Self::default()
        })
    }

    pub fn open_now(now: f64) -> Self {
        Self {
            opened: Some(now),
            closing: None,
            pending: None,
        }
    }

    pub fn visible(&self) -> bool {
        self.opened.is_some()
    }

    pub fn show(&mut self, ctx: &mut Context) -> bool {
        let now = ctx.time;
        let open = *self.opened.get_or_insert(now);
        let t = if ctx.theme.reduce_motion {
            if self.closing.is_some() {
                return true;
            }
            1.
        } else if let Some(start) = self.closing {
            1. - stage::phase(now, start, 0.18)
        } else {
            stage::phase(now, open, 0.36)
        };
        if self.closing.is_some() && t <= 0.001 {
            return true;
        }
        if t < 1. || self.closing.is_some() {
            ctx.request_repaint();
        }
        let screen = ctx.screen;
        let layer = ctx.layer(Id::new("news-scrim"), Order::Modal);
        let top = chrome::top_inset(36.);
        let body = sub(screen, 0., top, screen.width(), screen.height() - top);
        ctx.interact(Id::new("news-block"), body, screen, layer, Sense::Click);
        let blur = !ctx.theme.reduce_motion && ctx.quality != Quality::Low;
        let mut p = ctx.painter(layer, screen);
        if blur && t > 0.01 {
            p.blur(body, 0., 6. * t);
        }
        p.fill(body, 0., Color::black(0.42 * t));
        drop(p);
        let mut done = ctx.input.take_key(Key::Escape)
            || ctx.input.take_key(Key::Enter)
            || ctx.input.take_key(Key::Space);
        let w = (screen.width() - 32.).clamp(340., 620.);
        let h = (screen.height() - 64.).clamp(380., 580.);
        let panel_rect = Rect::from_center_size(
            screen.center() + vec2(0., 15. * (1. - t)),
            vec2(w, h),
        );
        Panel::new("updated", panel_rect)
            .corner(36.)
            .padding(29.)
            .presence(t)
            .order(Order::Popup)
            .show(ctx, |ui| {
                let a = ui.available();
                welcome_header(
                    ui,
                    tr("Mystify updated"),
                    &tf("What’s new in {version}", &[("version", CURRENT_VERSION)]),
                    t,
                    false,
                );
                let list_top = 144.;
                let btn_h = 54.;
                let list_h = (a.height() - list_top - btn_h - 18.).max(80.);
                let list_rect = sub(a, 0., list_top, a.width(), list_h);
                let items = changelog_items();
                ui.in_rect("whats-new-list", list_rect, |ui| {
                    ScrollArea::new()
                        .id("whats-new-scroll")
                        .fade(8., 18.)
                        .show(ui, |ui| {
                            ui.spacing = 6.;
                            let top_w = (ui.available_width() - 40.).max(120.);
                            let sub_w = (ui.available_width() - 56.).max(120.);
                            let top_style = TextStyle::new(14.5).weight(Weight::Semibold).wrap(top_w);
                            let sub_style = TextStyle::new(13.5).weight(Weight::Regular).wrap(sub_w);
                            for (idx, line) in items.iter().enumerate() {
                                if !line.nested && idx > 0 {
                                    ui.space(6.);
                                }
                                if line.nested {
                                    let laid = ui.layout_text(&line.text, &sub_style);
                                    let row_h = laid.size.y.max(20.);
                                    let r = row(ui, row_h);
                                    ui.painter().fill(
                                        Rect::from_center_size(
                                            vec2(r.left() + 34., r.top() + 9.5),
                                            vec2(4.5, 4.5),
                                        ),
                                        Corner::Capsule,
                                        accent_color().fade(0.75),
                                    );
                                    ui.painter().text(
                                        vec2(r.left() + 46., r.top()),
                                        &laid,
                                        WHITE.fade(0.84),
                                    );
                                } else {
                                    let laid = ui.layout_text(&line.text, &top_style);
                                    let row_h = laid.size.y.max(22.);
                                    let r = row(ui, row_h);
                                    ui.painter().icon(
                                        vec2(r.left() + 14., r.top() + 10.5),
                                        16.,
                                        Icon::Check,
                                        accent_color(),
                                    );
                                    ui.painter().text(vec2(r.left() + 34., r.top()), &laid, WHITE);
                                }
                            }
                            ui.space(4.);
                        });
                });
                done |= update_primary(
                    ui,
                    sub(a, 0., a.height() - btn_h, a.width(), btn_h),
                    tr("OK"),
                    false,
                    0.,
                    false,
                );
            });
        if let Some(dir) = self.pending.take() {
            remember_version(&dir, CURRENT_VERSION);
        }
        if done {
            self.closing.get_or_insert(now);
            ctx.request_repaint();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "queries the public list of versions"]
    fn check_public_release() {
        let latest = fetch_latest(false).expect("query Mystify releases");
        if let Some(release) = latest {
            assert!(version_newer(&release.version, CURRENT_VERSION) || version_newer(&release.living, adapted::VERSION));
        }
    }

    #[test]
    fn news_once_after_upgrade_only() {
        let dir = std::env::temp_dir().join(format!("mystify-news-{}", unique_suffix()));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(pending_news(&dir, "0.1.3"));
        assert_eq!(
            fs::read_to_string(dir.join("last-version")).unwrap(),
            "0.1.2"
        );
        remember_version(&dir, "0.1.3");
        assert!(!pending_news(&dir, "0.1.3"));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(!pending_news(&dir, "0.1.3"));
        fs::remove_file(dir.join("last-version")).unwrap();
        fs::write(dir.join("interface.json"), "{}").unwrap();
        assert!(pending_news(&dir, CURRENT_VERSION));
        remember_version(&dir, CURRENT_VERSION);
        assert!(!pending_news(&dir, CURRENT_VERSION));
        assert!(!version_newer("v0.9.10", "0.9.10"));
        assert!(!version_newer("0.9.10", "0.9.10"));
        assert!(version_newer("v0.9.11", "0.9.10"));
        fs::remove_dir_all(dir).unwrap();
        // The release workflow asks for the same.
        assert_eq!(include_str!("../../../RELEASE_NOTES.md").lines().next(), Some(&*format!("# Mystify {CURRENT_VERSION}")));
        assert!((1..=3).contains(&highlights().count()));
        assert!(serde_json::from_str::<HashMap<String, Vec<String>>>(include_str!("../../../LIVING_NOTES.json")).unwrap().contains_key("pt"));
        let full = changelog_items();
        assert!(full.len() >= highlights().count());
        assert!(full.iter().all(|l| !l.text.contains('`') && !l.text.contains("**")));
    }

    #[test]
    fn changelog_keeps_nested_details_and_cleans_headers() {
        let md = "\
# Mystify 0.6.11

## What's new

- **Performance (#35):**
  - Faster `SoftLimiter` peak scan (~100x faster).
  - Lower idle GPU wakeups.
- Single-line **fix** with `code` (#34, #37).

## Downloads
- Ignored download bullet
";
        let items = parse_changelog(md);
        assert_eq!(
            items,
            vec![
                ChangelogLine { text: "Performance".into(), nested: false },
                ChangelogLine { text: "Faster SoftLimiter peak scan (~100x faster).".into(), nested: true },
                ChangelogLine { text: "Lower idle GPU wakeups.".into(), nested: true },
                ChangelogLine { text: "Single-line fix with code.".into(), nested: false },
            ]
        );
    }

    #[test]
    fn compares_versions() {
        assert!(version_newer("v0.2.0", "0.1.0"));
        assert!(version_newer("0.2.10", "0.2.9"));
        assert!(!version_newer("v0.2.0", "0.2.0"));
        assert!(!version_newer("0.1.9", "0.2.0"));
        assert_eq!(parse_version("v1.2.3-beta"), (1, 2, 3));
    }

    #[test]
    fn manual_check_refreshes_a_release_found_at_startup() {
        let mut up = Updater::default();
        let mut ctx = Context::new();
        up.simulate_update(Some("99.0.0"));
        up.check_quiet();
        assert!(up.poll_check(&mut ctx).is_none());
        assert!(!up.visible(), "quiet discovery must not auto-open the sheet");
        assert_eq!(up.banner_version(""), Some(("99.0.0".into(), "99.0.0+9.0.0".into())));
        assert_eq!(up.banner_version("99.0.0+9.0.0"), None);

        up.simulate_update(Some("99.0.1"));
        up.check_now();
        assert!(up.checking(), "the startup result must not bypass the check");
        assert!(!up.visible());
        assert_eq!(up.banner_version(""), None);
        assert!(up.poll_check(&mut ctx).is_none());
        assert!(up.visible());
        assert_eq!(up.offer.as_ref().unwrap().version, "99.0.1");
        assert!(up.transfer.is_none());
        up.dismiss(1.);
        up.show(&mut ctx, true);
        assert_eq!(up.banner_version("99.0.0+9.0.0").map(|b| b.0), Some("99.0.1".into()));
    }

    #[test]
    fn manual_check_reuses_an_in_flight_startup_check() {
        let mut up = Updater::default();
        up.simulate_update(Some("99.0.1"));
        up.check_quiet();
        up.simulate_update(None);
        up.check_now();
        assert!(up.poll_check(&mut Context::new()).is_none());
        assert!(up.visible());
        assert!(up.simulated_update.is_some());
        assert!(up.transfer.is_none());
    }

    #[test]
    fn update_now_refreshes_an_old_offer_before_downloading() {
        use rust_glass::input::Event::*;
        let mut up = Updater::default();
        let mut ctx = Context::new();
        up.simulate_update(Some("98.0.0"));
        up.check_now();
        assert!(up.poll_check(&mut ctx).is_none());
        up.simulate_update(Some("98.0.1"));
        for events in [
            vec![],
            vec![PointerMoved(vec2(400., 322.))],
            vec![PointerDown],
            vec![PointerUp],
        ] {
            ctx.begin_frame(vec2(800., 600.), 1., ctx.time + 1. / 60., &events);
            up.show(&mut ctx, true);
            ctx.end_frame();
        }
        assert!(up.checking());
        assert_eq!(up.poll_check(&mut ctx).expect("the last one").asset, asset_name("98.0.1"));
        assert_eq!(up.offer.as_ref().unwrap().asset, asset_name("98.0.1"));

        up.simulate_update(Some("98.0.1"));
        up.begin_check(CheckKind::Download);
        let download = up.poll_check(&mut ctx).expect("confirmed the current offer");
        assert_eq!(download.asset, asset_name("98.0.1"));
    }

    #[test]
    fn failed_withdrawn_or_canceled_checks_never_download_the_old_offer() {
        let mut up = Updater::default();
        let mut ctx = Context::new();
        up.simulate_update(Some("99.0.0"));
        up.check_now();
        assert!(up.poll_check(&mut ctx).is_none());

        up.simulated_update = Some(Err("offline".into()));
        up.begin_check(CheckKind::Download);
        assert!(up.poll_check(&mut ctx).is_none());
        assert!(up.failed.is_some() && up.transfer.is_none());

        up.simulate_update(None);
        up.begin_check(CheckKind::Download);
        assert!(up.poll_check(&mut ctx).is_none());
        assert!(!up.visible() && up.transfer.is_none());
        assert_eq!(up.banner_version(""), None);

        up.simulate_update(Some("99.0.1"));
        up.check_now();
        assert!(up.poll_check(&mut ctx).is_none());
        up.simulate_update(Some("99.0.1"));
        up.begin_check(CheckKind::Download);
        up.dismiss(1.);
        assert!(up.poll_check(&mut ctx).is_none());
        assert!(!up.checking() && !up.visible() && up.transfer.is_none());
    }

    #[test]
    fn parses_sha256sums() {
        let h = "a".repeat(64);
        let text = format!(
            "{h}  Mystify-0.2.0-windows-x86_64.exe\n{}  *other.zip\n",
            "b".repeat(64)
        );
        assert_eq!(
            checksum_from_sums(&text, "Mystify-0.2.0-windows-x86_64.exe").as_deref(),
            Some(h.as_str())
        );
        assert_eq!(checksum_from_sums(&text, "other.zip"), Some("b".repeat(64)));
        assert_eq!(checksum_from_sums(&text, "missing"), None);
        assert_eq!(checksum_from_sums("nothex  x", "x"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_appimage_we_run_from_is_ours() {
        let dir = std::env::temp_dir().join(format!("mystify-appimage-{}", unique_suffix()));
        let (mount, other) = (dir.join("mount"), dir.join("other"));
        fs::create_dir_all(&mount).unwrap();
        fs::create_dir_all(&other).unwrap();
        let exe = mount.canonicalize().unwrap().join("usr/bin/Mystify");
        let app = dir.join("Mystify.AppImage");
        assert_eq!(appimage_of(&exe, app.clone(), &mount), Some(app.clone()));
        assert_eq!(appimage_of(&exe, app.clone(), &other), None);
        assert_eq!(appimage_of(&exe, app.clone(), Path::new("/")), None);
        assert_eq!(appimage_of(&exe, app, &dir.join("gone")), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backups_of_other_programs_stay() {
        let dir = std::env::temp_dir().join(format!("mystify-backups-{}", unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let app = dir.join("Mystify.AppImage");
        let old = dir.join("Mystify.AppImage.123.previous");
        let foreign = dir.join("Editor.AppImage.123.previous");
        for path in [&app, &old, &foreign] {
            fs::write(path, "x").unwrap();
        }
        prune_backups(&app);
        assert!(app.exists() && !old.exists() && foreign.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn asset_name_has_release_version() {
        let n = asset_name("0.2.0");
        assert!(n.contains("0.2.0"));
    }

    /// Runs the macOS helper with a stand-in for `open` and returns what is
    /// installed afterwards and how often it was opened.
    #[cfg(unix)]
    fn run_mac_helper(new: bool, old: bool, block_move: bool) -> (Option<String>, bool, usize) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("mystify it's-{}", unique_suffix()));
        let app = dir.join("Applications").join("Mystify.app");
        let staged = dir.join("Mystify-9.app");
        let helper = dir.join("helper");
        let bin = dir.join("bin");
        for d in [&helper, &bin] {
            fs::create_dir_all(d).unwrap();
        }
        for (path, on) in [(&staged, new), (&app, old)] {
            if on {
                fs::create_dir_all(path).unwrap();
                let version = if path == &app { "old" } else { "new" };
                fs::write(path.join("version"), version).unwrap();
            }
        }
        let tool = |name: &str, text: String| {
            let path = bin.join(name);
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        let log = dir.join("opened");
        tool("open", format!("#!/bin/sh\necho x >> {}\n", sh_quote(&log)));
        if block_move {
            // Moving the new app into place fails, everything else works.
            tool(
                "mv",
                "#!/bin/sh\ncase \"$1\" in *Mystify-9.app) exit 1;; esac\nexec /bin/mv \"$@\"\n"
                    .into(),
            );
        }
        let script = helper.join("update.sh");
        // No process has this number.
        fs::write(&script, mac_update_script(u32::MAX >> 1, &staged, &app, &helper)).unwrap();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let run = std::process::Command::new("/bin/sh")
            .arg(&script)
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(run.stderr.is_empty(), "{}", String::from_utf8_lossy(&run.stderr));
        let installed = fs::read_to_string(app.join("version")).ok();
        let left = fs::read_dir(dir.join("Applications")).map_or(0, |d| d.count());
        let opened = fs::read_to_string(&log).unwrap_or_default().lines().count();
        assert!(!helper.exists());
        let _ = fs::remove_dir_all(&dir);
        (installed, left == 1, opened)
    }

    #[cfg(unix)]
    #[test]
    fn mac_update_never_loses_the_installed_app() {
        let done = |v: &str| (Some(v.to_string()), true, 1);
        assert_eq!(run_mac_helper(true, true, false), done("new"));
        assert_eq!(run_mac_helper(true, false, false), done("new"));
        // The staged app is gone, or cannot be moved: the old one stays.
        assert_eq!(run_mac_helper(false, true, false), done("old"));
        assert_eq!(run_mac_helper(true, true, true), done("old"));
    }
}
