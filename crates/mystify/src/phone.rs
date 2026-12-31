//! The layout for telephones and other narrow screens. The pages, the big player and the panels
//! are those of the large layouts, so what is changed there is changed here as well.
use super::*;
use rust_glass::widgets::popup::popup_at;
use std::sync::atomic::{AtomicU32, Ordering};

/// Narrower than this there is no room for a library next to the page. No window gets there,
/// as it stops at [`MIN_SIZE`].
const WIDEST: f32 = 600.;
const HEAD: f32 = 58.;
const TABS: f32 = 54.;
const BAR: f32 = 56.;
pub const SIDE: f32 = 16.;

/// What the system draws over the top and the bottom of the screen, the height of the keyboard,
/// and what it draws over the left and the right, in pixels.
static INSETS: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_insets(all: [u32; 5]) {
    for (to, px) in INSETS.iter().zip(all) {
        to.store(px, Ordering::Relaxed)
    }
}

/// How much of the screen the keyboard covers.
fn keyboard(ctx: &Context) -> f32 {
    INSETS[2].load(Ordering::Relaxed) as f32 / ctx.pixels_per_point.max(0.1)
}

pub fn narrow(ctx: &Context) -> bool {
    ctx.screen.width() < WIDEST
}

/// Whether this is a telephone that lies on its side.
pub fn lying(ctx: &Context) -> bool {
    handheld() && ctx.screen.width() > ctx.screen.height() && ctx.screen.height() < WIDEST
}

static TILT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// How far the device is tilted from how it is usually held, from -1 to 1.
pub fn tilt() -> Vec2 {
    let [x, y] = [0, 1].map(|n: usize| f32::from_bits(TILT[n].load(Ordering::Relaxed)));
    vec2(x, y)
}
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_tilt(x: f32, y: f32) {
    for (to, v) in TILT.iter().zip([x, y]) {
        to.store(if v.is_finite() { v.clamp(-1., 1.) } else { 0. }.to_bits(), Ordering::Relaxed)
    }
}

static SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the battery is low, or the device saves it.
pub fn saving() -> bool {
    SAVING.load(Ordering::Relaxed)
}
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_saving(on: bool) {
    SAVING.store(on, Ordering::Relaxed)
}

/// What a finger is told about what it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buzz {
    /// It is far enough to do something once it lifts.
    Far,
    Done,
    Held,
}
static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn set_quiet(on: bool) {
    QUIET.store(on, Ordering::Relaxed)
}
pub fn buzz(what: Buzz) {
    if QUIET.load(Ordering::Relaxed) {
        return;
    }
    #[cfg(target_os = "android")]
    android::buzz(what);
    #[cfg(not(target_os = "android"))]
    let _ = what;
}

/// Whether this runs on something held in the hand, where there are no windows, keys or folders.
pub fn handheld() -> bool {
    cfg!(target_os = "android") || HANDHELD.load(Ordering::Relaxed)
}
/// Lets the tests see what is only there on a telephone.
pub static HANDHELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The part of the screen that is only ours.
pub fn safe(ctx: &Context) -> Rect {
    ctx.safe_area()
}

/// Tells the toolkit what the system covers. Call it before anything of a frame is laid out.
pub fn cover_edges(ctx: &mut Context) {
    let px = |n: usize| INSETS[n].load(Ordering::Relaxed) as f32 / ctx.pixels_per_point.max(0.1);
    ctx.insets = [px(0), px(1)]
}

/// Where a menu of this size goes: at the bottom, as wide as the screen and in reach of the
/// thumb. Dialogs go to the middle of what the keyboard leaves free.
pub fn sheet(ctx: &Context, size: Vec2, dialog: bool) -> Rect {
    let mut s = safe(ctx).shrink(8.);
    if dialog {
        s.max.y = s.max.y.min(ctx.screen.bottom() - keyboard(ctx) - 8.);
        return Rect::from_center_size(s.center(), vec2(size.x.min(s.width()), size.y.min(s.height())));
    }
    let h = size.y.min(s.height() - 72.);
    rect(s.left(), s.bottom() - h, s.width(), h)
}

/// How far something is pulled up or down until it goes.
const PULL: f32 = 56.;

/// How a finger moved something that can be thrown aside.
#[derive(Default)]
struct Throw {
    /// How far it is drawn from its place.
    by: f32,
    /// 1 to the next, -1 to the one before.
    step: i8,
    /// 1 if it went up instead, -1 if down.
    rise: i8,
    tapped: bool,
    /// How far a finger that is still down has pulled it down.
    down: f32,
    at: Vec2,
}

