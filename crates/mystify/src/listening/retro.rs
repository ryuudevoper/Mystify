//! What someone listened to most in the last twelve months, told one picture after another.
//! Spotify knows the songs and artists. How long and when is only known from what Mystify played.
use super::{page::{duration, Period, Stats}, picture::Picture, *};
use mystify_core::catalog::YearTop;
use rust_glass::input::Key;

/// Seconds a picture stays.
const STAYS: f64 = 8.;
/// How long a line takes to come in, and how much later than the one above it.
const COMES: f64 = 0.34;
const NEXT: f64 = 0.06;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Hello,
    Artist,
    Artists,
    Song,
    Songs,
    Variety,
    Here,
    End,
}

pub struct Retro {
    scene: usize,
    /// How long the picture has been seen, without the time it was held.
    seen: f64,
    at: f64,
    /// Pictures to go on or back, and whether to close, by key.
    step: i32,
    close: bool,
    /// `None` until Spotify has answered.
    top: Option<YearTop>,
    stats: Option<Arc<Stats>>,
}
impl Retro {
    fn scenes(&self) -> Vec<Scene> {
        let Some(top) = &self.top else { return vec![Scene::Hello] };
        let heard = self.stats.as_ref().map_or(0, |s| s.heard);
        [
            (Scene::Hello, true),
            (Scene::Artist, !top.artists.is_empty()),
            (Scene::Artists, top.artists.len() >= 3),
            (Scene::Song, !top.songs.is_empty()),
            (Scene::Songs, top.songs.len() >= 3),
            (Scene::Variety, top.songs.len() >= 20),
            (Scene::Here, heard >= 30 * 60_000),
            (Scene::End, !top.artists.is_empty() || !top.songs.is_empty()),
        ].into_iter().filter_map(|(s, there)| there.then_some(s)).collect()
    }
}

/// How many artists there are, and the one with most of the songs.
fn variety(songs: &[Track]) -> (usize, Option<(String, usize)>) {
    let mut count: Vec<(&str, usize)> = Vec::new();
    for name in songs.iter().filter_map(|t| t.artists.first()).map(|a| a.name.as_str()) {
        match count.iter_mut().find(|c| c.0 == name) {
            Some(c) => c.1 += 1,
            None => count.push((name, 1)),
        }
    }
    let most = count.iter().rev().max_by_key(|c| c.1).filter(|c| c.1 > 1).map(|c| (c.0.to_owned(), c.1));
    (count.len(), most)
}

fn hour(stats: &Stats) -> usize {
    (0..24).max_by_key(|&h| stats.hour_ms[h]).unwrap_or(0)
}

/// Words in the middle over as many lines as they need. Returns how high they are.
fn words(ui: &mut Ui, a: Rect, y: f32, s: &str, size: f32, weight: Weight, c: Color) -> f32 {
    let style = |size: f32| TextStyle::new(size).weight(weight).wrap(a.width()).align(TextAlign::Center);
    let mut l = ui.layout_text(s, &style(size));
    // A long name becomes smaller before it takes a fourth line.
    let mut size = size;
    while l.size.y > size * 3.9 && size > 18. {
        size *= 0.88;
        l = ui.layout_text(s, &style(size))
    }
    ui.painter().text(vec2(a.left(), a.top() + y), &l, c);
    l.size.y
}

impl Desk {
    pub fn open_retro(&mut self, ctx: &mut Context) {
        let today = local_time().0;
        let year = civil_from_days(today).0;
        let stats = (!self.v.listening.plays.is_empty()).then(|| Arc::new(Stats::build(&self.v.listening.plays, Period::Year(year), today)));
        self.v.retro = Some(Retro { scene: 0, seen: 0., at: ctx.time, step: 0, close: false, top: None, stats });
        self.jobs.load_year();
        ctx.request_repaint()
    }

