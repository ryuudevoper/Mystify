//! Listens to what Discord plays, and to nothing else, to tell whether it is a voice. The sound is
//! measured as it comes and never kept.
use super::voice::{Listener, RATE};
use std::{
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc, Arc},
    time::Duration,
};
use windows::{
    core::{implement, Interface, Ref, HRESULT},
    Win32::{
        Media::Audio::*,
        System::{
            Com::{CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT, BLOB, COINIT_MULTITHREADED},
            Variant::VT_BLOB,
        },
    },
};

pub struct Hearing {
    voice: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Hearing {
    /// `None` where Windows cannot tell one program from the others, before Windows 11 mostly.
    pub fn of(process: u32) -> Option<Self> {
        let (voice, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = mpsc::channel();
        let (heard, ended) = (voice.clone(), stop.clone());
        std::thread::Builder::new().name("call".into()).spawn(move || unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            match open(process) {
                Ok((client, capture)) => {
                    let _ = tx.send(true);
                    let _ = listen(&capture, &heard, &ended);
                    let _ = client.Stop();
                }
                Err(e) => {
                    crate::crash::record_error("call", &e.to_string());
                    let _ = tx.send(false);
                }
            }
            heard.store(false, Relaxed);
            if com {
                CoUninitialize()
            }
        }).ok()?;
        rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false).then_some(Self { voice, stop })
    }
    pub fn voice(&self) -> bool {
        self.voice.load(Relaxed)
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed)
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

unsafe fn open(process: u32) -> windows::core::Result<(IAudioClient, IAudioCaptureClient)> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // The blob is borrowed, so nothing may free it.
    let mut variant = std::mem::ManuallyDrop::new(PROPVARIANT::default());
    let inner = &mut *variant.Anonymous.Anonymous;
    inner.vt = VT_BLOB;
    inner.Anonymous.blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: (&raw mut params).cast() };

    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
    let operation = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&raw const *variant), &handler)?;
    let _ = rx.recv_timeout(Duration::from_secs(2));
    let (mut result, mut found) = (HRESULT(0), None);
    operation.GetActivateResult(&mut result, &mut found)?;
    result.ok()?;
    let client: IAudioClient = found.ok_or_else(windows::core::Error::empty)?.cast()?;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 2_000_000, 0, &format, None)?;
    let capture = client.GetService()?;
    client.Start()?;
    Ok((client, capture))
}

unsafe fn listen(capture: &IAudioCaptureClient, voice: &AtomicBool, stop: &AtomicBool) -> windows::core::Result<()> {
    let mut listener = Listener::default();
    let mut samples = Vec::new();
    let mut silent = 0;
    while !stop.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(15));
        samples.clear();
        while capture.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                samples.resize(samples.len() + frames as usize, 0.);
            } else {
                samples.extend(std::slice::from_raw_parts(data.cast::<i16>(), frames as usize).iter().map(|s| *s as f32 / 32768.));
            }
            capture.ReleaseBuffer(frames)?;
        }
        if samples.is_empty() {
            // Discord stops its sound when nobody talks.
            silent += 1;
            if silent == 8 {
                listener = Listener::default();
                voice.store(false, Relaxed);
            }
        } else {
            silent = 0;
            voice.store(listener.hear(&samples), Relaxed);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a sound card"]
    fn a_program_can_be_listened_to() {
        let h = Hearing::of(std::process::id()).expect("no way to listen to one program");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!h.voice(), "this one is silent");
    }
}