/// Follows a finger that goes sideways over `a`, and says what it did once it lifts.
fn throw(ui: &mut Ui, name: &str, a: Rect, label: &str) -> Throw {
    let id = ui.make_id(name);
    let r = ui.ctx.interact(id, a, ui.clip, ui.layer, Sense::Drag);
    let layer = ui.layer;
    if let Some(n) = ui.ctx.access_node(id, rust_glass::accessibility::Role::Button, a, layer) {
        n.label(label);
    }
    let (mut moved, mut by): (Vec2, f32) = ui.ctx.get(id.with("throw"));
    if r.pressed {
        moved = Vec2::ZERO
    }
    let mut out = Throw::default();
    if r.held {
        moved += r.delta;
        by = if moved.x.abs() > moved.y.abs() && moved.x.abs() > 8. { moved.x } else { 0. };
        if by == 0. && moved.y > 8. {
            out.down = moved.y - 8.
        }
        // Felt once when it is far enough, and again when it is taken back and forth.
        let far = by.abs() > (a.width() * 0.22).min(90.) || by == 0. && moved.y.abs() > PULL;
        let was: bool = ui.ctx.get(id.with("far"));
        ui.ctx.set(id.with("far"), far);
        if far && !was {
            buzz(Buzz::Far)
        }
    } else {
        ui.ctx.set(id.with("far"), false)
    }
    out.at = ui.ctx.input.pointer.unwrap_or(a.center());
    if r.released {
        let far = (a.width() * 0.22).min(90.);
        if by.abs() > far {
            out.step = if by < 0. { 1 } else { -1 }
        } else if moved.y.abs() > PULL && moved.y.abs() > moved.x.abs() {
            out.rise = if moved.y < 0. { 1 } else { -1 }
        } else {
            out.tapped = moved.length() < 8.
        }
        moved = Vec2::ZERO
    }
    // A screen reader presses without a finger.
    out.tapped |= r.clicked && !r.released;
    if !r.held && by != 0. {
        by *= (-ui.ctx.dt * 16.).exp();
        if by.abs() < 0.5 || ui.ctx.theme.reduce_motion {
            by = 0.
        }
        ui.ctx.request_repaint()
    }
    out.by = by;
    ui.ctx.set(id.with("throw"), (moved, by));
    out
}

/// Draws something that stays above the page, whichever of the two was pressed last.
fn above(ctx: &mut Context, name: &str, a: Rect, add: impl FnOnce(&mut Ui)) {
    let id = Id::new(name);
    let layer = ctx.layer(id, Order::Bar);
    add(&mut Ui::new(ctx, layer, id, a))
}

impl Desk {
    /// Lets a finger push the row of a song to the right, which adds the song to the queue. Returns
    /// where the row is.
    pub fn swipe_row(&mut self, ui: &mut Ui, id: Id, b: Rect, t: &Track) -> Rect {
        const FAR: f32 = 76.;
        if !handheld() || self.extra.no_row_swipe {
            return b;
        }
        let here = ui.ctx.swipe.filter(|s| b.contains(s.origin) && ui.clip.contains(s.origin) && t.is_playable() && t.narration.is_none());
        if let Some(s) = here {
            let far = s.by > FAR;
            let was = self.v.row_swipe.filter(|r| r.0 == id).is_some_and(|r| r.2);
            if far && !was && !s.ended {
                buzz(Buzz::Far)
            }
            // Beyond that it is heavier.
            let by = s.by.clamp(0., FAR) + (s.by - FAR).max(0.) * 0.3;
            self.v.row_swipe = Some((id, by, far && !s.ended));
            if s.ended && far {
                buzz(Buzz::Done);
                self.queue_tracks_batch(ui.ctx, std::slice::from_ref(t))
            }
        } else if let Some((_, by, _)) = self.v.row_swipe.filter(|r| r.0 == id) {
            let by = by * (-ui.ctx.dt * 16.).exp();
            self.v.row_swipe = (by > 0.5 && !ui.ctx.theme.reduce_motion).then_some((id, by, false));
            ui.ctx.request_repaint()
        }
        let Some((_, by, far)) = self.v.row_swipe.filter(|r| r.0 == id && r.1 > 0.) else { return b };
        let part = (by / FAR).min(1.);
        let mut p = ui.painter();
        p.fill(sub(b, 0., 0., by, b.height()), 6., accent_color().fade(if far { 1. } else { 0.28 + 0.3 * part }));
        if by > 22. {
            p.icon(vec2(b.left() + by * 0.5, b.center().y), 20., Icon::Queue, if far { Color::BLACK } else { text_color().fade(part) })
        }
        drop(p);
        b.translate(vec2(by, 0.))
    }
    /// Steps back by one: out of what lies on top, then to the page before, then out of the app.
    pub fn phone_back(&mut self, ctx: &mut Context) {
        let covered = ctx.any_popup_open()
            || self.v.menu.is_some()
            || self.v.save_menu.is_some()
            || self.v.credits.is_some()
            || self.v.artist_modal.is_some()
            || self.v.expanded
            || self.v.pane != Pane::None
            || self.v.lyrics_open
            || self.v.searching
            || self.v.editing
            || self.v.playlist_find_open
            || self.dj.open
            || self.updater.visible();
        if covered {
            self.escape(ctx)
        } else if !self.v.past.is_empty() {
            self.history_back()
        } else {
            #[cfg(target_os = "android")]
            android::leave()
        }
    }

