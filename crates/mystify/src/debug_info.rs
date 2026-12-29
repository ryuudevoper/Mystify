//! What a bug report needs to know about the build and the machine.
//!
//! The text ends up in public issues, so every field is listed here by hand: no account, paths,
//! host, device or song names, and no raw error texts.
use crate::{model::*, updater::CURRENT_VERSION, Desk};
use rust_glass::{prelude::*, winit::{raw_window_handle::{HasWindowHandle, RawWindowHandle}, window::Window}};
use mystify_player::PlayerState;

/// What each system has its own way to tell. `None` could not be read.
struct System {
    os: Option<String>,
    cpu: Option<String>,
    /// Memory in bytes: of the machine, free for new programs, and taken by Mystify.
    ram: Option<u64>,
    ram_available: Option<u64>,
    ram_used: Option<u64>,
    processes: Option<usize>,
}

/// `main (955ec14) 0.1.7 x86_64`
pub fn build() -> String {
    format!("{} {CURRENT_VERSION} {}", env!("MYSTIFY_BUILD"), std::env::consts::ARCH).trim_start().into()
}

fn known(fact: Option<impl ToString>) -> String {
    fact.map(|f| f.to_string()).filter(|f| !f.is_empty()).unwrap_or_else(|| "unknown".into())
}

fn visual_effects(extra: &Extras) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !extra.plain {
        parts.push("blurred artwork".into());
    }
    if extra.moving_background {
        parts.push("moving background".into());
    }
    if extra.desktop.on {
        parts.push(format!("desktop glass (blur {}, dim {}%)", extra.desktop.blur, extra.desktop.dim));
    }
    if extra.canvas {
        parts.push("canvas".into());
    }
    if extra.dynamic_accent {
        parts.push("dynamic accent".into());
    }
    if extra.custom_css {
        parts.push("custom CSS".into());
    }
    if extra.custom_background.is_some() {
        parts.push("custom background".into());
    }
    if extra.stage_visualizer {
        parts.push("stage visualizer".into());
    }
    if !extra.eq_no_spectrum {
        parts.push("EQ spectrum".into());
    }
    if let Some(blur) = extra.glass_blur {
        parts.push(format!("glass blur {blur:.0}"));
    }
    if let Some(opacity) = extra.glass_opacity {
        parts.push(format!("glass opacity {:.0}%", opacity * 100.0));
    }
    if parts.is_empty() {
        "none".into()
    } else {
        parts.join(", ")
    }
}

fn playback_state(audio: &PlayerState) -> &'static str {
    if audio.audio_loading {
        "loading"
    } else if audio.playing && !audio.paused {
        "playing"
    } else if audio.paused {
        "paused"
    } else {
        "idle"
    }
}

