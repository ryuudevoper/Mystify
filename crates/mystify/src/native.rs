//! Native platform services: folder picker and Canvas frame decoding.
//! Windows uses shell/Media Foundation; other desktops use desktop dialogs and
//! the cross-platform Canvas decoder (`canvas_codec`).
use super::Arc;

#[cfg(windows)]
use super::worker::{FPS, VH, VW};
#[cfg(windows)]
use windows::{
    core::Interface,
    Win32::{Media::MediaFoundation::*, System::Com::*, UI::Shell::*},
};

/// Asks with the first dialog tool of the desktop that is installed.
#[cfg(all(not(windows), not(target_os = "macos")))]
fn run_dialog(zenity: &[&str], kdialog: &[&str]) -> Option<String> {
    [("zenity", zenity), ("kdialog", kdialog)].into_iter().find_map(|(bin, args)| {
        let out = std::process::Command::new(bin).args(args).output().ok()?;
        printed_path(out)
    })
}

/// Asks with a `choose …` command of AppleScript.
#[cfg(target_os = "macos")]
fn run_dialog(choose: &str) -> Option<String> {
    let script = format!("POSIX path of ({choose})");
    let out = std::process::Command::new("osascript").args(["-e", &script]).output().ok()?;
    printed_path(out)
}

#[cfg(not(windows))]
fn printed_path(out: std::process::Output) -> Option<String> {
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !path.is_empty()).then_some(path)
}

#[cfg(windows)]
fn run_dialog(options: FILEOPENDIALOGOPTIONS) -> Option<String> {
    run_dialog_filtered(options, None)
}

#[cfg(windows)]
fn run_dialog_filtered(
    options: FILEOPENDIALOGOPTIONS,
    filter: Option<(&str, &str)>,
) -> Option<String> {
    let filter_owned = filter.map(|(n, s)| (n.to_string(), s.to_string()));
    // A fresh STA avoids inheriting a media worker's MTA.
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let _apt = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        if let Some((name, spec)) = filter_owned {
            let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let spec_w: Vec<u16> = spec.encode_utf16().chain(std::iter::once(0)).collect();
            let types = [Common::COMDLG_FILTERSPEC {
                pszName: windows::core::PCWSTR(name_w.as_ptr()),
                pszSpec: windows::core::PCWSTR(spec_w.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&types);
            let _ = dialog.SetFileTypeIndex(1);
        }
        dialog.Show(None).ok()?;
        let path = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    })
    .join()
    .ok()
    .flatten()
}

#[cfg(windows)]
fn run_multi_dialog_filtered(
    options: FILEOPENDIALOGOPTIONS,
    filter: Option<(&str, &str)>,
) -> Vec<String> {
    let filter_owned = filter.map(|(n, s)| (n.to_string(), s.to_string()));
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().is_err() {
            return Vec::new();
        }
        let _apt = Apartment;
        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(
            &FileOpenDialog,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return Vec::new();
        };
        if dialog
            .SetOptions(options | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .is_err()
        {
            return Vec::new();
        }
        if let Some((name, spec)) = filter_owned {
            let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let spec_w: Vec<u16> = spec.encode_utf16().chain(std::iter::once(0)).collect();
            let types = [Common::COMDLG_FILTERSPEC {
                pszName: windows::core::PCWSTR(name_w.as_ptr()),
                pszSpec: windows::core::PCWSTR(spec_w.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&types);
            let _ = dialog.SetFileTypeIndex(1);
        }
        if dialog.Show(None).is_err() {
            return Vec::new();
        }
        let Ok(items) = dialog.GetResults() else {
            return Vec::new();
        };
        let count = items.GetCount().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(item) = items.GetItemAt(i) {
                if let Ok(path) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(text) = path.to_string() {
                        out.push(text);
                    }
                    CoTaskMemFree(Some(path.0.cast()));
                }
            }
        }
        out
    })
    .join()
    .unwrap_or_default()
}