    /// Large lyrics over the whole screen of a telephone that lies on its side, for a desk or a
    /// stand. The controls come with a touch and go again. `false` where there is nothing to show.
    pub fn phone_lying(&mut self, ctx: &mut Context) -> bool {
        if !lying(ctx) {
            self.v.lying_closed = false;
            return false
        }
        let Some(song) = self.audio.now_playing.clone().filter(|_| !self.v.lying_closed) else { return false };
        if std::mem::take(&mut ctx.input.back) {
            self.stand_up();
            return true
        }
        let all = ctx.screen;
        let px = |n: usize| INSETS[n].load(Ordering::Relaxed) as f32 / ctx.pixels_per_point.max(0.1);
        let s = Rect { min: all.min + vec2(px(3), px(0).min(12.)), max: all.max - vec2(px(4), px(1).min(12.)) };
        let words = self.stage_has_lyrics(&song);
        self.dj_button(rect(-99., -99., 32., 32.));
        let color = self.cover_color(Some((&song.art, song.color)));
        let playing = self.audio.is_playing();
        let shown = ctx.time - self.v.lying_touched < 4. || !playing || !words;
        if ctx.input.pressed {
            self.v.lying_touched = ctx.time
        } else if shown && playing && words {
            ctx.request_repaint_after(Duration::from_millis(200))
        }
        let t = ctx.animate_bool(Id::new("lying-tools"), shown, Tuning::new(0.34, 1.)).clamp(0., 1.);
        region(ctx, "lying", all, |ui| {
            ui.clip = all;
            ui.painter().fill(all, 0., Color::BLACK);
            if self.living() {
                self.living_wash(ui, all, 0., false, 1.)
            } else {
                ui.painter().gradient(all, 0., color.lerp(Color::BLACK, 0.45), color.lerp(Color::BLACK, 0.85), vec2(0., 1.))
            }
            let a = s.shrink2(vec2(34., 8.));
            if words {
                self.v.bare_lyrics = true;
                self.verse(ui, a, &song, self.audio.position_ms, true);
                self.v.bare_lyrics = false
            } else {
                let z = (a.height() - 120.).max(80.);
                let art = sub(a, 0., 14., z, z);
                ui.painter().shadow(art, 8., 26., Color::black(0.45));
                self.now_cover(ui, art);
                let left = z + 32.;
                text(ui, sub(a, left, 14. + z * 0.5 - 40., a.width() - left - 60., 40.), item_title(&song.uri, &song.title), 30., Weight::Bold, WHITE);
                text(ui, sub(a, left, 14. + z * 0.5 + 6., a.width() - left - 60., 26.), &song.artist_names, 18., Weight::Medium, Color::white(0.72))
            }
            if !shown {
                // The first touch only brings the controls, and does not jump to a line.
                let veil = ui.make_id("lying-veil");
                ui.ctx.interact(veil, all, all, ui.layer, Sense::Click);
            }
            if t < 0.01 {
                return
            }
            ui.opacity *= t;
            ui.enabled &= shown;
            let foot = sub(all, 0., all.height() - 150., all.width(), 150.);
            ui.painter().gradient(foot, 0., Color::black(0.), Color::black(0.86), vec2(0., 1.));
            ui.painter().gradient(sub(all, 0., 0., all.width(), 70.), 0., Color::black(0.45), Color::black(0.), vec2(0., 1.));
            if icon(ui, "lying-close", sub(a, a.width() - 34., 2., 40., 40.), Icon::Close, tr("Close player"), false) {
                self.stand_up()
            }
            let row = sub(a, 0., a.height() - 62. + (1. - t) * 10., a.width(), 50.);
            let side = (row.width() * 0.5 - 150.).max(60.);
            if words {
                self.now_cover(ui, sub(row, 0., 2., 46., 46.));
                text(ui, sub(row, 58., 4., side - 100., 22.), item_title(&song.uri, &song.title), 15., Weight::Semibold, WHITE);
                text(ui, sub(row, 58., 25., side - 100., 20.), &song.artist_names, 13., Weight::Regular, Color::white(0.7));
            }
            self.transport(ui, row.center(), 1.);
            self.heart(ui, "lying-like", sub(row, row.width() - 40., 5., 40., 40.), &song, 1.1);
            self.phone_progress(ui, sub(row, 0., -40., row.width(), 40.))
        });
        true
    }
    fn stand_up(&mut self) {
        self.v.lying_closed = true;
        #[cfg(target_os = "android")]
        android::rotate(false)
    }