fn core_text(
    ctx: &Context,
    window: Option<&Window>,
    frame: &FrameInfo,
    extra: &Extras,
    audio: &PlayerState,
    include_tail_logs: bool,
) -> String {
    let s = system();
    let gib = |bytes: Option<u64>| known(bytes.map(|b| format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64)));
    let ms = |t: f32| format!("{t:.1} ms");
    let mut out = format!("**Mystify** {}\n\n", build());
    let mut line = |name: &str, value: String| out += &format!("- {name}: {value}\n");
    line("OS", known(s.os));
    if cfg!(target_os = "linux") {
        // The window knows better than XDG_SESSION_TYPE, which says Wayland for XWayland too.
        let session = match window.and_then(|w| w.window_handle().ok()).map(|h| h.as_raw()) {
            Some(RawWindowHandle::Wayland(_)) => Some("Wayland"),
            Some(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => Some("X11"),
            _ => None,
        };
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok().map(|d| d.chars().filter(|c| !c.is_control()).take(40).collect::<String>());
        line("Session", format!("{}, desktop {}", known(session), known(desktop)));
    }
    line("CPU", format!("{}, {} threads", known(s.cpu), known(std::thread::available_parallelism().ok())));
    let used = known(s.ram_used.map(|b| format!("{} MiB", b >> 20)));
    line("RAM", format!("{} total, {} available, {used} used by Mystify", gib(s.ram), gib(s.ram_available)));
    line("Processes", known(s.processes));
    let gpu = if ctx.software_renderer() {
        format!("{} (software renderer)", known(Some(&ctx.graphics)))
    } else {
        known(Some(&ctx.graphics))
    };
    line("GPU", gpu);
    let monitor = window.and_then(|w| w.current_monitor()).map(|m| {
        let hz = m.refresh_rate_millihertz().map(|r| format!("{:.2} Hz", r as f64 / 1000.));
        format!("{}x{}, {}", m.size().width, m.size().height, known(hz))
    });
    line("Screen", format!("{}, system scale {}", known(monitor), known(window.map(|w| format!("{:.0}%", w.scale_factor() * 100.)))));
    let focus = if ctx.input.focused { "focused" } else { "unfocused" };
    line("Window", format!("{}, {focus}", known(window.map(|w| {
        let state = if w.fullscreen().is_some() { "full screen" } else if w.is_maximized() { "maximized" } else { "windowed" };
        format!("{}x{}, {state}", w.inner_size().width, w.inner_size().height)
    }))));
    let mut preset = format!("{:?}, effective {:?}", extra.graphics, frame.gpu.quality);
    if extra.eco {
        preset.push_str(", eco");
    }
    if extra.reduce {
        preset.push_str(", reduce motion");
    }
    line("Graphics preset", preset);
    line("App zoom", format!("{:.0}%, {:.2} pixels per point in effect", extra.percent() as f32, ctx.pixels_per_point));
    line("Last frame", format!("UI {}, encode {}, GPU {}", ms(frame.last.ui_ms), ms(frame.last.encode_ms), known(frame.last.gpu_ms.map(ms))));
    line(
        "Peak frame (2s)",
        format!(
            "UI {}, encode {}, GPU {}, smoothed GPU {}",
            ms(frame.peak.ui_ms),
            ms(frame.peak.encode_ms),
            known(frame.peak.gpu_ms.map(ms)),
            known(frame.gpu.gpu_ms.map(ms)),
        ),
    );
    line(
        "Render stats",
        format!(
            "{} passes, {} shapes, {} glasses, redrawn {:.1} kpx, captured {:.1} kpx",
            frame.gpu.passes,
            frame.gpu.shapes,
            frame.gpu.glasses,
            frame.gpu.redrawn_px as f64 / 1000.0,
            frame.gpu.captured_px as f64 / 1000.0,
        ),
    );
    line("Visual effects", visual_effects(extra));
    let limit = if extra.eco { "Energy saver".into() } else { format!("{:?}", extra.frame_limit()) };
    let rate = (frame.interval_ms > 0.).then(|| format!("{:.0} fps", 1000. / frame.interval_ms));
    line("Frame rate", format!("{} in motion, limit {limit}", known(rate)));
    let backend = if audio.audio_backend.is_empty() { "nothing played yet" } else { audio.audio_backend };
    let device = if extra.output.is_some() { "chosen" } else { "default" };
    let mut audio_line = format!(
        "{backend}, {device} device, quality {}, state {}",
        extra.audio_quality.label(),
        playback_state(audio),
    );
    if !audio.format_label.is_empty() {
        audio_line.push_str(&format!(", format {}", audio.format_label));
    }
    if audio.sample_rate > 0 {
        audio_line.push_str(&format!(" ({} Hz)", audio.sample_rate));
    }
    audio_line.push_str(&format!(
        ", shuffle {}, repeat {:?}, EQ {}, crossfade {}, normalize {}",
        if audio.shuffle { "on" } else { "off" },
        audio.repeat,
        if extra.eq_enabled { "on" } else { "off" },
        if extra.crossfade { "on" } else { "off" },
        if !extra.no_normalize { "on" } else { "off" },
    ));
    line("Audio", audio_line);
    let skin = match extra.skin.unwrap_or_default() {
        Skin::Glass => "Liquid Glass",
        Skin::Spotify => "Mystify",
    };
    let theme = if extra.theme.is_empty() { "default" } else if crate::themes::find(&extra.theme).is_some() { &extra.theme } else { "custom" };
    line("Interface", format!("{skin}, theme {theme}"));
    line("Extensions", format!("{} enabled", extra.extensions.len()));
    let minutes = ctx.time as u64 / 60;
    line("Uptime", format!("{} h {} min", minutes / 60, minutes % 60));
    line("Playback errors", format!("{} since the start, now {}", audio.error_serial, audio.error.as_deref().map_or("none", friendly)));
    if include_tail_logs {
        let recent = crate::crash::recent_errors(5);
        if !recent.is_empty() {
            line("Recent errors", recent.join(" ; "));
        }
    }
    if let Some(crash) = crate::crash::last_crash_summary() {
        line("Last crash", crash);
    }
    out
}

