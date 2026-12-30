//! The button on headphones. Most have only one, so its clicks are counted: one pauses, two skip
//! and three go back.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

/// How long another click is waited for.
const WAIT: Duration = Duration::from_millis(400);
/// Clicks do nothing, as the settings say.
pub static OFF: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
}

struct Clicks {
    count: u8,
    /// Every click has its own, so that only the last one ends the waiting.
    turn: u64,
}
static CLICKS: Mutex<Clicks> = Mutex::new(Clicks { count: 0, turn: 0 });

impl Clicks {
    /// What the click does at once, or the turn that has to be waited for.
    fn click(&mut self) -> Result<Does, u64> {
        self.count += 1;
        self.turn += 1;
        if self.count < 3 {
            return Err(self.turn);
        }
        self.count = 0;
        Ok(Does::Previous)
    }

    fn waited(&mut self, turn: u64) -> Option<Does> {
        if turn != self.turn {
            return None;
        }
        match std::mem::take(&mut self.count) {
            1 => Some(Does::Toggle),
            2 => Some(Does::Next),
            _ => None,
        }
    }
}

/// What a key that needs no counting does, by the numbers of Android. Headphones that count
/// themselves send these.
fn plain(key: u32) -> Option<Does> {
    Some(match key {
        86 | 127 => Does::Pause,
        87 => Does::Next,
        88 => Does::Previous,
        126 => Does::Play,
        _ => return None,
    })
}

/// A key was pressed on headphones or another remote. `act` may be called later, from another thread.
pub fn pressed(key: u32, act: fn(Does)) {
    if OFF.load(Relaxed) {
        return;
    }
    if let Some(does) = plain(key) {
        return act(does);
    }
    // The button in the cable, and play and pause in one.
    if !matches!(key, 79 | 85) {
        return;
    }
    let click = CLICKS.lock().unwrap().click();
    match click {
        Ok(does) => act(does),
        Err(turn) => drop(std::thread::spawn(move || {
            std::thread::sleep(WAIT);
            let does = CLICKS.lock().unwrap().waited(turn);
            if let Some(does) = does {
                act(does)
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_are_counted() {
        let mut c = Clicks { count: 0, turn: 0 };
        let one = c.click().unwrap_err();
        assert_eq!(c.waited(one), Some(Does::Toggle));
        // The first of two does not pause as well.
        let (first, second) = (c.click().unwrap_err(), c.click().unwrap_err());
        assert_eq!((c.waited(first), c.waited(second)), (None, Some(Does::Next)));
        let (first, second) = (c.click().unwrap_err(), c.click().unwrap_err());
        assert_eq!(c.click(), Ok(Does::Previous));
        assert_eq!((c.waited(first), c.waited(second)), (None, None));
        // And from the start again.
        let one = c.click().unwrap_err();
        assert_eq!(c.waited(one), Some(Does::Toggle));
    }

    #[test]
    fn keys_do_what_they_say_unless_turned_off() {
        static DONE: Mutex<Vec<Does>> = Mutex::new(Vec::new());
        let act = |does| DONE.lock().unwrap().push(does);
        for key in [126, 127, 86, 87, 88, 24] {
            pressed(key, act)
        }
        assert_eq!(*DONE.lock().unwrap(), [Does::Play, Does::Pause, Does::Pause, Does::Next, Does::Previous]);
        pressed(79, act);
        pressed(85, act);
        std::thread::sleep(WAIT * 2);
        assert_eq!(DONE.lock().unwrap().last(), Some(&Does::Next));
        OFF.store(true, Relaxed);
        pressed(79, act);
        pressed(87, act);
        std::thread::sleep(WAIT * 2);
        OFF.store(false, Relaxed);
        assert_eq!(DONE.lock().unwrap().len(), 6);
    }
}