    pub fn phone_layout(&mut self, ctx: &mut Context) {
        let (all, s) = (ctx.screen, safe(ctx));
        self.v.library_typing = false;
        self.v.playlist_find_typing = false;
        // The library is a page of its own here, with the filters on it.
        (self.v.rail, self.v.library_narrow, self.v.library_open) = (true, true, false);
        (self.v.sidebar_hover_open, self.v.sidebar_leave_at) = (false, None);
        self.dj_button(rect(-99., -99., 32., 32.));
        let slide = |ctx: &mut Context, name: &str, on: bool| ctx.animate_bool(Id::new(name), on, Tuning::new(0.30, 1.)).clamp(0., 1.);
        // The lyrics are part of the big player.
        if self.v.lyrics_open || self.v.pane == Pane::Lyrics {
            (self.v.lyrics_open, self.v.lyrics_side) = (false, false);
            if self.v.pane != Pane::None {
                self.v.pane = Pane::None
            }
            self.v.expanded = true;
            self.show_mode(1)
        }
        let side_open = self.v.pane != Pane::None;
        if side_open {
            self.v.last_pane = self.v.pane
        }
        let expand = slide(ctx, "expand", self.v.expanded);
        // The big player goes along with the finger that pulls it down.
        if !std::mem::take(&mut self.v.player_held) && self.v.player_pull > 0. {
            self.v.player_pull *= (-ctx.dt * if self.v.expanded { 15. } else { 7. }).exp();
            if self.v.player_pull < 0.5 || ctx.theme.reduce_motion {
                self.v.player_pull = 0.
            }
            ctx.request_repaint()
        }
        let expand = expand * (1. - (self.v.player_pull / (s.height() * 0.75)).clamp(0., 1.));
        let pane = slide(ctx, "inspector", side_open);
        let flat = css::spotify();

        let tabs = Rect { min: vec2(s.left(), s.bottom() - TABS), max: s.max };
        let bar = rect(s.left() + 8., tabs.top() - BAR - 2., s.width() - 16., BAR);
        let head = rect(s.left(), s.top(), s.width(), HEAD);
        // The flat layout scrolls up to the edges and keeps the margin inside.
        let search = matches!(&self.route, Route::Search(q) if !q.is_empty());
        let margin = if flat && !search { 0. } else { SIDE };
        let page = Rect { min: vec2(s.left() + margin, all.top()), max: vec2(s.right() - margin, all.bottom()) };
        let find = self.v.playlist_find_open && self.can_find() && expand < 0.5;
        let find_rect = rect(s.left() + SIDE, head.bottom(), s.width() - 2. * SIDE, 44.);
        self.v.floating = [
            Rect { min: vec2(all.left(), bar.top()), max: all.max },
            Rect { min: all.min, max: vec2(all.right(), head.bottom()) },
            if find { find_rect } else { Rect::default() },
            if side_open { all } else { Rect::default() },
            Rect::default(),
        ];
        if expand < 0.999 && pane < 0.999 {
            let below = all.bottom() - bar.top() + 16.;
            self.content(ctx, page, (1. - expand * 2.).max(0.), (head.bottom() - all.top() + 8., below), (0., 0.), 1., 0.);
            if flat {
                // Up to the edges, as there is no panel around it.
                self.page_panel(ctx, all, 1. - expand)
            }
            self.v.page_targets = self.v.right_targets.len();
            self.phone_head(ctx, head, 1. - expand);
            // Behind the keyboard they would only be in the way of what is typed.
            if keyboard(ctx) < 80. {
                // It lies above the big player, so it waits until that is nearly gone.
                above(ctx, "phone-foot", all, |ui| {
                    ui.opacity = (1. - expand * 1.7).max(0.);
                    self.phone_tabs(ui, tabs);
                    self.phone_bar(ui, bar)
                })
            }
        }
        if expand > 0.001 {
            self.phone_player(ctx, s, expand)
        }
        if pane > 0.001 {
            let a = s.translate(vec2(0., (1. - pane) * 40.));
            Panel::new("inspector", all).padding(0.).corner(0.).order(Order::Bar).presence(pane).show(ctx, |ui| {
                ui.painter().fill(all, 0., if flat { spotify::panel_color() } else { Color::hex(0x141419).fade(0.72) });
                ui.in_rect("sheet", if flat { a } else { a.shrink(16.) }, |ui| if flat { self.side_panel(ui) } else { self.inspector(ui) })
            })
        }
        self.playlist_find_bar(ctx, find_rect, find, 1.);
        self.recent_searches(ctx);
        self.library_menu(ctx);
        self.phone_more(ctx);
        self.more_menu(ctx, f32::MAX)
    }