/// Everything a bug report needs, as a Markdown list. Reads the system, so call it on a click only.
#[cfg(test)]
pub fn text(ctx: &Context, window: Option<&Window>, frame: &FrameInfo, extra: &Extras, audio: &PlayerState) -> String {
    core_text(ctx, window, frame, extra, audio, true)
}

impl Desk {
    /// Fast, privacy-safe summary of live UI and session state (no OS calls, no URIs/titles).
    fn session_summary(&self, ctx: &Context) -> String {
        let target = if self.remote_target().is_some() { "remote Connect" } else { "local" };
        let focus = if ctx.input.focused { "focused" } else { "unfocused" };
        let mut flags = Vec::new();
        if self.v.lyrics_open { flags.push("lyrics_open"); }
        if self.v.expanded { flags.push("expanded"); }
        if self.v.fullscreen { flags.push("fullscreen"); }
        if self.v.offline { flags.push("offline"); }
        let flags_text = if flags.is_empty() { "none".into() } else { flags.join(",") };
        format!(
            "route={}, pane={:?}, focus={focus}, target={target}, shuffle_mode={:?}, flags=[{flags_text}], pages={}, loading={}, page_errors={}, upcoming={}",
            self.route.kind_label(),
            self.v.pane,
            self.shuffle_mode(),
            self.pages.len(),
            self.loading.len(),
            self.errors.len(),
            self.audio.upcoming.len(),
        )
    }

    fn cache_summary(&self) -> String {
        let used = known(self.v.cache_bytes.map(|b| format!("{} MiB", b >> 20)));
        format!("{used} / {} MiB limit", self.prefs.audio_cache_limit_mb)
    }

    fn runtime_snapshot(&self, ctx: &Context, window: Option<&Window>, frame: &FrameInfo) -> String {
        let win = known(window.map(|w| {
            let state = if w.fullscreen().is_some() { "full screen" } else if w.is_maximized() { "maximized" } else { "windowed" };
            format!("{}x{} {state}", w.inner_size().width, w.inner_size().height)
        }));
        let gpu_last = known(frame.last.gpu_ms.map(|t| format!("{t:.1}ms")));
        let gpu_peak = known(frame.peak.gpu_ms.map(|t| format!("{t:.1}ms")));
        let format_info = if self.local.format_label.is_empty() { "none" } else { &self.local.format_label };
        let backend = if self.local.audio_backend.is_empty() { "none" } else { self.local.audio_backend };
        format!(
            "GPU={} (sw={}) | preset={:?} effective={:?} eco={} | window={win} | last=ui:{:.1}ms enc:{:.1}ms gpu:{gpu_last} | peak2s=ui:{:.1}ms enc:{:.1}ms gpu:{gpu_peak} | render=passes:{} shapes:{} glasses:{} redrawn:{:.1}kpx captured:{:.1}kpx | effects=[{}] | audio=state:{} backend:{backend} format:{format_info} | {} | cache={}",
            ctx.graphics,
            ctx.software_renderer(),
            self.extra.graphics,
            frame.gpu.quality,
            self.extra.eco,
            frame.last.ui_ms,
            frame.last.encode_ms,
            frame.peak.ui_ms,
            frame.peak.encode_ms,
            frame.gpu.passes,
            frame.gpu.shapes,
            frame.gpu.glasses,
            frame.gpu.redrawn_px as f64 / 1000.0,
            frame.gpu.captured_px as f64 / 1000.0,
            visual_effects(&self.extra),
            playback_state(&self.local),
            self.session_summary(ctx),
            self.cache_summary(),
        )
    }

