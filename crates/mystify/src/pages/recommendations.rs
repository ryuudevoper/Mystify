//! Playlist recommendations shelf.
use super::*;

impl Desk {
    /// Renders a Spotify-style "Recommended" section at the bottom of owned
    /// playlists with album covers, Add buttons, and a Refresh control.
    pub(super) fn playlist_recommendations(&mut self, ui: &mut Ui, l: &PlaylistPage) {
        if !l.uri.starts_with("spotify:playlist:") {
            return;
        }
        let seeds: Vec<String> = l
            .tracks
            .iter()
            .filter(|t| t.uri.starts_with("spotify:track:"))
            .map(|t| t.uri.clone())
            .collect();
        if seeds.is_empty() {
            return;
        }
        let w = ui.available_width();
        let flat = css::spotify();
        if self.extra.playlist_recs_closed {
            ui.space(22.);
            let bar = row(ui, 44.);
            let (r, h) = hit(ui, ("rec-open", &l.uri), bar, tr("Show recommendations"));
            let rad = if flat { 6. } else { 12. };
            ui.painter().fill(bar, rad, tone(0.03 + 0.05 * h));
            ui.painter().stroke(bar, rad, 1., tone(0.10 + 0.06 * h));
            ui.painter().icon(vec2(bar.left() + 18., bar.center().y), 16., Icon::ChevronDown, muted_color().lerp(text_color(), h));
            let title = tr("Recommended");
            let tw = ui.ctx.measure(title, 14.5, Weight::Semibold).x;
            text(ui, sub(bar, 34., 0., tw + 4., 44.), title, 14.5, Weight::Semibold, text_color());
            let show_label = tr("Show");
            let sw = (ui.ctx.measure(show_label, 12.5, Weight::Semibold).x + 26.).min(100.);
            if w >= 460. {
                let desc_x = 34. + tw + 12.;
                let desc_w = (w - sw - 24. - desc_x).max(0.);
                if desc_w > 60. {
                    text(ui, sub(bar, desc_x, 0., desc_w, 44.), tr("Based on what's in this playlist"), 12.5, Weight::Regular, muted_color());
                }
            }
            let show_rect = sub(bar, w - sw - 8., 8., sw, 28.);
            ui.painter().fill(show_rect, Corner::Capsule, tone(0.05 + 0.08 * h));
            ui.painter().stroke(show_rect, Corner::Capsule, 1., tone(0.14 + 0.08 * h));
            center(ui, show_rect, show_label, 12.5, Weight::Semibold, text_color());
            if r.clicked() {
                self.extra.playlist_recs_closed = false;
                self.save();
            }
            return;
        }
        let existing: HashSet<&str> = l.tracks.iter().map(|t| t.uri.as_str()).collect();
        let blocked: HashSet<&str> = self.extra.blocked_artists.iter().map(String::as_str).collect();
        let is_blocked = |t: &Track| t.artists.iter().any(|a| !a.uri.is_empty() && blocked.contains(a.uri.as_str()));

        if self.v.playlist_recs.len() > 16 && !self.v.playlist_recs.contains_key(&l.uri) {
            if let Some(evict) = self.v.playlist_recs.keys().find(|k| *k != &l.uri).cloned() {
                self.v.playlist_recs.remove(&evict);
            }
        }
        if let Some(entry) = self.v.playlist_recs.get_mut(&l.uri) {
            entry.prune_existing(&existing, is_blocked);
        }

        ui.space(28.);
        let div = row(ui, 1.);
        ui.painter().fill(div, 0., tone(0.09));
        ui.space(18.);

        let head = row(ui, 46.);
        let btn_label = tr("Refresh");
        let btn_w = (ui.ctx.measure(btn_label, 12.5, Weight::Semibold).x + 38.).min(140.);
        let close_w = 30.;
        let controls_w = btn_w + 8. + close_w;
        let head_text_w = (w - controls_w - 14.).max(40.);
        text(ui, sub(head, 0., 0., head_text_w, 24.), tr("Recommended"), 20., Weight::Bold, text_color());
        text(ui, sub(head, 0., 26., head_text_w, 18.), tr("Based on what's in this playlist"), 13., Weight::Regular, muted_color());

        let (loading, failed, shown_len) = self
            .v
            .playlist_recs
            .get(&l.uri)
            .map_or((false, false, 0), |e| (e.loading, e.failed, e.shown.len()));
        let refresh_rect = sub(head, w - controls_w, 8., btn_w, 30.);
        let (rr, rh) = hit(ui, ("rec-refresh", &l.uri), refresh_rect, btn_label);
        ui.painter().fill(refresh_rect, Corner::Capsule, tone(0.06 + 0.08 * rh));
        ui.painter().stroke(refresh_rect, Corner::Capsule, 1., tone(0.14 + 0.10 * rh));
        ui.painter().icon(vec2(refresh_rect.left() + 14., refresh_rect.center().y), 14., Icon::Repeat, text_color().fade(if loading { 0.45 } else { 1. }));
        text(ui, sub(refresh_rect, 26., 0., btn_w - 32., 30.), btn_label, 12.5, Weight::Semibold, text_color().fade(if loading { 0.45 } else { 1. }));

        let close_rect = sub(head, w - close_w, 8., close_w, 30.);
        let close_tip = tr("Hide recommendations");
        let (cr, ch) = hit(ui, ("rec-close", &l.uri), close_rect, close_tip);
        ui.painter().fill(close_rect, Corner::Capsule, tone(0.06 + 0.08 * ch));
        ui.painter().stroke(close_rect, Corner::Capsule, 1., tone(0.14 + 0.10 * ch));
        ui.painter().icon(close_rect.center(), 15., Icon::ChevronUp, text_color());
        if cr.hovered {
            tooltip(ui.ctx, cr.id, close_rect, close_tip);
        }
        if cr.clicked() {
            self.extra.playlist_recs_closed = true;
            self.save();
            return;
        }

        let mut fetch_seed: Option<String> = None;
        if rr.clicked() && !loading {
            if self.v.offline {
                let has_more = self
                    .v
                    .playlist_recs
                    .get(&l.uri)
                    .is_some_and(|e| e.pool_has_candidates(&existing, is_blocked));
                if !has_more {
                    ui.ctx.toast(
                        Some(Icon::Info),
                        tr("You're offline. Reconnect to refresh recommendations."),
                    );
                } else if let Some(entry) = self.v.playlist_recs.get_mut(&l.uri) {
                    entry.refresh_from_pool(&existing, is_blocked);
                }
            } else {
                let entry = self.v.playlist_recs.entry(l.uri.clone()).or_default();
                let enough = entry.refresh_from_pool(&existing, is_blocked);
                if !enough && !cfg!(test) && !self.jobs.user.is_empty() {
                    entry.seed_offset = entry.seed_offset.wrapping_add(1);
                    fetch_seed = Some(seeds[entry.seed_offset % seeds.len()].clone());
                }
            }
        } else if !loading
            && !failed
            && shown_len == 0
            && head.top() <= ui.clip.bottom() + 600.
            && !self.v.offline
            && !cfg!(test)
            && !self.jobs.user.is_empty()
        {
            let entry = self.v.playlist_recs.entry(l.uri.clone()).or_default();
            fetch_seed = Some(seeds[entry.seed_offset % seeds.len()].clone());
        }

        if let Some(seed) = fetch_seed {
            self.v.playlist_recs_seq = self.v.playlist_recs_seq.wrapping_add(1);
            let seq = self.v.playlist_recs_seq;
            let entry = self.v.playlist_recs.entry(l.uri.clone()).or_default();
            entry.loading = true;
            entry.failed = false;
            entry.seq = seq;
            self.jobs.playlist_recommendations(l.uri.clone(), seed, seq);
        }

        ui.space(12.);
        let shown: Vec<Track> = self
            .v
            .playlist_recs
            .get(&l.uri)
            .map(|e| e.shown.clone())
            .unwrap_or_default();
        let (loading, failed) = self
            .v
            .playlist_recs
            .get(&l.uri)
            .map_or((false, false), |e| (e.loading, e.failed));
        if shown.is_empty() {
            if loading {
                para(ui, tr("Finding recommendations…"));
            } else if failed {
                para(ui, tr("Couldn't load recommendations. Try Refresh."));
            }
            return;
        }

        let flat = css::spotify();
        let show_album = w >= 540.;
        let mut add_clicked: Option<(usize, Track)> = None;
        for (i, track) in shown.iter().enumerate() {
            let a = row(ui, 56.);
            ui.space(2.);
            let add_rect = sub(a, w - 76., 13., 68., 30.);
            let body = sub(a, 0., 0., (w - 84.).max(40.), 56.);
            let (ar, ah) = hit(ui, ("rec-add", &l.uri, &track.uri), add_rect, &format!("{} · {}", tr("Add"), track.title));
            let r = row_hit(ui, ("rec-row", &l.uri, &track.uri), body, &format!("{} · {}", tr("Play once"), track.title));
            let row_id = r.id;
            let inside = r.hovered || self.over(ui, body);
            let body_hover = self.extra.row_hover(ui.ctx, row_id, inside);
            let row_hover = body_hover.max(ah);
            if row_hover > 0.01 {
                ui.painter().fill(a, if flat { 4. } else { 10. }, tone(0.06 * row_hover));
            }
            if r.rect.intersects(&ui.clip) {
                self.v.right_targets.push((r.rect, Menu::track(track.clone(), None)));
            }
            let art_rect = sub(a, 8., 8., 40., 40.);
            self.cover(ui, art_rect, &track.art, false, Icon::Music);
            if body_hover > 0.01 {
                ui.painter().fill(art_rect, 6., Color::black(0.45 * body_hover));
                ui.painter().icon(art_rect.center(), 18., Icon::Play, WHITE.fade(body_hover));
            }

            let title_x = 58.;
            let title_w = if show_album {
                ((w - 150.) * 0.56).max(80.)
            } else {
                (body.width() - title_x - 6.).max(40.)
            };
            let is_now = self.audio.now_playing.as_ref().is_some_and(|n| n.uri == track.uri);
            let title_color = if is_now { accent_color() } else { text_color() };
            text(ui, sub(a, title_x, 9., title_w, 20.), &track.title, 14.5, Weight::Semibold, title_color);
            let mut artist_x = title_x;
            if track.explicit {
                artist_x += explicit_badge(ui, sub(a, artist_x, 30., 14., 18.));
            }
            let artist_w = (title_w - (artist_x - title_x)).max(12.);
            let on_artist = self.artist_line_in(
                ui,
                row_id.with("by"),
                sub(a, artist_x, 30., artist_w, 18.),
                track,
                13.,
                Weight::Regular,
                muted_color(),
            );

            let mut album_clicked = false;
            if show_album {
                let alb_x = title_x + title_w + 16.;
                let alb_w = (w - 88. - alb_x).max(20.);
                if let Some(alb) = &track.album {
                    let alb_rect = sub(a, alb_x, 18., alb_w, 20.);
                    if !alb.uri.is_empty() {
                        if link_text_ex(ui, row_id.with("album"), alb_rect, &alb.name, 13., Weight::Regular, muted_color()).0 {
                            album_clicked = true;
                            self.open(ui.ctx, &alb.uri);
                        }
                    } else {
                        text(ui, alb_rect, &alb.name, 13., Weight::Regular, muted_color());
                    }
                }
            }

            ui.painter().fill(add_rect, Corner::Capsule, tone(0.05 + 0.10 * ah));
            ui.painter().stroke(add_rect, Corner::Capsule, 1., tone(0.24).lerp(accent_color(), ah));
            center(ui, add_rect, tr("Add"), 12.5, Weight::Semibold, text_color());

            if ar.clicked() {
                add_clicked = Some((i, track.clone()));
            } else if (r.clicked() || r.double_clicked) && !album_clicked {
                let clicked_art = ui.ctx.input.pointer.is_some_and(|p| art_rect.contains(p));
                if !self.extra.double_click_to_play || r.double_clicked || clicked_art {
                    self.play_once(ui.ctx, track);
                }
            } else if r.secondary_clicked && !on_artist {
                self.popup(ui.ctx, Menu::track(track.clone(), None));
            }
        }

        if let Some((idx, track)) = add_clicked {
            self.change(ui.ctx, changes::Change::Add(l.uri.clone(), track, l.title.clone()));
            let existing: HashSet<&str> = l.tracks.iter().map(|t| t.uri.as_str()).collect();
            let blocked: HashSet<&str> = self.extra.blocked_artists.iter().map(String::as_str).collect();
            let is_blocked = |t: &Track| t.artists.iter().any(|a| !a.uri.is_empty() && blocked.contains(a.uri.as_str()));
            let mut refill: Option<String> = None;
            if let Some(entry) = self.v.playlist_recs.get_mut(&l.uri) {
                entry.take_added(idx, &existing, is_blocked);
                if entry.shown.len() < 5
                    && entry.pool.is_empty()
                    && !entry.loading
                    && !self.v.offline
                    && !cfg!(test)
                    && !self.jobs.user.is_empty()
                {
                    entry.seed_offset = entry.seed_offset.wrapping_add(1);
                    refill = Some(seeds[entry.seed_offset % seeds.len()].clone());
                }
            }
            if let Some(seed) = refill {
                self.v.playlist_recs_seq = self.v.playlist_recs_seq.wrapping_add(1);
                let seq = self.v.playlist_recs_seq;
                if let Some(entry) = self.v.playlist_recs.get_mut(&l.uri) {
                    entry.loading = true;
                    entry.seq = seq;
                }
                self.jobs.playlist_recommendations(l.uri.clone(), seed, seq);
            }
        }
    }

}