    /// Back, search and the profile.
    fn phone_head(&mut self, ctx: &mut Context, a: Rect, shown: f32) {
        let top = ctx.screen.top();
        let scrolled = (self.v.page_scroll / 48.).clamp(0., 1.);
        above(ctx, "phone-head", a, |ui| {
            ui.opacity = shown;
            ui.clip = Rect { min: vec2(a.left(), top), max: a.max + vec2(0., 16.) };
            let ground = css::active().bg_top.unwrap_or(Color::BLACK).fade(0.94 * scrolled);
            {
                // The page goes away under it, the clock of the system included.
                let mut p = ui.painter();
                p.fill(Rect { min: vec2(a.left(), top), max: vec2(a.right(), a.bottom() - 6.) }, 0., ground);
                p.gradient(rect(a.left(), a.bottom() - 6., a.width(), 16.), 0., ground, ground.fade(0.), vec2(0., 1.))
            }
            let mut x = SIDE;
            if !self.v.past.is_empty() {
                if icon(ui, "back", sub(a, 6., 9., 38., 38.), Icon::ChevronLeft, tr("Back"), false) {
                    self.history_back()
                }
                x = 46.
            }
            let mut end = a.width() - SIDE - 30.;
            self.me(ui, sub(a, end, 13., 30., 30.));
            if self.update_icon(ui, sub(a, end - 42., 10., 36., 36.)) {
                end -= 40.
            }
            let field = sub(a, x, 8., end - 12. - x, 40.);
            ui.in_rect("find", field, |ui| {
                let usual = std::mem::replace(&mut ui.ctx.theme.control_height, 40.);
                self.search_box(ui, field.width(), tr("What do you want to play?"));
                ui.ctx.theme.control_height = usual
            })
        })
    }

    /// What is playing, above the tabs. A press anywhere on it opens the big player.
    fn phone_bar(&mut self, ui: &mut Ui, a: Rect) {
        let song = self.audio.now_playing.clone();
        let color = self.cover_color(song.as_ref().map(|t| (&t.art, t.color)));
        let r = throw(ui, "expand", a, tr("Expand player"));
        {
            let mut p = ui.painter();
            p.shadow(a, 8., 14., Color::black(0.5));
            p.fill(a, 8., color.lerp(Color::BLACK, 0.42))
        }
        let clip = std::mem::replace(&mut ui.clip, a.shrink2(vec2(4., 0.)));
        self.now_cover(ui, sub(a, 8. + r.by, 8., 40., 40.));
        let play = sub(a, a.width() - 46., 9., 38., 38.);
        let heart = sub(a, a.width() - 86., 9., 38., 38.);
        let (name, by) = match &song {
            Some(t) => (item_title(&t.uri, &t.title).to_owned(), t.artist_names.clone()),
            None => (tr("Nothing playing").to_owned(), tr("Press play for Liked Songs").to_owned()),
        };
        let line = heart.left() - a.left() - 64.;
        text(ui, sub(a, 58. + r.by, 9., line, 20.), &name, 13.5, Weight::Semibold, WHITE);
        if let Some(device) = self.away_name() {
            // Presses go there, so it has to be seen.
            ui.painter().icon(vec2(a.left() + 65. + r.by, a.top() + 37.), 13., Icon::Devices, accent_color());
            text(ui, sub(a, 76. + r.by, 28., line - 18., 18.), &device, 12., Weight::Semibold, accent_color())
        } else {
            text(ui, sub(a, 58. + r.by, 28., line, 18.), i18n::label(&by), 12., Weight::Regular, Color::white(0.7))
        }
        ui.clip = clip;
        if let Some(t) = song.as_ref().filter(|t| t.narration.is_none()) {
            self.heart(ui, "phone-like", heart, t, 1.)
        }
        let (pr, _) = hit(ui, "phone-play", play, tr(if self.audio.is_playing() { "Pause" } else { "Play" }));
        ui.painter().icon(play.center(), 24., if self.audio.is_playing() { Icon::Pause } else { Icon::Play }, WHITE);
        if pr.clicked() {
            self.toggle()
        } else if r.step != 0 && song.is_some() {
            self.skip(r.step)
        } else if (r.tapped || r.rise > 0) && song.is_some() && !self.v.expanded {
            self.expand_player()
        }
        let part = self.audio.position_ms as f32 / self.audio.duration_ms.max(1) as f32;
        let track = rect(a.left() + 8., a.bottom() - 2., a.width() - 16., 2.);
        ui.painter().fill(track, 1., Color::white(0.22));
        ui.painter().fill(Rect { max: vec2(track.left() + track.width() * part.clamp(0., 1.), track.max.y), ..track }, 1., WHITE);
    }

