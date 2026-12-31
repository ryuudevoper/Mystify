//! Shortcuts that work while another window has the focus. Windows only.
use rust_glass::context::Waker;
use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HotkeyModifier {
    #[default]
    CtrlAltShift,
    CtrlShift,
    AltShift,
    CtrlAlt,
}

impl HotkeyModifier {
    pub const ALL: [Self; 4] = [
        Self::CtrlAltShift,
        Self::CtrlShift,
        Self::AltShift,
        Self::CtrlAlt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlAltShift => "Ctrl+Alt+Shift",
            Self::CtrlShift => "Ctrl+Shift",
            Self::AltShift => "Alt+Shift",
            Self::CtrlAlt => "Ctrl+Alt",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&m| m == self).unwrap_or(0)
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub modifiers: HotkeyModifier,
    pub playback: bool,
    pub volume: bool,
    pub like: bool,
    pub seek: bool,
    pub mini: bool,
    pub pitch: bool,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            modifiers: HotkeyModifier::CtrlAltShift,
            playback: true,
            volume: true,
            like: true,
            seek: true,
            mini: true,
            pitch: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    Toggle,
    Next,
    Previous,
    Louder,
    Quieter,
    Like,
    SeekBack,
    SeekForward,
    MiniPlayer,
    PitchDown,
    PitchUp,
}

pub struct Hotkeys {
    pressed: Receiver<Hotkey>,
    /// Configuration active on the listener thread.
    pub config: HotkeyConfig,
    /// Combinations another program has taken.
    pub taken: Vec<String>,
    _listener: imp::Listener,
}

impl Hotkeys {
    /// Takes the configured combinations until it is dropped.
    pub fn start(waker: Option<Waker>, config: HotkeyConfig) -> Option<Self> {
        let (listener, pressed, taken) = imp::start(waker, config)?;
        Some(Self {
            pressed,
            config,
            taken,
            _listener: listener,
        })
    }