pub fn pick_folder() -> Option<String> {
    #[cfg(windows)]
    return run_dialog(FOS_PICKFOLDERS);
    #[cfg(target_os = "macos")]
    return run_dialog(&format!(
        r#"choose folder with prompt "{}""#,
        crate::i18n::tr("Choose a music folder")
    ));
    #[cfg(target_os = "android")]
    return crate::android::music_folder();
    #[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
    run_dialog(&["--file-selection", "--directory"], &["--getexistingdirectory", "."])
}

pub fn pick_image() -> Option<String> {
    #[cfg(windows)]
    return run_dialog_filtered(
        FOS_FILEMUSTEXIST,
        Some(("Image files", "*.png;*.jpg;*.jpeg;*.webp")),
    );
    #[cfg(target_os = "macos")]
    return run_dialog(r#"choose file with prompt "Choose cover image""#);
    #[cfg(not(any(windows, target_os = "macos")))]
    run_dialog(
        &["--file-selection", "--file-filter=Images | *.png *.jpg *.jpeg"],
        &["--getopenfilename", ".", "*.png *.jpg *.jpeg"],
    )
}

pub fn pick_extension() -> Option<String> {
    #[cfg(windows)]
    return run_dialog(FOS_FILEMUSTEXIST);
    #[cfg(target_os = "macos")]
    return run_dialog(r#"choose file with prompt "Choose extension (.js)""#);
    #[cfg(not(any(windows, target_os = "macos")))]
    run_dialog(
        &["--file-selection", "--file-filter=JavaScript | *.js"],
        &["--getopenfilename", ".", "*.js"],
    )
}

pub fn pick_settings() -> Option<String> {
    #[cfg(windows)]
    return run_dialog_filtered(FOS_FILEMUSTEXIST, Some(("Mystify settings", "*.json")));
    #[cfg(target_os = "macos")]
    return run_dialog(r#"choose file with prompt "Mystify settings""#);
    #[cfg(not(any(windows, target_os = "macos")))]
    run_dialog(&["--file-selection", "--file-filter=JSON | *.json"], &["--getopenfilename", ".", "*.json"])
}

pub fn pick_theme() -> Option<String> {
    #[cfg(windows)]
    return run_dialog(FOS_FILEMUSTEXIST);
    #[cfg(target_os = "macos")]
    return run_dialog(r#"choose file with prompt "Choose theme (.css)""#);
    #[cfg(not(any(windows, target_os = "macos")))]
    run_dialog(
        &["--file-selection", "--file-filter=Themes | *.css"],
        &["--getopenfilename", ".", "*.css"],
    )
}

pub fn pick_audio_files() -> Vec<String> {
    #[cfg(windows)]
    return run_multi_dialog_filtered(
        FOS_FILEMUSTEXIST,
        Some((
            "Audio files",
            "*.mp3;*.m4a;*.aac;*.flac;*.ogg;*.oga;*.wav;*.opus",
        )),
    );
    #[cfg(target_os = "macos")]
    return run_dialog(r#"choose file with prompt "Choose audio file to import""#)
        .into_iter()
        .collect();
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let single = run_dialog(
            &[
                "--file-selection",
                "--file-filter=Audio | *.mp3 *.m4a *.aac *.flac *.ogg *.oga *.wav *.opus",
            ],
            &[
                "--getopenfilename",
                ".",
                "*.mp3 *.m4a *.aac *.flac *.ogg *.oga *.wav *.opus",
            ],
        );
        single.into_iter().collect()
    }
}

/// Puts a picture on the clipboard.
#[cfg(windows)]
pub fn copy_image(image: &image::RgbaImage) -> Result<(), String> {
    use windows::{
        core::w,
        Win32::{
            Foundation::HANDLE,
            System::{DataExchange::*, Memory::*},
        },
    };
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    const CF_DIB: u32 = 8;
    let pictures = [(CF_DIB, dib(image)), (unsafe { RegisterClipboardFormatW(w!("PNG")) }, png(image)?)];
    let put = || unsafe {
        OpenClipboard(None)?;
        let _open = Open;
        EmptyClipboard()?;
        for (format, bytes) in &pictures {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(memory).cast::<u8>();
            if to.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(memory);
            // The clipboard owns the memory from here on.
            SetClipboardData(*format, Some(HANDLE(memory.0)))?;
        }
        windows::core::Result::Ok(())
    };
    // Another program may be reading it.
    for _ in 0..5 {
        if put().is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    put().map_err(|e| e.to_string())
}

/// The bitmap that programs on Windows understand: a header, then the rows from the bottom up.
#[cfg(any(windows, test))]
fn dib(image: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = image.dimensions();
    let mut out = Vec::with_capacity(40 + image.len());
    for n in [40, w, h, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for row in image.rows().rev() {
        out.extend(row.flat_map(|p| [p[2], p[1], p[0], 255]));
    }
    out
}

fn png(image: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Puts a picture on the clipboard.
#[cfg(target_os = "macos")]
pub fn copy_image(image: &image::RgbaImage) -> Result<(), String> {
    let path = std::env::temp_dir().join("mystify-recap.png");
    std::fs::write(&path, png(image)?).map_err(|e| e.to_string())?;
    let script = format!("set the clipboard to (read (POSIX file \"{}\") as «class PNGf»)", path.display());
    let out = std::process::Command::new("osascript").args(["-e", &script]).output().map_err(|e| e.to_string());
    let _ = std::fs::remove_file(path);
    out?.status.success().then_some(()).ok_or_else(|| "osascript failed".into())
}

/// Puts a picture on the clipboard with the tool of the desktop that is installed.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn copy_image(image: &image::RgbaImage) -> Result<(), String> {
    use std::{io::Write, process::{Command, Stdio}};
    let png = png(image)?;
    for (tool, args) in [("wl-copy", ["--type", "image/png"].as_slice()), ("xclip", &["-selection", "clipboard", "-t", "image/png"])] {
        // They stay in the background to serve the picture, so their output is not waited for.
        let Ok(mut child) = Command::new(tool).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { continue };
        let written = child.stdin.take().is_some_and(|mut to| to.write_all(&png).is_ok());
        if written && child.wait().is_ok_and(|status| status.success()) {
            return Ok(());
        }
    }
    Err("neither wl-copy nor xclip worked".into())
}

/// Every track needs a few short-lived buffers of many megabytes. After the
/// first ones glibc raises its mmap threshold and serves the rest from
/// per-thread arenas, which rarely shrink. A fixed threshold keeps large
/// buffers in their own mappings, returned to the system when freed.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tune_allocator() {
    extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    const M_MMAP_THRESHOLD: i32 = -3;
    unsafe {
        mallopt(M_MMAP_THRESHOLD, 1 << 20);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn tune_allocator() {}

/// Advises Windows to trim idle pages from the process working set when the
/// window is minimized or hidden to the system tray.
#[cfg(windows)]
pub fn trim_working_set() {
    use windows::Win32::System::{
        ProcessStatus::K32EmptyWorkingSet,
        Threading::GetCurrentProcess,
    };
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(windows))]
pub fn trim_working_set() {}

#[cfg(not(windows))]
pub fn decode_canvas(bytes: Vec<u8>) -> Option<Vec<Arc<Vec<u8>>>> {
    use super::worker::{VH, VW};
    decode_canvas_sized(bytes, VW, VH)
}

#[cfg(not(windows))]
pub fn decode_canvas_sized(bytes: Vec<u8>, width: u32, height: u32) -> Option<Vec<Arc<Vec<u8>>>> {
    use super::worker::FPS;
    super::canvas_codec::decode(&bytes, width as usize, height as usize, FPS)
}

/// IANA name of the time zone set in Windows.
#[cfg(windows)]
pub fn time_zone() -> Option<String> {
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    // `load_home` runs on a worker thread, which WinRT needs initialized.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let calendar = windows::Globalization::Calendar::new().ok()?;
    Some(calendar.GetTimeZone().ok()?.to_string())
}

#[cfg(windows)]
struct Apartment;
#[cfg(windows)]
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
#[cfg(windows)]
struct Media;
#[cfg(windows)]
impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

#[cfg(windows)]
pub fn decode_canvas(bytes: Vec<u8>) -> Option<Vec<Arc<Vec<u8>>>> {
    decode_canvas_sized(bytes, VW, VH)
}

#[cfg(windows)]
pub fn decode_canvas_sized(bytes: Vec<u8>, width: u32, height: u32) -> Option<Vec<Arc<Vec<u8>>>> {
    // The source is an in-memory Canvas MP4, never an episode video or URL.
    unsafe {
        let (dw, dh) = (width.max(2) as usize & !1, height.max(2) as usize & !1);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).ok()?;
        let _mf = Media;
        let mem = SHCreateMemStream(Some(&bytes))?;
        let stream = MFCreateMFByteStreamOnStream(&mem).ok()?;
        let reader = MFCreateSourceReaderFromByteStream(&stream, None).ok()?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mt = MFCreateMediaType().ok()?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).ok()?;
        reader.SetCurrentMediaType(video, None, &mt).ok()?;
        let dims = reader
            .GetCurrentMediaType(video)
            .ok()?
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .ok()?;
        let (w, h) = ((dims >> 32) as usize, dims as u32 as usize);
        if !(2..=4096).contains(&w) || !(2..=4096).contains(&h) || w % 2 != 0 || h % 2 != 0 {
            return None;
        }
        let mut tmp = vec![0; w * h * 3 / 2];
        let mut packed = vec![0u8; w * h * 3 / 2];
        let mut frames = Vec::new();
        let mut origin = None;
        for _ in 0..900 {
            let (mut flags, mut ts, mut sample) = (0, 0, None);
            reader
                .ReadSample(
                    video,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .ok()?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || frames.len() >= 180 {
                break;
            }
            let Some(s) = sample else { continue };
            let elapsed = ts.saturating_sub(*origin.get_or_insert(ts)) as f64 / 10_000_000.;
            let index = (elapsed * FPS).round() as usize;
            if index < frames.len() {
                continue;
            }
            let buf = s.ConvertToContiguousBuffer().ok()?;
            let plane = buf.cast::<IMF2DBuffer>().ok();
            let (pitch, rows, len) = if let Some(ref p) = plane {
                let len = p.GetContiguousLength().ok()? as usize;
                let mut scanline0 = std::ptr::null_mut();
                let mut stride = 0i32;
                let pitch = if p.GetScanline0AndPitch(&mut scanline0, &mut stride).is_ok() && stride != 0 {
                    Some(stride.unsigned_abs() as usize)
                } else {
                    None
                };
                if let Some(pitch) = pitch.filter(|&pt| pt >= w && pt.saturating_mul(h).saturating_mul(3) / 2 <= len) {
                    let rows = (len * 2 / (pitch * 3)).max(h);
                    (pitch, rows, len)
                } else {
                    let (pitch, rows) = layout(w, h, len)?;
                    (pitch, rows, len)
                }
            } else {
                let len = buf.GetCurrentLength().ok()? as usize;
                let (pitch, rows) = layout(w, h, len)?;
                (pitch, rows, len)
            };
            tmp.resize(len, 0);
            if let Some(plane) = plane {
                plane.ContiguousCopyTo(&mut tmp).ok()?;
            } else {
                let mut ptr = std::ptr::null_mut();
                let mut size = 0;
                buf.Lock(&mut ptr, None, Some(&mut size)).ok()?;
                let valid = !ptr.is_null() && size as usize == len;
                if valid {
                    tmp.copy_from_slice(std::slice::from_raw_parts(ptr, len))
                }
                buf.Unlock().ok()?;
                if !valid {
                    return None;
                }
            }
            let uv_src = pitch.saturating_mul(rows);
            for y in 0..h {
                let src_row = y.saturating_mul(pitch);
                let dst_row = y * w;
                let n = w.min(tmp.len().saturating_sub(src_row));
                packed[dst_row..dst_row + n].copy_from_slice(&tmp[src_row..src_row + n]);
                if n < w {
                    packed[dst_row + n..dst_row + w].fill(0);
                }
            }
            let uv_dst = w * h;
            for y in 0..(h / 2) {
                let src_row = uv_src.saturating_add(y.saturating_mul(pitch));
                let dst_row = uv_dst + y * w;
                let n = w.min(tmp.len().saturating_sub(src_row));
                packed[dst_row..dst_row + n].copy_from_slice(&tmp[src_row..src_row + n]);
                if n < w {
                    packed[dst_row + n..dst_row + w].fill(128);
                }
            }
            let frame = Arc::new(scale_to(&packed, w, h, w, h, dw, dh));
            while frames.len() < index.min(179) {
                frames.push(frames.last().cloned().unwrap_or_else(|| frame.clone()))
            }
            frames.push(frame);
        }
        Some(frames)
    }
}
// MF may expose coded macroblocks (e.g. 1088 wide) around a 1080px picture.
#[cfg(windows)]
fn layout(w: usize, h: usize, len: usize) -> Option<(usize, usize)> {
    for align in [1, 2, 4, 8, 16, 32, 64, 128, 256] {
        let pitch = w.next_multiple_of(align);
        for rows in [
            h,
            h.next_multiple_of(16),
            h.next_multiple_of(32),
            h.next_multiple_of(64),
        ] {
            if pitch * rows * 3 / 2 == len {
                return Some((pitch, rows));
            }
        }
    }
    let pitch = w.next_multiple_of(16);
    let rows = h;
    (pitch.saturating_mul(rows).saturating_mul(3) / 2 <= len).then_some((pitch, rows))
}
#[cfg(windows)]
#[test]
fn padded_frames() {
    assert_eq!(layout(1080, 1920, 3133440), Some((1088, 1920)));
    assert_eq!(layout(1080, 1920, 42), None);
}
#[cfg(windows)]
#[test]
fn scale_to_handles_stride_and_square_output() {
    let (w, h, pitch, rows) = (100, 120, 128, 128);
    let src = vec![0x7fu8; pitch * rows * 3 / 2];
    let out = scale_to(&src, w, h, pitch, rows, 288, 288);
    assert_eq!(out.len(), 288 * 288 * 3 / 2);
}
#[cfg(windows)]
fn scale_to(src: &[u8], w: usize, h: usize, pitch: usize, rows: usize, dw: usize, dh: usize) -> Vec<u8> {
    let (cw, ch) = (w.min(h * dw / dh) & !1, h.min(w * dh / dw) & !1);
    let (ox, oy) = (((w - cw) / 2) & !1, ((h - ch) / 2) & !1);
    let mut out = vec![0; dw * dh * 3 / 2];
    let uv_src_base = pitch.saturating_mul(rows);
    let uv_dst_base = dw * dh;
    let max_y_src = rows.saturating_sub(1);
    let max_x_src = w.saturating_sub(1);
    let max_uv_row = (rows / 2).saturating_sub(1);
    let max_uv_col = w.saturating_sub(2) & !1;
    for y in 0..dh {
        let sy = (oy + y * ch / dh).min(max_y_src);
        for x in 0..dw {
            let sx = (ox + x * cw / dw).min(max_x_src);
            let y_src = sy.saturating_mul(pitch).saturating_add(sx);
            if y_src < src.len() {
                out[y * dw + x] = src[y_src];
            }
            if (x | y) & 1 == 0 {
                let a = uv_src_base + (sy / 2).min(max_uv_row) * pitch + ((sx & !1).min(max_uv_col));
                let b = uv_dst_base + (y / 2) * dw + x;
                if a + 2 <= src.len() && b + 2 <= out.len() {
                    out[b..b + 2].copy_from_slice(&src[a..a + 2])
                }
            }
        }
    }
    out
}

#[test]
fn a_bitmap_starts_at_the_bottom_with_blue_first() {
    let mut picture = image::RgbaImage::new(2, 2);
    picture.put_pixel(0, 1, image::Rgba([1, 2, 3, 255]));
    let bytes = dib(&picture);
    assert_eq!(bytes.len(), 40 + 16);
    assert_eq!((&bytes[..12], &bytes[14..16]), ([40, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0].as_slice(), [32, 0].as_slice()));
    assert_eq!(bytes[40..44], [3, 2, 1, 255]);
}