    /// The other device that plays what is shown here.
    fn away_name(&self) -> Option<String> {
        let id = self.remote_target()?;
        Some(self.v.connect.cluster.as_ref()?.device(id)?.name.clone())
    }

    fn phone_tabs(&mut self, ui: &mut Ui, a: Rect) {
        let bottom = ui.ctx.screen.bottom();
        let ground = css::active().bg_top.unwrap_or(Color::BLACK);
        {
            let mut p = ui.painter();
            p.gradient(rect(a.left(), a.top() - 76., a.width(), 76.), 0., ground.fade(0.), ground, vec2(0., 1.));
            p.fill(Rect { min: a.min, max: vec2(a.right(), bottom) }, 0., ground)
        }
        let tabs = [
            (Icon::Home, "Home", Route::home(), matches!(self.route, Route::Home(_))),
            (Icon::Library, "Library", Route::library(), matches!(self.route, Route::Library(_))),
            (Icon::Clock, "History", Route::Listening, self.route == Route::Listening),
            (Icon::Ellipsis, "More", Route::Settings, matches!(self.route, Route::Settings | Route::Files | Route::Releases | Route::Extensions(_))),
        ];
        let w = a.width() / tabs.len() as f32;
        for (n, (glyph, label, route, on)) in tabs.into_iter().enumerate() {
            let b = sub(a, n as f32 * w, 0., w, a.height());
            let (r, _) = hit(ui, label, b, tr(label));
            let color = if on { text_color() } else { muted_color() };
            ui.painter().icon(vec2(b.center().x, b.top() + 19.), 22., glyph, color);
            center(ui, sub(b, 0., 33., w, 16.), tr(label), 10.5, if on { Weight::Semibold } else { Weight::Medium }, color);
            if label == "More" {
                self.v.rail_more = b;
                if r.clicked() {
                    ui.ctx.toggle_popup(Self::rail_menu_id())
                }
            } else if r.clicked() {
                self.leave_search(ui.ctx);
                self.visit(route)
            }
        }
    }