    pub fn year_loaded(&mut self, ctx: &mut Context, found: Option<YearTop>) {
        let Some(r) = self.v.retro.as_mut().filter(|r| r.top.is_none()) else { return };
        // Without an answer what was played here has to do.
        let top = found.filter(|t| !t.artists.is_empty() || !t.songs.is_empty()).or_else(|| {
            let s = r.stats.as_ref()?;
            let songs: Vec<Track> = s.songs.iter().filter_map(|i| i.track.clone()).collect();
            let card = |i: &page::RankedItem| Card { uri: i.uri.clone(), kind: EntityKind::Artist, title: i.title.clone(), subtitle: String::new(), art: self.v.listening.art_cache.get(&i.uri).cloned().unwrap_or_default(), color: None, round: true, track: None };
            (!songs.is_empty()).then(|| YearTop { artists: s.artists.iter().map(card).collect(), songs, here: true })
        });
        match top {
            Some(top) => {
                (r.top, r.seen) = (Some(top), r.seen.min(STAYS * 0.4));
                r.at = ctx.time
            }
            None => {
                self.v.retro = None;
                ctx.toast(Some(Icon::Warning), tr("Couldn’t load what you played this year. Try again later."))
            }
        }
        ctx.request_repaint()
    }

    /// Takes the keys it knows before anything below it does.
    pub fn retro_keys(&mut self, ctx: &mut Context) {
        let Some(r) = &mut self.v.retro else { return };
        for (key, by) in [(Key::Right, 1), (Key::Space, 1), (Key::Left, -1)] {
            if ctx.input.take_key(key) { r.step = by }
        }
        r.close |= ctx.input.take_key(Key::Escape) | std::mem::take(&mut ctx.input.back);
    }

