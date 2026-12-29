//! Goes on with the last song when Windows starts Mystify. It may be minimized then, and a hidden
//! window draws no frames, so nothing here needs a frame's `Context`.
use super::*;

/// The network can take a while after a start. Later than this, music would only be a surprise.
const LATEST: Duration = Duration::from_secs(180);
/// How long to wait for Spotify to tell whether another device plays.
const ASK: Duration = Duration::from_secs(20);

pub struct Begin {
    launched: Instant,
    signed_in: Instant,
}

impl Begin {
    pub fn new(launched: Instant) -> Self {
        Self { launched, signed_in: Instant::now() }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Play,
    /// The listener, another device or too much time came first.
    Leave,
}

struct Now {
    launched: Duration,
    signed_in: Duration,
    /// Something was chosen here or already plays here.
    chosen: bool,
    /// Whether another device plays, once Spotify said so.
    elsewhere: Option<bool>,
    /// The last song is back in the player.
    ready: bool,
}

fn step(now: &Now) -> Step {
    if now.chosen || now.elsewhere == Some(true) || now.launched > LATEST {
        Step::Leave
    } else if !now.ready || (now.elsewhere.is_none() && now.signed_in < ASK) {
        Step::Wait
    } else {
        Step::Play
    }
}

impl Desk {
    pub fn begin_tick(&mut self) {
        let Some(begin) = &self.v.begin else { return };
        let local = self.player.snapshot();
        let connect = self.connect.snapshot();
        let elsewhere = if self.extra.no_connect || !connect.enabled {
            Some(false)
        } else {
            connect.cluster.as_ref().map(|c| c.active_is_remote(&self.extra.connect_id) && c.player.is_active_playing())
        };
        let now = Now {
            launched: begin.launched.elapsed(),
            signed_in: begin.signed_in.elapsed(),
            chosen: self.v.started || self.v.pending_play.is_some() || local.is_playing() || local.audio_loading,
            elsewhere,
            ready: local.now_playing.is_some(),
        };
        match step(&now) {
            Step::Wait => return,
            Step::Play => self.player.send(PlayerCommand::SetPaused(false)),
            Step::Leave => (),
        }
        self.v.begin = None;
    }

    /// The same for a window that is hidden. What the app was told meanwhile is kept for its next frame.
    pub fn begin_hidden(&mut self) {
        if self.v.begin.is_none() {
            return;
        }
        while let Ok(event) = self.rx.try_recv() {
            self.v.held.push_back(event);
        }
        if self.player.snapshot().now_playing.is_none() {
            self.restore_hidden();
        }
        self.begin_tick();
        if self.v.begin.is_none() {
            self.set_net_paused(true);
        }
    }

    fn restore_hidden(&mut self) {
        let Some(r) = self.v.restore.clone() else { return };
        let source = Self::source_of(&r);
        let id = self.loading.get(&source).copied();
        let loaded = self.v.held.iter().rev().find_map(|e| match e {
            Event::Page(route, n, result) if *route == source && Some(*n) == id => Some(result.clone().ok()),
            _ => None,
        });
        let page = match loaded {
            Some(page) => page,
            None => {
                let known = self.pages.get(&source).cloned();
                let has_song = known.as_ref().and_then(|p| p.playback()).is_some_and(|(.., ts)| ts.iter().any(|t| t.uri == self.prefs.last_track_uri));
                if id.is_some() && !has_song {
                    return;
                }
                known
            }
        };
        self.v.restore = None;
        let data = page.and_then(|page| self.playback_of(&r, &page));
        self.restore_last(&r, data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Now {
        Now { launched: Duration::from_secs(9), signed_in: Duration::from_secs(4), chosen: false, elsewhere: Some(false), ready: true }
    }

    #[test]
    fn the_last_song_goes_on() {
        assert_eq!(step(&now()), Step::Play);
        assert_eq!(step(&Now { ready: false, ..now() }), Step::Wait);
    }
    #[test]
    fn it_never_takes_the_music_from_another_device() {
        assert_eq!(step(&Now { elsewhere: Some(true), ..now() }), Step::Leave);
        assert_eq!(step(&Now { elsewhere: Some(true), ready: false, ..now() }), Step::Leave);
        assert_eq!(step(&Now { elsewhere: None, ..now() }), Step::Wait);
        assert_eq!(step(&Now { elsewhere: None, signed_in: Duration::from_secs(21), ..now() }), Step::Play);
    }
    #[test]
    fn what_the_listener_chose_first_stays() {
        assert_eq!(step(&Now { chosen: true, ..now() }), Step::Leave);
        assert_eq!(step(&Now { launched: Duration::from_secs(200), ready: false, ..now() }), Step::Leave);
    }
}