    /// The big player: the cover, the video of the song or its lyrics, and the controls below.
    fn phone_player(&mut self, ctx: &mut Context, s: Rect, t: f32) {
        let all = ctx.screen;
        let song = self.audio.now_playing.clone();
        let words = self.v.stage.mode == 1 && song.as_ref().is_some_and(|t| self.stage_has_lyrics(t));
        let film = !words && self.video_behind();
        let color = self.cover_color(song.as_ref().map(|t| (&t.art, t.color)));
        // Everything on it goes along with the finger, and the ground behind it stays.
        let s = s.translate(vec2(0., 60. * (1. - t) + self.v.player_pull * 0.8));
        region(ctx, "stage", all, |ui| {
            ui.opacity = (t * 1.5).min(1.);
            ui.clip = all;
            let dark = css::active().bg_top.unwrap_or(Color::BLACK);
            ui.painter().gradient(all, 0., color.lerp(dark, 0.30), color.lerp(dark, 0.88), vec2(0., 1.));
            let wash = ui.ctx.animate_bool(Id::new("living-stage"), if words { self.living() } else { self.living_player() && !film }, Tuning::SMOOTH).clamp(0., 1.);
            if wash > 0.002 {
                ui.painter().fill(all, 0., Color::black(wash));
                self.living_wash(ui, all, 0., false, wash)
            }
            if film {
                // As tall as the screen, and cut at the sides.
                let w = (all.height() * worker::VW as f32 / worker::VH as f32).max(all.width());
                let place = Rect::from_center_size(all.center(), vec2(w, w * worker::VH as f32 / worker::VW as f32));
                self.movie.draw(ui, place, self.audio.is_playing(), (all, 0., Default::default()));
                let mut p = ui.painter();
                p.gradient(sub(all, 0., 0., all.width(), 140.), 0., Color::black(0.5), Color::black(0.), vec2(0., 1.));
                p.gradient(sub(all, 0., all.height() * 0.45, all.width(), all.height() * 0.55), 0., Color::black(0.), Color::black(0.86), vec2(0., 1.))
            }
            let a = s.shrink2(vec2(24., 0.));
            // Lyrics scroll by themselves, so there it is pulled down by its head.
            let head = throw(ui, "stage-head", sub(a, 0., 0., a.width(), 56.), tr("Close player"));
            if icon(ui, "down", sub(a, -10., 8., 40., 40.), Icon::ChevronDown, tr("Close player"), false) {
                self.v.expanded = false;
                self.v.stage.eq_open = false
            }
            let (label, uri) = (self.audio.context_label.clone(), self.audio.context_uri.clone());
            if !label.is_empty() {
                let b = sub(a, 36., 8., a.width() - 72., 40.);
                let (r, _) = hit(ui, "from", b, &label);
                center(ui, b, &label, 13., Weight::Semibold, WHITE);
                if r.clicked() && !uri.is_empty() {
                    self.v.expanded = false;
                    self.open(ui.ctx, &uri)
                }
            }
            self.more_button(ui, sub(a, a.width() - 30., 8., 40., 40.));

            // From the bottom up, so that the controls are always in reach of the thumb.
            let foot = a.bottom() - 18.;
            let tools = rect(a.left(), foot - 40., a.width(), 40.);
            let mid = tools.top() - 48.;
            let line = rect(a.left(), mid - 82., a.width(), 40.);
            let names = rect(a.left(), line.top() - 58., a.width(), 50.);
            let room = Rect { min: vec2(a.left(), a.top() + 60.), max: vec2(a.right(), names.top() - 20.) };
            // The lyrics scroll there, and nothing else is in the way.
            let aside = if words { Throw::default() } else { throw(ui, "stage-throw", room, tr("Cover")) };
            for part in [&head, &aside] {
                if part.down > 0. {
                    (self.v.player_pull, self.v.player_held) = (part.down, true)
                }
            }
            if aside.tapped && song.is_some() {
                // Twice on one side of the cover goes ten seconds that way.
                let side = if aside.at.x < room.center().x { -1 } else { 1 };
                let (when, before) = self.v.cover_tapped;
                if ui.ctx.time - when < 0.35 && before == side {
                    self.seek_by(ui.ctx, 10_000 * side as i64);
                    buzz(Buzz::Done);
                    self.v.cover_jump = (ui.ctx.time, side)
                }
                self.v.cover_tapped = (ui.ctx.time, side)
            }
            if aside.step != 0 && song.is_some() {
                self.skip(aside.step)
            } else if aside.rise < 0 || head.rise < 0 {
                self.v.expanded = false;
                self.v.stage.eq_open = false
            }
            let names = names.translate(vec2(aside.by, 0.));
            match &song {
                Some(t) if words => self.verse(ui, room, t, self.audio.position_ms, true),
                _ if film => (),
                _ => {
                    let z = room.width().min(room.height());
                    let art = Rect::from_center_size(room.center() + vec2(aside.by, 0.), Vec2::splat(z));
                    ui.painter().shadow(art, 8., 28., Color::black(0.45));
                    self.now_cover(ui, art)
                }
            }
            let (when, side) = self.v.cover_jump;
            let since = (ui.ctx.time - when) as f32;
            if !words && since < 0.7 {
                let seen = (since / 0.08).min(1.) * ((0.7 - since) / 0.25).min(1.);
                let c = vec2(room.center().x + side as f32 * room.width() * 0.27, room.center().y);
                let mut p = ui.painter();
                p.fill(Rect::from_center_size(c, Vec2::splat(84.)), Corner::Capsule, Color::black(0.5 * seen));
                p.icon(c - vec2(0., 9.), 26., if side < 0 { Icon::Backward } else { Icon::Forward }, Color::white(seen));
                drop(p);
                center(ui, rect(c.x - 40., c.y + 8., 80., 20.), "10 s", 13., Weight::Bold, Color::white(seen));
                ui.ctx.request_repaint()
            }
            match &song {
                Some(t) => {
                    let w = names.width() - 52.;
                    let title = item_title(&t.uri, &t.title);
                    let (r, _) = hit(ui, "stage-title", sub(names, 0., 0., w, 28.), title);
                    text(ui, sub(names, 0., 0., w, 28.), title, 21., Weight::Bold, WHITE);
                    if r.clicked() {
                        self.open_song_release(t);
                    }
                    self.artist_line_in(ui, ui.make_id("stage-by"), sub(names, 0., 29., w, 21.), t, 14.5, Weight::Regular, Color::white(0.72));
                    self.heart(ui, "stage-like", sub(names, names.width() - 40., 5., 40., 40.), t, 1.25)
                }
                None => text(ui, names, tr("Nothing playing"), 21., Weight::Bold, WHITE),
            }
            if song.as_ref().is_some_and(|t| t.narration.is_some()) {
                self.v.seek = None
            } else {
                self.phone_progress(ui, line)
            }
            self.transport(ui, vec2(a.center().x, mid), (a.width() / 268.).clamp(1., 1.45));
            let turns = words && cfg!(target_os = "android");
            let n = if turns { 5. } else { 4. };
            let step = (tools.width() - 40.) / (n - 1.);
            let at = |i: f32| rect(tools.left() - 8. + i * (step + 16. / (n - 1.)), tools.top(), 40., 40.);
            let away = self.away_name();
            if let Some(name) = &away {
                center(ui, sub(tools, 0., 34., tools.width(), 18.), &tf("Playing on {device}", &[("device", name)]), 11.5, Weight::Semibold, accent_color())
            }
            if icon(ui, "stage-devices", at(0.), Icon::Devices, tr("Devices"), away.is_some() || self.v.pane == Pane::Connect) {
                self.flip(Pane::Connect)
            }
            self.v.stage.eq_btn = at(1.);
            if icon(ui, "stage-eq", at(1.), Icon::Sliders, tr("Equalizer"), self.v.stage.eq_open || self.extra.eq_enabled) {
                self.v.stage.eq_open ^= true
            }
            if icon(ui, "stage-words", at(2.), Icon::Lyrics, tr("Lyrics"), self.v.stage.mode == 1) {
                self.show_mode(1 - self.v.stage.mode.min(1))
            }
            #[cfg(target_os = "android")]
            if turns && icon(ui, "stage-turn", at(4.), Icon::Expand, tr("Lyrics on the whole screen"), false) {
                android::rotate(true)
            }
            if icon(ui, "stage-next", at(3.), Icon::MusicQueue, tr("Queue"), self.v.pane == Pane::Queue) {
                self.flip(Pane::Queue)
            }
        });
        if self.v.stage.eq_open && self.v.expanded && t > 0.5 {
            self.stage_eq_popup(ctx)
        }
    }