    /// Draws it over everything, and tells whether it is open.
    pub fn retro(&mut self, ctx: &mut Context) -> bool {
        let Some(mut r) = self.v.retro.take() else { return false };
        let still = self.extra.reduce || ctx.theme.reduce_motion;
        let scenes = r.scenes();
        let last = scenes.len() - 1;
        let waits = r.top.is_none();
        let (mut step, mut close) = (std::mem::take(&mut r.step), r.close);
        // The button that floats over the pages.
        self.dj_button(rect(-99., -99., 32., 32.));
        // It goes on by itself, unless it is held, looked away from, or nothing may move.
        let held = ctx.input.down || !ctx.input.focused || still || waits || r.scene == last;
        if !held {
            r.seen += (ctx.time - r.at).clamp(0., 0.1)
        } else if r.seen < 1.5 {
            r.seen += (ctx.time - r.at).clamp(0., 0.1)
        }
        r.at = ctx.time;
        if r.seen >= STAYS && r.scene < last {
            step = 1
        }

        let all = ctx.screen;
        let s = phone::safe(ctx);
        let scene = scenes[r.scene.min(last)];
        let seen = r.seen;
        let come = |n: usize| if still { 1. } else { let t = ((seen - n as f64 * NEXT) / COMES).clamp(0., 1.) as f32; 1. - (1. - t).powi(4) };
        let empty = YearTop::default();
        let top = r.top.as_ref().unwrap_or(&empty);
        let art = match scene {
            Scene::Artist | Scene::Artists => top.artists.first().map(|a| a.art.clone()),
            Scene::Songs => top.songs.get(1).map(|t| t.art.clone()),
            Scene::Variety => top.songs.get(2).map(|t| t.art.clone()),
            Scene::Here => top.songs.get(3).map(|t| t.art.clone()),
            _ => top.songs.first().map(|t| t.art.clone()),
        }.unwrap_or_default();
        // Asked for early, so that each picture has its colors when it comes.
        for art in top.songs.iter().take(5).map(|t| &t.art).chain(top.artists.iter().take(5).map(|a| &a.art)) {
            self.art.picture(ctx, &self.jobs, art, 300., self.extra.artwork);
        }
        let tones = self.art.tones(&art);
        let accent = tones.map_or(accent_color(), |t| {
            let (h, sat, _) = t[0].to_hsv();
            Color::from_hsv(h, if sat < 0.12 { 0. } else { sat.clamp(0.3, 0.55) }, 1.)
        });
        let mut play: Option<usize> = None;
        let mut share: Option<bool> = None;
        region(ctx, "retro", all, |ui| {
            ui.clip = all;
            ui.painter().fill(all, 0., Color::BLACK);
            living::paint_as(ui, Id::new("retro-wash"), all, 0., false, 1., &living::Wash {
                goal: tones.unwrap_or_else(|| living::from_one(Color::gray(0.3))), playing: true, still, beat: 0., glint: 0., blur: false, eco: self.extra.saves(),
                song: r.scene as u64, sure: tones.is_some(), spread: true, turn: 1.8, solo: true, reach: Default::default(),
            });
            ui.painter().fill(all, 0., Color::black(0.20));

            // The sides go on and back. What can be pressed lies above them.
            let id = ui.make_id("retro-side");
            for (n, side, by, label) in [
                (0, Rect { min: all.min, max: vec2(all.left() + all.width() * 0.32, all.bottom()) }, -1, tr("Previous")),
                (1, Rect { min: vec2(all.left() + all.width() * 0.32, all.top()), max: all.max }, 1, tr("Next")),
            ] {
                let response = ui.ctx.interact(id.with(n), side, all, ui.layer, Sense::Click);
                let layer = ui.layer;
                if let Some(node) = ui.ctx.access_node(response.id, rust_glass::accessibility::Role::Button, side, layer) {
                    node.label(label);
                }
                if response.clicked() { step = by }
            }

            let narrow = s.width() < 620.;
            let wide = s.width().min(720.) - if narrow { 48. } else { 80. };
            let a = Rect { min: vec2(s.center().x - wide * 0.5, s.top() + if narrow { 70. } else { 86. }), max: vec2(s.center().x + wide * 0.5, s.bottom() - 34.) };
            let u = (a.height() / 640.).min(a.width() / 380.).clamp(0.72, 1.45);

            // One bar for each picture.
            let bars = scenes.len() as f32;
            let line = Rect { min: vec2(a.left(), s.top() + if narrow { 16. } else { 44. }), max: vec2(a.right(), s.top() + if narrow { 19. } else { 47. }) };
            let each = (line.width() - 4. * (bars - 1.)) / bars;
            for n in 0..scenes.len() {
                let b = rect(line.left() + n as f32 * (each + 4.), line.top(), each, 3.);
                ui.painter().fill(b, Corner::Capsule, Color::white(0.24));
                let part = if n < r.scene { 1. } else if n > r.scene || waits { 0. } else if n == last || still { 1. } else { (seen / STAYS) as f32 };
                if part > 0. {
                    ui.painter().fill(sub(b, 0., 0., (each * part.min(1.)).max(3.), 3.), Corner::Capsule, Color::WHITE)
                }
            }
            if icon(ui, "retro-close", rect(a.right() - 34., line.bottom() + 8., 38., 38.), Icon::Close, tr("Close"), false) { close = true }
            text(ui, rect(a.left(), line.bottom() + 16., a.width() - 60., 22.), "Mystify", 14., Weight::Bold, Color::white(0.8));

            let opacity = ui.opacity;
            let mut item = 0;
            // Everything comes in from a little below, one after the other.
            let mut enter = |ui: &mut Ui, r: Rect| -> Rect {
                let t = come(item);
                item += 1;
                ui.opacity = opacity * t;
                r.translate(vec2(0., (1. - t) * 16.))
            };
            let soft = Color::white(0.74);
            match scene {
                Scene::Hello => {
                    let y = a.height() * 0.34;
                    let b = enter(ui, a);
                    let h = words(ui, b, y, tr("Your year in music"), 46. * u, Weight::Bold, WHITE);
                    let b = enter(ui, a);
                    words(ui, b, y + h + 14., tr(if waits { "Looking at what you played…" } else if top.here { "What you played most on this device" } else { "What you played most in the last 12 months" }), 18. * u, Weight::Medium, soft);
                    if waits {
                        ui.opacity = opacity;
                        spinner(ui, vec2(a.center().x, a.top() + y + h + 92. * u), 1.)
                    }
                }
                Scene::Artist | Scene::Song => {
                    let song = scene == Scene::Song;
                    let side = (270. * u).min(a.width() * 0.78).min(a.height() * 0.48);
                    let mut y = a.height() * 0.5 - side * 0.5 - 120. * u;
                    let b = enter(ui, a);
                    y += words(ui, b, y.max(20.), tr(if song { "The song you came back to most" } else { "The artist you stayed with" }), 19. * u, Weight::Semibold, soft) + 24. * u;
                    let b = enter(ui, a);
                    let t = come(1);
                    let place = Rect::from_center_size(vec2(b.center().x, b.top() + y.max(40.) + side * 0.5), Vec2::splat(side * (0.94 + 0.06 * t)));
                    let (art, round, name, more) = if song {
                        let t = &top.songs[0];
                        (t.art.clone(), false, item_title(&t.uri, &t.title).to_owned(), t.artist_names.clone())
                    } else {
                        (top.artists[0].art.clone(), true, top.artists[0].title.clone(), String::new())
                    };
                    self.cover(ui, place, &art, round, if song { Icon::Music } else { Icon::User });
                    let b = enter(ui, a);
                    let y = y.max(40.) + side + 26. * u;
                    let h = words(ui, b, y, &name, if song { 32. } else { 40. } * u, Weight::Bold, WHITE);
                    if song {
                        let b = enter(ui, a);
                        words(ui, b, y + h + 6., &more, 17. * u, Weight::Medium, soft);
                        let b = enter(ui, a);
                        let label = tr("Play");
                        let w = ui.ctx.measure(label, 14., Weight::Semibold).x + 56.;
                        if pill(ui, "retro-play", rect(b.center().x - w * 0.5, b.top() + (y + h + 44. * u).min(a.height() - 44.), w, 40.), label, Some(Icon::Play), true) { play = Some(1) }
                    }
                }
                Scene::Artists | Scene::Songs => {
                    let songs = scene == Scene::Songs;
                    let rows = if songs { top.songs.len() } else { top.artists.len() }.min(5);
                    let high = (74. * u).min((a.height() - 150. * u) / rows as f32);
                    let y = (a.height() - high * rows as f32 - 130. * u) * 0.5;
                    let b = enter(ui, a);
                    let h = words(ui, b, y.max(0.), tr(if songs { "Your songs" } else { "Your artists" }), 34. * u, Weight::Bold, WHITE);
                    for n in 0..rows {
                        let b = enter(ui, a);
                        let wide = b.width().min(430. * u);
                        let line = sub(b, (b.width() - wide) * 0.5, y.max(0.) + h + 22. * u + n as f32 * high, wide, high);
                        let side = high - 14.;
                        let number = (n + 1).to_string();
                        text(ui, rect(line.left(), line.center().y - 14. * u, 34. * u, 28. * u), &number, 21. * u, Weight::Bold, accent);
                        let (art, name, more) = if songs {
                            let t = &top.songs[n];
                            (t.art.clone(), item_title(&t.uri, &t.title).to_owned(), t.artist_names.clone())
                        } else {
                            (top.artists[n].art.clone(), top.artists[n].title.clone(), String::new())
                        };
                        self.cover(ui, rect(line.left() + 38. * u, line.center().y - side * 0.5, side, side), &art, !songs, if songs { Icon::Music } else { Icon::User });
                        let x = 38. * u + side + 16.;
                        let w = line.width() - x;
                        if more.is_empty() {
                            text(ui, rect(line.left() + x, line.center().y - 14. * u, w, 28. * u), &name, 20. * u, Weight::Bold, WHITE)
                        } else {
                            text(ui, rect(line.left() + x, line.center().y - 23. * u, w, 25. * u), &name, 18. * u, Weight::Bold, WHITE);
                            text(ui, rect(line.left() + x, line.center().y + 3. * u, w, 20. * u), &more, 14. * u, Weight::Medium, soft)
                        }
                    }
                    if songs {
                        let b = enter(ui, a);
                        let label = tf("Play all {n}", &[("n", &top.songs.len().to_string())]);
                        let w = ui.ctx.measure(&label, 14., Weight::Semibold).x + 56.;
                        let at = (y.max(0.) + h + 40. * u + rows as f32 * high).min(a.height() - 42.);
                        if pill(ui, "retro-all", rect(b.center().x - w * 0.5, b.top() + at, w, 40.), &label, Some(Icon::Play), true) { play = Some(top.songs.len()) }
                    }
                }
                Scene::Variety => {
                    let (many, most) = variety(&top.songs);
                    let mut y = a.height() * 0.26;
                    let b = enter(ui, a);
                    y += words(ui, b, y, &tf("Your {n} top songs come from", &[("n", &top.songs.len().to_string())]), 19. * u, Weight::Semibold, soft) + 8.;
                    let b = enter(ui, a);
                    y += words(ui, b, y, &tf("{n} artists", &[("n", &many.to_string())]), 54. * u, Weight::Bold, WHITE) + 26. * u;
                    if let Some((name, times)) = most {
                        let b = enter(ui, a);
                        words(ui, b, y, &tf("{artist} is there {n} times", &[("artist", &name), ("n", &times.to_string())]), 20. * u, Weight::Semibold, soft);
                    }
                }
                Scene::Here => {
                    let stats = r.stats.as_ref().unwrap();
                    let mut y = a.height() * 0.26;
                    let b = enter(ui, a);
                    y += words(ui, b, y, tr("In Mystify you listened for"), 19. * u, Weight::Semibold, soft) + 8.;
                    let b = enter(ui, a);
                    y += words(ui, b, y, &duration(stats.heard), 50. * u, Weight::Bold, WHITE) + 26. * u;
                    let b = enter(ui, a);
                    let h = hour(stats);
                    words(ui, b, y, &tf("Mostly between {from} and {to}", &[("from", &format!("{h}:00")), ("to", &format!("{}:00", (h + 1) % 24))]), 20. * u, Weight::Semibold, soft);
                    let b = enter(ui, a);
                    words(ui, b, a.height() - 46., tr("Only counts what was played on this device."), 13., Weight::Medium, Color::white(0.55));
                }
                Scene::End => {
                    let b = enter(ui, a);
                    let h = words(ui, b, 14. * u, tr("Your year in music"), 32. * u, Weight::Bold, WHITE);
                    let column = (a.width() - 24.) * 0.5;
                    let high = 52. * u;
                    let y = 14. * u + h + 30. * u;
                    for (x, title, songs) in [(0., tr("Your artists"), false), (column + 24., tr("Your songs"), true)] {
                        let b = enter(ui, a);
                        text(ui, sub(b, x, y, column, 24. * u), title, 15. * u, Weight::Bold, accent);
                        for n in 0..5 {
                            let (name, art) = if songs {
                                let Some(t) = top.songs.get(n) else { break };
                                (item_title(&t.uri, &t.title).to_owned(), t.art.clone())
                            } else {
                                let Some(t) = top.artists.get(n) else { break };
                                (t.title.clone(), t.art.clone())
                            };
                            let line = sub(b, x, y + 34. * u + n as f32 * high, column, high);
                            let side = 40. * u;
                            self.cover(ui, sub(line, 0., (high - side) * 0.5, side, side), &art, !songs, if songs { Icon::Music } else { Icon::User });
                            text(ui, sub(line, side + 12., high * 0.5 - 11. * u, column - side - 12., 22. * u), &name, 15.5 * u, Weight::Semibold, WHITE)
                        }
                    }
                    let b = enter(ui, a);
                    let labels = [(tr("Save as picture"), Icon::Photo, false), (tr("Copy picture"), Icon::Copy, true)];
                    let labels = &labels[..if phone::handheld() { 1 } else { 2 }];
                    let wide: Vec<f32> = labels.iter().map(|l| ui.ctx.measure(l.0, 14., Weight::Semibold).x + 56.).collect();
                    let mut x = b.center().x - (wide.iter().sum::<f32>() + 10. * (wide.len() - 1) as f32) * 0.5;
                    let y = (y + 58. * u + 5. * high).min(a.height() - 42.);
                    for (l, w) in labels.iter().zip(wide) {
                        if pill(ui, l.0, rect(x, b.top() + y, w, 40.), l.0, Some(l.1), !l.2) { share = Some(l.2) }
                        x += w + 10.
                    }
                }
            }
            ui.opacity = opacity;
        });

        if let Some(copy) = share {
            let (many, _) = variety(&top.songs);
            let first = match r.stats.as_ref().filter(|s| s.heard >= 20 * 3_600_000) {
                // Less than that looks like all of the year.
                Some(s) => (tr("Listened in Mystify").to_owned(), duration(s.heard)),
                None => (tr("Songs").to_owned(), top.songs.len().to_string()),
            };
            self.jobs.share_picture(Picture {
                title: civil_from_days(local_time().0).0.to_string(),
                dates: tr(if top.here { "On this device" } else { "Last 12 months" }).into(),
                numbers: [first, (tr("Artists").into(), many.to_string())],
                artists: top.artists.iter().take(5).map(|a| a.title.clone()).collect(),
                songs: top.songs.iter().take(5).map(|t| (item_title(&t.uri, &t.title).to_owned(), t.artist_names.clone())).collect(),
                accent,
            }, copy)
        }
        let songs = play.map(|n| top.songs[..n.min(top.songs.len())].to_vec());
        if let Some(songs) = songs {
            self.start(tr("Your year in music"), "", &songs, 0)
        }
        if step != 0 && !waits {
            let to = (r.scene as i32 + step).clamp(0, last as i32) as usize;
            if to != r.scene {
                (r.scene, r.seen) = (to, 0.)
            }
        }
        if !held || r.seen < 1.5 {
            ctx.request_repaint()
        } else if waits {
            ctx.request_repaint_after(Duration::from_millis(33))
        }
        if !close {
            self.v.retro = Some(r)
        }
        true
    }

