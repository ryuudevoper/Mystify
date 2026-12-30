//! What an Android app has to do for the window: its program starts in `android_main`, and the
//! keyboard, the clipboard and links belong to the Java side.

use std::sync::{Mutex, OnceLock};

pub use winit::platform::android::activity::AndroidApp;
use winit::event_loop::EventLoopProxy;

use crate::app::HostEvent;
use crate::input::Event;

/// Something only the Java side can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Show or hide the keyboard.
    Keyboard(bool),
    /// Put this on the clipboard.
    Copy(String),
    /// Send what is on the clipboard with [`send`], as [`Event::Paste`].
    Paste,
    /// Open this address.
    Open(String),
    /// A key for music was pressed, for instance on headphones. This is its number in Android.
    ///
    /// Android gives them to the app that is seen, and to nobody else then.
    MediaKey(u32),
    /// Show what was there before the app. The app goes on.
    Leave,
}

type Ask = Box<dyn Fn(Request) + Send + Sync>;
static APP: OnceLock<AndroidApp> = OnceLock::new();
static ASK: OnceLock<Ask> = OnceLock::new();
static PROXY: Mutex<Option<EventLoopProxy<HostEvent>>> = Mutex::new(None);

/// Call this first in `android_main`, before [`run`](crate::app::run).
pub fn start(app: AndroidApp, ask: impl Fn(Request) + Send + Sync + 'static) {
    let _ = APP.set(app);
    let _ = ASK.set(Box::new(ask));
}

/// Sends input to the interface, from any thread. It is lost while no window is open.
pub fn send(event: Event) {
    if let Some(proxy) = PROXY.lock().unwrap().as_ref() {
        let _ = proxy.send_event(HostEvent::Input(event));
    }
}

/// Ends the interface, as its activity is about to. With `goes_on`, everything that the app
/// started in other threads stays.
pub fn end(goes_on: bool) {
    if let Some(proxy) = PROXY.lock().unwrap().as_ref() {
        let _ = proxy.send_event(HostEvent::End(goes_on));
    }
}

pub(crate) fn app() -> Option<AndroidApp> {
    APP.get().cloned()
}

pub(crate) fn connect(proxy: EventLoopProxy<HostEvent>) {
    *PROXY.lock().unwrap() = Some(proxy);
}

pub(crate) fn ask(request: Request) {
    if let Some(ask) = ASK.get() {
        ask(request)
    }
}
