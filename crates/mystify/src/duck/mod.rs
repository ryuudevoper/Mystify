//! Lowers the music while people in a voice call talk, each of them as much as the listener wants.
//!
//! Discord says whose microphone is open, [`voice`] says whether the sound is a voice. Only both
//! together lower the music, so an open microphone with a fan next to it does nothing.
use std::{collections::HashMap, time::{Duration, Instant}};

pub mod voice;

/// How long the music stays down after the last word, so it does not pump between sentences.
const HOLD: Duration = Duration::from_millis(900);
/// Seconds for most of the way down and back up.
const DOWN: f32 = 0.12;
const UP: f32 = 0.7;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Person {
    pub name: String,
    /// Whether this person never lowers the music.
    pub off: bool,
    /// How much of the volume stays, in percent. Nothing is the choice for everyone.
    pub keep: Option<u8>,
}

impl Default for Person {
    fn default() -> Self {
        Self { name: String::new(), off: false, keep: None }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub on: bool,
    /// How much of the volume stays, in percent.
    pub keep: u8,
    /// Whether people without a choice of their own lower the music.
    pub others_off: bool,
    pub people: HashMap<String, Person>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self { on: false, keep: 35, others_off: false, people: HashMap::new() }
    }
}

impl Preferences {
    /// The part of the volume that stays while this person talks, if they lower it at all.
    pub fn keeps(&self, id: &str) -> Option<f32> {
        let person = self.people.get(id);
        if person.map_or(self.others_off, |p| p.off) {
            return None;
        }
        Some(person.and_then(|p| p.keep).unwrap_or(self.keep).min(100) as f32 / 100.)
    }
}

/// Follows a call and says how loud the music may be.
pub struct Ducker {
    /// Open microphones, and when a voice was last heard through each.
    open: HashMap<String, Option<Instant>>,
    /// Those who talked and closed their microphone just now.
    ending: HashMap<String, Instant>,
    gain: f32,
    at: Option<Instant>,
}

impl Default for Ducker {
    fn default() -> Self {
        Self { open: HashMap::new(), ending: HashMap::new(), gain: 1., at: None }
    }
}

impl Ducker {
    pub fn opened(&mut self, id: &str) {
        let before = self.ending.remove(id);
        self.open.entry(id.to_owned()).or_insert(before);
    }
    pub fn closed(&mut self, id: &str) {
        if let Some(heard) = self.open.remove(id).flatten() {
            self.ending.insert(id.to_owned(), heard);
        }
    }
    /// Everybody is gone, or the call is.
    pub fn left(&mut self) {
        self.open.clear();
        self.ending.clear();
    }
    /// Whether this person talks, for the list in the settings.
    pub fn talks(&self, id: &str, now: Instant) -> bool {
        self.open.get(id).copied().flatten().is_some_and(|at| now.duration_since(at) < HOLD)
    }

    /// `voice` is whether the call sounds like somebody talking right now.
    pub fn tick(&mut self, prefs: &Preferences, voice: bool, now: Instant) -> f32 {
        if voice {
            // The call is one sound. While someone who changes nothing has the microphone open too, the
            // voice may be theirs, so it only counts for those who were already talking.
            let doubt = self.open.keys().any(|id| prefs.keeps(id).is_none());
            for heard in self.open.values_mut() {
                let talked = heard.is_some_and(|at| now.duration_since(at) < HOLD);
                if !doubt || talked {
                    *heard = Some(now);
                }
            }
        }
        self.ending.retain(|_, at| now.duration_since(*at) < HOLD);
        let talking = self.open.iter().filter_map(|(id, at)| Some((id, (*at)?))).chain(self.ending.iter().map(|(id, at)| (id, *at)));
        let goal = if prefs.on {
            talking.filter(|(_, at)| now.duration_since(*at) < HOLD).filter_map(|(id, _)| prefs.keeps(id)).fold(1f32, f32::min)
        } else {
            1.
        };
        let passed = self.at.replace(now).map_or(0., |at| now.duration_since(at).as_secs_f32());
        let pace = if goal < self.gain { DOWN } else { UP } / 3.;
        self.gain += (goal - self.gain) * (1. - (-passed / pace).exp());
        if (self.gain - goal).abs() < 0.004 {
            self.gain = goal;
        }
        self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Call {
        d: Ducker,
        p: Preferences,
        now: Instant,
    }
    impl Call {
        fn new() -> Self {
            Self { d: Ducker::default(), p: Preferences { on: true, ..Default::default() }, now: Instant::now() }
        }
        fn person(&mut self, id: &str, off: bool, keep: Option<u8>) {
            self.p.people.insert(id.into(), Person { name: id.into(), off, keep });
        }
        fn run(&mut self, ms: u64, voice: bool) -> f32 {
            let mut gain = 1.;
            for _ in 0..ms / 20 {
                self.now += Duration::from_millis(20);
                gain = self.d.tick(&self.p, voice, self.now);
            }
            gain
        }
    }

    #[test]
    fn a_voice_lowers_the_music_and_silence_brings_it_back() {
        let mut c = Call::new();
        c.d.opened("ana");
        assert_eq!(c.run(400, true), 0.35);
        c.d.closed("ana");
        assert_eq!(c.run(600, false), 0.35, "not between two sentences");
        assert_eq!(c.run(3000, false), 1.);
    }
    #[test]
    fn an_open_microphone_alone_does_nothing() {
        let mut c = Call::new();
        c.d.opened("ana");
        assert_eq!(c.run(5000, false), 1.);
    }
    #[test]
    fn everyone_has_their_own_volume() {
        let mut c = Call::new();
        c.person("ana", false, Some(60));
        c.person("bia", false, Some(10));
        c.d.opened("ana");
        assert_eq!(c.run(600, true), 0.6);
        c.d.opened("bia");
        assert_eq!(c.run(600, true), 0.1);
    }
    #[test]
    fn whoever_is_off_never_lowers_it() {
        let mut c = Call::new();
        c.person("caio", true, None);
        c.d.opened("caio");
        assert_eq!(c.run(3000, true), 1.);
        // Nor do they through the noise of somebody else.
        c.d.opened("ana");
        assert_eq!(c.run(3000, true), 1.);
        c.d.closed("caio");
        assert_eq!(c.run(400, true), 0.35);
        c.d.opened("caio");
        assert_eq!(c.run(3000, true), 0.35, "ana goes on talking");
    }
    #[test]
    fn only_chosen_people() {
        let mut c = Call::new();
        c.p.others_off = true;
        c.person("ana", false, None);
        c.d.opened("bia");
        assert_eq!(c.run(1000, true), 1.);
        c.d.left();
        c.d.opened("ana");
        assert_eq!(c.run(400, true), 0.35);
    }
    #[test]
    fn turned_off_it_leaves_the_music_alone() {
        let mut c = Call::new();
        c.p.on = false;
        c.d.opened("ana");
        assert_eq!(c.run(1000, true), 1.);
    }
}