    /// Opens it from the listening history.
    pub fn retro_card(&mut self, ui: &mut Ui) {
        let a = row(ui, 76.);
        let (response, h) = hit(ui, "retro-open", a, tr("Your year in music"));
        let c = accent_color();
        ui.painter().gradient(a, 14., c.fade(0.30 + 0.08 * h), c.fade(0.08), vec2(1., 0.35));
        ui.painter().stroke(a, 14., 1., tone(0.08));
        text(ui, sub(a, 18., 16., a.width() - 80., 24.), tr("Your year in music"), 17., Weight::Bold, WHITE);
        text(ui, sub(a, 18., 41., a.width() - 80., 20.), tr("What you played most in the last 12 months"), 13.5, Weight::Regular, MUTED);
        ui.painter().icon(vec2(a.right() - 32., a.center().y), 20., Icon::Play, text_color());
        ui.space(10.);
        if response.clicked() {
            self.open_retro(ui.ctx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_need_something_to_show() {
        let song = |n: usize| Track { uri: format!("spotify:track:{n}"), artists: vec![ArtistRef { uri: String::new(), name: format!("A{}", n % 7) }], ..Default::default() };
        let mut r = Retro { scene: 0, seen: 0., at: 0., step: 0, close: false, top: None, stats: None };
        assert_eq!(r.scenes(), [Scene::Hello]);
        r.top = Some(YearTop { songs: (0..2).map(song).collect(), ..Default::default() });
        assert_eq!(r.scenes(), [Scene::Hello, Scene::Song, Scene::End]);
        r.top = Some(YearTop { songs: (0..50).map(song).collect(), ..Default::default() });
        assert_eq!(r.scenes(), [Scene::Hello, Scene::Song, Scene::Songs, Scene::Variety, Scene::End]);
        // 50 songs of seven artists, and the first of them has one more.
        assert_eq!(variety(&r.top.unwrap().songs), (7, Some(("A0".into(), 8))));
        assert_eq!(variety(&[song(1), song(2)]).1, None);
    }
}