    pub fn next(&self) -> Option<Hotkey> {
        self.pressed.try_recv().ok()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct Listener;

    pub fn start(_: Option<Waker>, _: HotkeyConfig) -> Option<(Listener, Receiver<Hotkey>, Vec<String>)> {
        None
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::mpsc::channel;
    use std::thread::JoinHandle;
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
                MOD_NOREPEAT, MOD_SHIFT, VIRTUAL_KEY, VK_DOWN, VK_LEFT, VK_OEM_4, VK_OEM_6,
                VK_OEM_COMMA, VK_OEM_PERIOD, VK_RIGHT, VK_SPACE, VK_UP,
            },
            WindowsAndMessaging::{
                GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
                WM_QUIT,
            },
        },
    };

    fn win_modifiers(m: HotkeyModifier) -> HOT_KEY_MODIFIERS {
        match m {
            HotkeyModifier::CtrlAltShift => MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            HotkeyModifier::CtrlShift => MOD_CONTROL | MOD_SHIFT,
            HotkeyModifier::AltShift => MOD_ALT | MOD_SHIFT,
            HotkeyModifier::CtrlAlt => MOD_CONTROL | MOD_ALT,
        }
    }

    fn active_bindings(config: HotkeyConfig) -> Vec<(Hotkey, VIRTUAL_KEY, String, bool)> {
        let prefix = config.modifiers.label();
        let mut out = Vec::new();
        let mut push = |hotkey: Hotkey, vk: VIRTUAL_KEY, key_label: &str, repeat: bool| {
            out.push((hotkey, vk, format!("{prefix}+{key_label}"), repeat));
        };
        if config.playback {
            push(Hotkey::Toggle, VK_SPACE, "Space", false);
            push(Hotkey::Next, VK_RIGHT, "→", false);
            push(Hotkey::Previous, VK_LEFT, "←", false);
        }
        if config.volume {
            // Volume keeps going while its keys are held.
            push(Hotkey::Louder, VK_UP, "↑", true);
            push(Hotkey::Quieter, VK_DOWN, "↓", true);
        }
        if config.like {
            push(Hotkey::Like, VIRTUAL_KEY(b'L' as u16), "L", false);
        }
        if config.seek {
            push(Hotkey::SeekBack, VK_OEM_COMMA, ",", true);
            push(Hotkey::SeekForward, VK_OEM_PERIOD, ".", true);
        }
        if config.mini {
            push(Hotkey::MiniPlayer, VIRTUAL_KEY(b'M' as u16), "M", false);
        }
        if config.pitch {
            push(Hotkey::PitchDown, VK_OEM_4, "[", false);
            push(Hotkey::PitchUp, VK_OEM_6, "]", false);
        }
        out
    }

    pub struct Listener {
        thread: u32,
        join: Option<JoinHandle<()>>,
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let told = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            // Waits, so that the combinations are free when they are asked for again.
            if let (Ok(()), Some(join)) = (told, self.join.take()) {
                let _ = join.join();
            }
        }
    }

    /// Hotkeys come as messages to the thread that registered them, so they get one of their own.
    pub fn start(
        waker: Option<Waker>,
        config: HotkeyConfig,
    ) -> Option<(Listener, Receiver<Hotkey>, Vec<String>)> {
        let bindings = active_bindings(config);
        let base_mods = win_modifiers(config.modifiers);
        let (tx, pressed) = channel();
        let (ready_tx, ready) = channel();
        let join = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || unsafe {
                let mut msg = MSG::default();
                // Makes the message queue, which has to be there before anyone posts to it.
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let mut taken = Vec::new();
                for (id, (_, key, name, allow_repeat)) in bindings.iter().enumerate() {
                    let mut mods = base_mods;
                    if !*allow_repeat {
                        mods |= MOD_NOREPEAT;
                    }
                    if RegisterHotKey(None, id as i32, mods, key.0 as u32).is_err() {
                        taken.push(name.clone());
                    }
                }
                let _ = ready_tx.send((GetCurrentThreadId(), taken));
                // 0 is WM_QUIT and -1 an error.
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    if msg.message != WM_HOTKEY {
                        continue;
                    }
                    let Some((hotkey, ..)) = bindings.get(msg.wParam.0) else {
                        continue;
                    };
                    if tx.send(*hotkey).is_err() {
                        break;
                    }
                    if let Some(waker) = &waker {
                        waker.wake();
                    }
                }
                for id in 0..bindings.len() {
                    let _ = UnregisterHotKey(None, id as i32);
                }
            })
            .ok()?;
        let (thread, taken) = ready.recv().ok()?;
        Some((Listener { thread, join: Some(join) }, pressed, taken))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn default_hotkey_config_includes_core_and_extended_actions() {
            let bindings = active_bindings(HotkeyConfig::default());
            assert!(bindings.iter().any(|b| b.0 == Hotkey::Toggle));
            assert!(bindings.iter().any(|b| b.0 == Hotkey::Like));
            assert!(bindings.iter().any(|b| b.0 == Hotkey::SeekBack));
            assert!(bindings.iter().any(|b| b.0 == Hotkey::MiniPlayer));
            assert!(!bindings.iter().any(|b| b.0 == Hotkey::PitchUp));
        }

        #[test]
        fn custom_modifiers_and_pitch_bindings_format_cleanly() {
            let cfg = HotkeyConfig {
                modifiers: HotkeyModifier::AltShift,
                playback: false,
                volume: false,
                like: true,
                seek: false,
                mini: false,
                pitch: true,
            };
            let bindings = active_bindings(cfg);
            let names: Vec<&str> = bindings.iter().map(|b| b.2.as_str()).collect();
            assert_eq!(names, vec!["Alt+Shift+L", "Alt+Shift+[", "Alt+Shift+]"]);
        }
    }
}