    fn full_report(
        &self,
        ctx: &Context,
        window: Option<&Window>,
        frame: &FrameInfo,
        event_limit: usize,
        multiline_logs: bool,
    ) -> String {
        let mut out = core_text(ctx, window, frame, &self.extra, &self.local, !multiline_logs);
        out += &format!("- Session: {}\n", self.session_summary(ctx));
        out += &format!("- Cache: {}\n", self.cache_summary());
        if multiline_logs {
            let errors = crate::crash::recent_errors(16);
            if !errors.is_empty() {
                out.push_str("\n## Recent Errors\n");
                for err in errors {
                    out.push_str(&err);
                    out.push('\n');
                }
            }
            let events = crate::crash::recent_events(event_limit);
            if !events.is_empty() {
                out.push_str("\n## Recent Events\n");
                for ev in events {
                    out.push_str(&ev);
                    out.push('\n');
                }
            }
        } else {
            let events = crate::crash::recent_events(event_limit);
            if !events.is_empty() {
                out += &format!("- Recent events: {}\n", events.join(" ; "));
            }
        }
        out
    }

    /// Updates lightweight runtime telemetry and handles Settings debug/log actions.
    pub fn copy_debug_info(&mut self, ctx: &mut Context, window: Option<&Window>, frame: &FrameInfo) {
        if ctx.time >= 3.0
            && ctx.time - self.v.last_perf_log >= 10.0
            && (frame.last.gpu_ms.is_some_and(|g| g >= 25.0)
                || frame.last.ui_ms >= 25.0
                || frame.last.encode_ms >= 20.0)
        {
            self.v.last_perf_log = ctx.time;
            let gpu_ms = known(frame.last.gpu_ms.map(|t| format!("{t:.1}ms")));
            crate::crash::record(
                "perf",
                format!(
                    "ui={:.1}ms enc={:.1}ms gpu={gpu_ms} passes={} glasses={} redrawn={:.1}kpx captured={:.1}kpx focused={} route={} pane={:?} quality={:?} playing={}",
                    frame.last.ui_ms,
                    frame.last.encode_ms,
                    frame.gpu.passes,
                    frame.gpu.glasses,
                    frame.gpu.redrawn_px as f64 / 1000.0,
                    frame.gpu.captured_px as f64 / 1000.0,
                    ctx.input.focused,
                    self.route.kind_label(),
                    self.v.pane,
                    frame.gpu.quality,
                    self.local.playing && !self.local.paused,
                ),
            );
        }

        if self.v.last_snapshot_at == 0.0 || ctx.time - self.v.last_snapshot_at >= 5.0 {
            self.v.last_snapshot_at = ctx.time;
            crate::crash::set_runtime_snapshot(self.runtime_snapshot(ctx, window, frame));
        }

        if std::mem::take(&mut self.v.copy_debug_info) {
            let clipboard = self.full_report(ctx, window, frame, 10, false);
            let file_log = self.full_report(ctx, window, frame, 64, true);
            let _ = crate::crash::write_debug_log(&file_log);
            ctx.copy_text(clipboard);
            ctx.toast(Some(Icon::Copy), crate::i18n::tr("Debug info copied"))
        }

        if std::mem::take(&mut self.v.open_logs_folder) {
            let file_log = self.full_report(ctx, window, frame, 64, true);
            let _ = crate::crash::write_debug_log(&file_log);
            crate::crash::open_logs_folder();
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn system() -> System {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let field = |text: &str, key: &str| Some(text.lines().find_map(|l| l.strip_prefix(key))?.trim_matches([' ', '\t', ':', '"', '\'']).to_owned());
    let bytes = |text: &str, key: &str| Some(field(text, key)?.strip_suffix(" kB")?.parse::<u64>().ok()? * 1024);
    let memory = read("/proc/meminfo");
    System {
        os: Some(format!("{}, kernel {}", known(field(&read("/etc/os-release"), "PRETTY_NAME=")), known(Some(read("/proc/sys/kernel/osrelease").trim())))),
        cpu: field(&read("/proc/cpuinfo"), "model name"),
        ram: bytes(&memory, "MemTotal"),
        ram_available: bytes(&memory, "MemAvailable"),
        ram_used: bytes(&read("/proc/self/status"), "VmRSS"),
        processes: std::fs::read_dir("/proc").ok().map(|d| d.flatten().filter(|e| e.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit)).count()),
    }
}

#[cfg(windows)]
fn system() -> System {
    use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let key = |path: &str| windows_registry::LOCAL_MACHINE.open(path).ok();
    let os = key(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").and_then(|k| {
        let build = k.get_string("CurrentBuildNumber").ok()?;
        // The product name in the registry still says 10 on Windows 11.
        let name = if build.parse::<u32>().ok()? >= 22000 { 11 } else { 10 };
        Some(format!("Windows {name} {}, build {build}.{}", known(k.get_string("DisplayVersion").ok()), known(k.get_u32("UBR").ok())))
    });
    let cpu = key(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").and_then(|k| k.get_string("ProcessorNameString").ok());
    let mut all = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
    let mut own = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: both structs are as large as their `cb` says.
    let (all_read, own_read) = unsafe { (K32GetPerformanceInfo(&mut all, all.cb).as_bool(), K32GetProcessMemoryInfo(GetCurrentProcess(), &mut own, own.cb).as_bool()) };
    let pages = |n: usize| all_read.then_some(n as u64 * all.PageSize as u64);
    System {
        os,
        cpu: cpu.map(|c| c.trim().to_owned()),
        ram: pages(all.PhysicalTotal),
        ram_available: pages(all.PhysicalAvailable),
        ram_used: own_read.then_some(own.WorkingSetSize as u64),
        processes: all_read.then_some(all.ProcessCount as usize),
    }
}

#[cfg(target_os = "macos")]
fn system() -> System {
    use std::{ffi::CStr, ptr::null_mut};
    let sysctl = |name: &CStr| {
        let mut value = vec![0u8; 256];
        let mut len = value.len();
        // SAFETY: `len` is the size of the buffer, and the call puts the size of the value there.
        let read = unsafe { libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast(), &mut len, null_mut(), 0) } == 0;
        value.truncate(len);
        read.then_some(value)
    };
    let text = |name: &CStr| Some(CStr::from_bytes_until_nul(&sysctl(name)?).ok()?.to_str().ok()?.to_owned());
    let mut pids = vec![0i32; 1 << 15];
    // SAFETY: the size is that of the buffer. Without one the call only gives an estimate.
    let processes = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size_of_val(&pids[..]) as i32) };
    // SAFETY: the struct is plain numbers and the one that belongs to V0.
    let own = unsafe {
        let mut own: libc::rusage_info_v0 = std::mem::zeroed();
        (libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V0, (&raw mut own).cast()) == 0).then_some(own.ri_phys_footprint)
    };
    System {
        os: Some(format!("macOS {} ({})", known(text(c"kern.osproductversion")), known(text(c"kern.osversion")))),
        cpu: text(c"machdep.cpu.brand_string"),
        ram: sysctl(c"hw.memsize").and_then(|v| Some(u64::from_ne_bytes(v.try_into().ok()?))),
        // macOS has no such number, only page counts that everyone adds up differently.
        ram_available: None,
        ram_used: own,
        processes: usize::try_from(processes).ok().filter(|n| *n > 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn debug_info_names_nobody() {
        let extra = Extras {
            output: Some("pulseaudio:Zebediah's AirPods".into()),
            custom_background: Some(r"C:\Users\Zebediah\Pictures\SecretWallpaper.png".into()),
            desktop: crate::desktop::Preferences { on: true, dim: 50, blur: 8 },
            ..Default::default()
        };
        let audio = PlayerState {
            error: Some("local file /home/zebediah/Music/Secret.flac: not found".into()),
            error_serial: 1,
            playing: true,
            format_label: "Ogg Vorbis 320".into(),
            sample_rate: 44100,
            ..Default::default()
        };
        let text = text(&Context::new(), None, &FrameInfo::default(), &extra, &audio);
        println!("{text}");
        for private in ["zebediah", "airpods", "/home", "secret", "secretwallpaper", "spotify:user:"] {
            assert!(!text.to_lowercase().contains(private), "{private} in\n{text}");
        }
        assert!(text.contains("chosen device") && text.contains(friendly("local file")), "{text}");
        for section in [
            "- Peak frame (2s):",
            "- Render stats:",
            "- Visual effects:",
            "custom background",
            "desktop glass (blur 8, dim 50%)",
            "- Extensions:",
            "state playing",
            "Ogg Vorbis 320 (44100 Hz)",
        ] {
            assert!(text.contains(section), "missing {section} in\n{text}");
        }
    }
}