    /// The seek line over the whole width, with the times below it.
    fn phone_progress(&mut self, ui: &mut Ui, a: Rect) {
        let duration = self.audio.duration_ms.max(1);
        let now = self.seek_line(ui, sub(a, -4., 0., a.width() + 8., 32.));
        let at = |ms: f32| format_ms(ms as u64);
        let y = 25.;
        text(ui, sub(a, 0., y, 80., 16.), &at(now * duration as f32), 11.5, Weight::Medium, Color::white(0.7));
        right(ui, sub(a, a.width() - 80., y, 80., 16.), &at(duration as f32), 11.5, Weight::Medium, Color::white(0.7))
    }

    /// The pages that have no tab.
    fn phone_more(&mut self, ctx: &mut Context) {
        let id = Self::rail_menu_id();
        let anchor = std::mem::take(&mut self.v.rail_more);
        let (mut to, mut friends) = (None, false);
        popup_at(ctx, id, anchor, Some(vec2(anchor.right() - 220., anchor.top() - 270.)), 208., |ui| {
            for (glyph, label, route) in [
                (Icon::Sparkles, "What's New", Route::Releases),
                (Icon::Folder, "Local files", Route::Files),
                (Icon::Layers, "Extensions", Route::extensions()),
                (Icon::Sliders, "Settings", Route::Settings),
            ] {
                if ui.add(MenuItem::new(tr(label)).icon(glyph).checked(self.route == route)).clicked() {
                    to = Some(route)
                }
            }
            friends = ui.add(MenuItem::new(tr("Listening activity")).icon(Icon::User)).clicked();
        });
        if friends {
            ctx.set_popup(id, false);
            self.flip(Pane::Friends)
        }
        if let Some(route) = to {
            ctx.set_popup(id, false);
            if route == Route::Settings { self.go(route) } else { self.visit(route) }
        }
    }
}
