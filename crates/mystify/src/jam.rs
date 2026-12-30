//! Native Spotify Jam UI and session controller inside the Connect / Devices panel.

use super::*;
use mystify_core::jam::{JamJoinMode, JamJoinOutcome, JamSession, JamUpdate, JamUpdateReason, JAM_MAX_MEMBERS};

/// The text to look up for what Spotify or the connection said, and the status in it.
fn pattern(message: &str) -> (String, Option<&str>) {
    let status = message.split_once("(HTTP ").and_then(|(_, rest)| rest.split_once(')')).map(|(status, _)| status);
    (status.map_or_else(|| message.to_owned(), |status| message.replace(status, "{status}")), status)
}

/// The same in the language of the app.
fn in_words(message: &str) -> String {
    let (key, status) = pattern(message);
    tf(&key, &[("status", status.unwrap_or_default())])
}

impl Desk {
    /// True when the account plan is known to be Spotify Free.
    pub fn is_free_account(&self) -> bool {
        let p = self.v.plan.trim();
        p.eq_ignore_ascii_case("free") || p.eq_ignore_ascii_case("open")
    }

    /// True when an active Jam session is currently running.
    pub fn jam_active(&self) -> bool {
        self.v.jam.session.is_some()
    }

    /// Returns `(local_device_id, optional_connection_id)` from the Connect receiver.
    fn jam_connect_ids(&self) -> (String, Option<String>) {
        let snap = self.connect.snapshot();
        let conn = (!snap.connection_id.is_empty()).then_some(snap.connection_id);
        (snap.local_id, conn)
    }

    /// Refreshes the active Jam state from Spotify in the background.
    pub fn jam_sync(&mut self) {
        if self.v.offline {
            return;
        }
        let (local_id, conn) = self.jam_connect_ids();
        let dev = (!local_id.is_empty()).then_some(local_id);
        self.jobs.jam_refresh(dev, conn);
    }

    /// Starts a new Spotify Jam hosted on this device (requires Premium).
    pub fn start_jam(&mut self, ctx: &mut Context) {
        if self.v.offline {
            ctx.toast(Some(Icon::Warning), tr("You are offline."));
            return;
        }
        if self.extra.no_connect {
            self.extra.no_connect = false;
            self.connect.enable(true);
            self.save();
        }
        let (local_id, conn) = self.jam_connect_ids();
        if local_id.is_empty() {
            ctx.toast(Some(Icon::Info), tr("Connect is still starting. Try again in a moment."));
            return;
        }
        self.v.jam.busy = true;
        self.v.jam.error = None;
        self.jobs.jam_start(local_id, conn);
    }

    /// Resolves and previews a pasted Jam link or code.
    pub fn preview_jam_link(&mut self, ctx: &mut Context) {
        let input = self.v.jam.join_input.trim().to_owned();
        if input.is_empty() {
            return;
        }
        if self.v.offline {
            ctx.toast(Some(Icon::Warning), tr("You are offline."));
            return;
        }
        let (_, conn) = self.jam_connect_ids();
        self.v.jam.busy = true;
        self.v.jam.error = None;
        self.v.jam.preview = None;
        self.jobs.jam_preview(input, conn);
    }

    /// Joins a previewed Jam using the selected playback mode.
    pub fn join_previewed_jam(&mut self, ctx: &mut Context) {
        let Some((token, _)) = self.v.jam.preview.clone() else {
            return;
        };
        if self.extra.no_connect {
            self.extra.no_connect = false;
            self.connect.enable(true);
            self.save();
        }
        let (local_id, conn) = self.jam_connect_ids();
        if local_id.is_empty() {
            ctx.toast(Some(Icon::Info), tr("Connect is still starting. Try again in a moment."));
            return;
        }
        let mode = if self.is_free_account() {
            JamJoinMode::ControlOnly
        } else {
            self.v.jam.join_mode
        };
        self.v.jam.busy = true;
        self.v.jam.error = None;
        self.jobs.jam_join(token, local_id, mode, conn);
    }

    /// Copies the Jam invite link to clipboard (generating a short `spotify.link` URL if ready).
    pub fn copy_jam_invite(&mut self, ctx: &mut Context) {
        let url = self
            .v
            .jam
            .invite_url
            .clone()
            .or_else(|| self.v.jam.session.as_ref().and_then(JamSession::share_url));
        if let Some(url) = url {
            ctx.copy_text(url);
            ctx.toast(Some(Icon::Check), tr("Jam invite link copied"));
        } else if let Some(session) = self.v.jam.session.clone() {
            self.jobs.jam_invite_link(session);
        }
    }

    // ---- Event handlers called from session/events.rs ----

    pub(crate) fn on_jam_push(&mut self, ctx: &mut Context, update: JamUpdate) {
        if update.reason.is_session_ended() {
            let kicked = update.reason == JamUpdateReason::YouWereKicked;
            let ended = update.reason == JamUpdateReason::SessionDeleted;
            let had_session = self.v.jam.session.is_some();
            self.v.jam.session = None;
            self.v.jam.invite_url = None;
            self.v.jam.started_locally = false;
            self.v.jam.busy = false;
            if had_session {
                if kicked {
                    ctx.toast(Some(Icon::Info), tr("You were removed from the Jam"));
                } else if ended {
                    ctx.toast(Some(Icon::Info), tr("The Jam has ended"));
                }
            }
            ctx.request_repaint();
            return;
        }
        if let Some(session) = update.session {
            if session.is_inactive_background(self.v.jam.started_locally) {
                self.v.jam.session = None;
                self.v.jam.invite_url = None;
            } else {
                let changed_id = self
                    .v
                    .jam
                    .session
                    .as_ref()
                    .map(|s| s.session_id.as_str())
                    != Some(session.session_id.as_str());
                if changed_id {
                    self.v.jam.invite_url = None;
                    self.jobs.jam_invite_link(session.clone());
                }
                self.v.jam.session = Some(session);
                self.v.jam.preview = None;
                self.v.jam.error = None;
            }
            ctx.request_repaint();
        }
    }

    pub(crate) fn on_jam_current(&mut self, ctx: &mut Context, res: Result<Option<JamSession>, String>) {
        if let Ok(opt) = res {
            match opt {
                Some(session) if !session.is_inactive_background(self.v.jam.started_locally) => {
                    let need_link = self.v.jam.invite_url.is_none();
                    if need_link {
                        self.jobs.jam_invite_link(session.clone());
                    }
                    self.v.jam.session = Some(session);
                }
                _ => {
                    self.v.jam.session = None;
                    self.v.jam.invite_url = None;
                    self.v.jam.started_locally = false;
                }
            }
            ctx.request_repaint();
        }
    }

    pub(crate) fn on_jam_started(
        &mut self,
        ctx: &mut Context,
        res: Result<(JamSession, Option<String>), (bool, String)>,
    ) {
        self.v.jam.busy = false;
        match res {
            Ok((session, link)) => {
                self.v.jam.started_locally = true;
                self.v.jam.invite_url = link.or_else(|| session.share_url());
                self.v.jam.session = Some(session);
                self.v.jam.preview = None;
                self.v.jam.error = None;
                self.v.jam.join_box_open = false;
                ctx.toast(Some(Icon::Check), tr("Jam started"));
            }
            Err((_premium, msg)) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_preview(
        &mut self,
        ctx: &mut Context,
        token: String,
        res: Result<JamSession, String>,
    ) {
        self.v.jam.busy = false;
        match res {
            Ok(session) => {
                if self.is_free_account() {
                    self.v.jam.join_mode = JamJoinMode::ControlOnly;
                }
                self.v.jam.preview = Some((token, session));
                self.v.jam.error = None;
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.preview = None;
                self.v.jam.error = Some(msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_joined(&mut self, ctx: &mut Context, res: Result<JamJoinOutcome, String>) {
        self.v.jam.busy = false;
        match res {
            Ok(outcome) => {
                self.v.jam.invite_url = outcome.session.share_url();
                self.v.jam.session = Some(outcome.session);
                self.v.jam.preview = None;
                self.v.jam.join_input.clear();
                self.v.jam.join_box_open = false;
                self.v.jam.error = None;
                self.v.jam.started_locally = false;
                if outcome.fell_back_to_control {
                    ctx.toast(
                        Some(Icon::Info),
                        tr("Joined on host's speaker (listening on this device requires Premium)"),
                    );
                } else {
                    ctx.toast(Some(Icon::Check), tr("Joined Jam"));
                }
                self.connect.refresh();
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_ended(&mut self, ctx: &mut Context, res: Result<(), String>) {
        self.v.jam.busy = false;
        match res {
            Ok(()) => {
                self.v.jam.session = None;
                self.v.jam.invite_url = None;
                self.v.jam.started_locally = false;
                self.v.jam.error = None;
                ctx.toast(Some(Icon::Check), tr("Jam ended"));
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_left(&mut self, ctx: &mut Context, res: Result<(), String>) {
        self.v.jam.busy = false;
        match res {
            Ok(()) => {
                self.v.jam.session = None;
                self.v.jam.invite_url = None;
                self.v.jam.started_locally = false;
                self.v.jam.error = None;
                ctx.toast(Some(Icon::Check), tr("Left Jam"));
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_kicked(
        &mut self,
        ctx: &mut Context,
        member_id: String,
        res: Result<(), String>,
    ) {
        self.v.jam.busy = false;
        match res {
            Ok(()) => {
                if let Some(s) = self.v.jam.session.as_mut() {
                    s.session_members.retain(|m| m.id != member_id);
                }
                ctx.toast(Some(Icon::Check), tr("Removed from Jam"));
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_queue_only(
        &mut self,
        ctx: &mut Context,
        queue_only: bool,
        res: Result<(), String>,
    ) {
        self.v.jam.busy = false;
        match res {
            Ok(()) => {
                if let Some(s) = self.v.jam.session.as_mut() {
                    s.queue_only_mode = queue_only;
                }
            }
            Err(msg) => {
                let msg = in_words(&msg);
                self.v.jam.error = Some(msg.clone());
                ctx.toast(Some(Icon::Warning), &msg);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn on_jam_invite_link(&mut self, link: Option<String>) {
        if let Some(url) = link {
            self.v.jam.invite_url = Some(url);
        }
    }

    // ---- UI inside the Connect / Devices panel ----

    pub fn jam_section(&mut self, ui: &mut Ui) {
        ui.space(4.);
        let hdr = row(ui, 24.);
        text(ui, sub(hdr, 4., 0., hdr.width() - 8., 24.), tr("JAM"), 11.5, Weight::Bold, FAINT);

        if let Some(session) = self.v.jam.session.clone() {
            self.jam_active_card(ui, &session);
        } else {
            self.jam_idle_card(ui);
        }
    }

    fn jam_idle_card(&mut self, ui: &mut Ui) {
        let free = self.is_free_account();
        let has_preview = self.v.jam.preview.is_some();
        let has_err = self.v.jam.error.is_some();
        let join_open = self.v.jam.join_box_open || has_preview;
        let busy = self.v.jam.busy;

        // Calculate card height dynamically so everything fits cleanly without clipping.
        let mut h = 92.;
        if free {
            h += 22.;
        }
        if join_open {
            h += 44.;
        }
        if has_preview {
            h += 126.;
        }
        if has_err {
            h += 36.;
        }
        let card = row(ui, h);
        surface(ui, card, 18., 0.12);
        let pad = 12.;
        let inner_w = (card.width() - pad * 2.).max(100.);
        let mut y = pad;

        text(
            ui,
            sub(card, pad, y, inner_w - 28., 20.),
            tr("Listen together with Spotify Jam"),
            14.,
            Weight::Semibold,
            WHITE,
        );
        if busy {
            spinner(ui, vec2(card.right() - pad - 10., card.top() + y + 10.), 0.85);
        }
        y += 22.;

        if free {
            text(
                ui,
                sub(card, pad, y, inner_w, 18.),
                tr("Hosting requires Premium · Free accounts can join via link"),
                11.5,
                Weight::Regular,
                MUTED,
            );
            y += 22.;
        }

        // Start a Jam + Join a Jam buttons side-by-side.
        let half = ((inner_w - 8.) * 0.5).max(80.);
        let old_en = ui.enabled;
        ui.enabled = old_en && !busy;
        let start_clicked = pill(
            ui,
            "jam-start",
            sub(card, pad, y + 4., half, 34.),
            tr("Start a Jam"),
            Some(Icon::Wave),
            !free,
        );
        let join_toggle = pill(
            ui,
            "jam-join-toggle",
            sub(card, pad + half + 8., y + 4., inner_w - half - 8., 34.),
            tr("Join a Jam"),
            Some(Icon::Link),
            join_open,
        );
        ui.enabled = old_en;
        if start_clicked {
            if free {
                self.v.jam.error = Some(
                    tr("Starting a Jam requires Spotify Premium. Free accounts can still join a friend's Jam.").into(),
                );
            } else {
                self.start_jam(ui.ctx);
            }
        }
        if join_toggle {
            self.v.jam.join_box_open ^= true;
            if !self.v.jam.join_box_open {
                self.v.jam.preview = None;
                self.v.jam.error = None;
            }
        }
        y += 46.;

        // Paste link / code input row.
        if join_open {
            let go_w = 68.;
            let input_w = (inner_w - go_w - 8.).max(80.);
            let ir = ui.in_rect("jam-link-input", sub(card, pad, y, input_w, 34.), |ui| {
                ui.add(
                    TextEdit::new(&mut self.v.jam.join_input)
                        .hint(tr("Paste Jam link or code"))
                        .width(input_w),
                )
            });
            self.v.editing |= ir.focused;
            let submit = ir.focused && ui.ctx.input.take_key(Key::Enter);
            ui.enabled = old_en && !busy && !self.v.jam.join_input.trim().is_empty();
            let check_clicked = pill(
                ui,
                "jam-preview-btn",
                sub(card, pad + input_w + 8., y, go_w, 34.),
                tr("Find"),
                None,
                false,
            );
            ui.enabled = old_en;
            if (submit || check_clicked) && !busy && !self.v.jam.join_input.trim().is_empty() {
                self.preview_jam_link(ui.ctx);
            }
            y += 44.;
        }

        // Jam preview card (host info + Premium/Free join mode selector + Join button).
        if let Some((_token, preview)) = self.v.jam.preview.clone() {
            let box_r = sub(card, pad, y, inner_w, 118.);
            ui.painter().fill(box_r, 12., tone(0.07));
            ui.painter().stroke(box_r, 12., 1., accent_color().fade(0.32));
            let host = preview.host_member();
            let host_name = host
                .map(|m| m.effective_display_name())
                .unwrap_or("Spotify Jam");
            let host_art = host.map(|m| m.avatar()).unwrap_or_default();
            self.cover(ui, sub(box_r, 10., 10., 34., 34.), &host_art, true, Icon::User);
            text(
                ui,
                sub(box_r, 52., 8., box_r.width() - 62., 19.),
                &tf("{name}'s Jam", &[("name", host_name)]),
                13.5,
                Weight::Semibold,
                WHITE,
            );
            let members_lbl = tf(
                "{count} listening",
                &[("count", &preview.session_members.len().max(1).to_string())],
            );
            text(
                ui,
                sub(box_r, 52., 26., box_r.width() - 62., 16.),
                &members_lbl,
                11.5,
                Weight::Regular,
                MUTED,
            );

            // Playback control mode selector (Listen on this device vs Host's speaker).
            let mut mode_idx = if free || self.v.jam.join_mode == JamJoinMode::ControlOnly {
                1
            } else {
                0
            };
            let mode_labels = [tr("This device"), tr("Host's speaker")];
            if ui
                .in_rect("jam-join-mode", sub(box_r, 10., 50., box_r.width() - 20., 28.), |ui| {
                    ui.add(Segmented::new(&mut mode_idx, &mode_labels).width(box_r.width() - 20.))
                })
                .changed()
            {
                self.v.jam.join_mode = if mode_idx == 0 {
                    JamJoinMode::ListenAndControl
                } else {
                    JamJoinMode::ControlOnly
                };
            }

            ui.enabled = old_en && !busy;
            let join_now = pill(
                ui,
                "jam-confirm-join",
                sub(box_r, 10., 84., box_r.width() - 20., 28.),
                tr("Join Jam"),
                Some(Icon::Play),
                true,
            );
            ui.enabled = old_en;
            if join_now {
                self.join_previewed_jam(ui.ctx);
            }
            y += 126.;
        }

        if let Some(err) = self.v.jam.error.clone() {
            ui.in_rect("jam-error", sub(card, pad, y, inner_w, 32.), |ui| {
                ui.styled_text(&err, TextStyle::new(11.5).weight(Weight::Medium).wrap(inner_w), Color::hex(0xff8e8e));
            });
        }
    }

    fn jam_active_card(&mut self, ui: &mut Ui, session: &JamSession) {
        let is_host = session.is_session_owner;
        let members = &session.session_members;
        let member_rows = members.len().min(8);
        let busy = self.v.jam.busy;
        let has_err = self.v.jam.error.is_some();

        let mut h = 104. + member_rows as f32 * 36.;
        if is_host {
            h += 38.;
        }
        h += 44.; // End / Leave button row
        if has_err {
            h += 30.;
        }

        let card = row(ui, h);
        surface(ui, card, 18., 0.16);
        ui.painter().fill(card, 18., accent_color().fade(0.08));
        ui.painter().stroke(card, 18., 1., accent_color().fade(0.38));

        let pad = 12.;
        let inner_w = (card.width() - pad * 2.).max(100.);
        let mut y = pad;

        // Live header: green pulse dot + Host/Jam title + member count.
        let dot = Rect::from_center_size(vec2(card.left() + pad + 5., card.top() + y + 10.), Vec2::splat(8.));
        ui.painter().fill(dot, Corner::Capsule, accent_color());
        let host_name = session
            .host_member()
            .map(|m| m.effective_display_name())
            .unwrap_or("Spotify");
        let title = if is_host {
            tr("Your Jam").to_owned()
        } else {
            tf("{name}'s Jam", &[("name", host_name)])
        };
        text(ui, sub(card, pad + 16., y, inner_w - 80., 20.), &title, 14.5, Weight::Bold, WHITE);
        let count_lbl = format!("{}/{}", members.len().max(1), JAM_MAX_MEMBERS);
        right(ui, sub(card, pad, y + 1., inner_w, 18.), &count_lbl, 12., Weight::Semibold, accent_color());
        y += 22.;

        let mode_lbl = if session.is_listening {
            tr("Listening on this device")
        } else {
            tr("Playing on host's speaker")
        };
        text(ui, sub(card, pad, y, inner_w, 18.), mode_lbl, 12., Weight::Regular, MUTED);
        y += 24.;

        // Copy invite link button.
        let old_en = ui.enabled;
        ui.enabled = old_en && !busy;
        if pill(
            ui,
            "jam-copy-link",
            sub(card, pad, y, inner_w, 32.),
            tr("Copy invite link"),
            Some(Icon::Copy),
            false,
        ) {
            self.copy_jam_invite(ui.ctx);
        }
        ui.enabled = old_en;
        y += 42.;

        // Participant list with avatars, badges, and Host kick button.
        let mut kick_target: Option<String> = None;
        for (idx, m) in members.iter().take(8).enumerate() {
            let mr = sub(card, pad, y, inner_w, 32.);
            let m_owner = session.is_member_owner(m);
            self.cover(ui, sub(mr, 0., 2., 28., 28.), &m.avatar(), true, Icon::User);
            let can_kick = is_host && !m_owner && !m.is_current_user && !m.id.is_empty();
            let name_w = (mr.width() - 38. - if can_kick { 32. } else { 0. }).max(40.);
            let mut label = m.effective_display_name().to_owned();
            if m_owner {
                label.push_str(" · ");
                label.push_str(tr("Host"));
            } else if m.is_current_user {
                label.push_str(" · ");
                label.push_str(tr("You"));
            }
            text(ui, sub(mr, 36., 0., name_w, 32.), &label, 13., Weight::Medium, WHITE);
            if can_kick {
                ui.enabled = old_en && !busy;
                if icon(
                    ui,
                    ("jam-kick", idx, &m.id),
                    sub(mr, mr.width() - 28., 2., 28., 28.),
                    Icon::Close,
                    tr("Remove from Jam"),
                    false,
                ) {
                    kick_target = Some(m.id.clone());
                }
                ui.enabled = old_en;
            }
            y += 36.;
        }
        if let Some(member_id) = kick_target {
            let (local_id, conn) = self.jam_connect_ids();
            let dev = (!local_id.is_empty()).then_some(local_id);
            self.v.jam.busy = true;
            self.v.jam.error = None;
            self.jobs.jam_kick(session.session_id.clone(), member_id, dev, conn);
        }

        // Host control switch: "Let others change what's playing".
        if is_host {
            let mut guests_can_control = !session.queue_only_mode;
            let sw_row = sub(card, pad, y + 2., inner_w, 30.);
            text(
                ui,
                sub(sw_row, 0., 0., sw_row.width() - 52., 30.),
                tr("Let others control playback"),
                12.5,
                Weight::Medium,
                WHITE,
            );
            let before = guests_can_control;
            ui.enabled = old_en && !busy;
            equalizer::switch(
                ui,
                "jam-guest-control",
                sub(sw_row, sw_row.width() - 48., 0., 48., 30.),
                &mut guests_can_control,
                tr("Let others control playback"),
            );
            ui.enabled = old_en;
            if guests_can_control != before {
                let (_, conn) = self.jam_connect_ids();
                self.v.jam.busy = true;
                self.v.jam.error = None;
                self.jobs.jam_set_queue_only(!guests_can_control, conn);
            }
            y += 38.;
        }

        // End Jam (Host) or Leave Jam (Guest).
        ui.enabled = old_en && !busy;
        let leave_label = if is_host { tr("End Jam") } else { tr("Leave Jam") };
        let leave_clicked = pill(
            ui,
            "jam-end-or-leave",
            sub(card, pad, y + 4., inner_w, 32.),
            leave_label,
            Some(Icon::Close),
            false,
        );
        ui.enabled = old_en;
        if leave_clicked {
            let (local_id, conn) = self.jam_connect_ids();
            let dev = (!local_id.is_empty()).then_some(local_id);
            self.v.jam.busy = true;
            self.v.jam.error = None;
            if is_host {
                self.jobs.jam_end(session.session_id.clone(), dev, conn);
            } else {
                self.jobs.jam_leave(session.session_id.clone(), dev, conn);
            }
        }
        y += 42.;

        if let Some(err) = self.v.jam.error.clone() {
            text(
                ui,
                sub(card, pad, y, inner_w, 26.),
                &err,
                11.5,
                Weight::Medium,
                Color::hex(0xff8e8e),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_known_whatever_their_status() {
        // Another test may use another language meanwhile, so none is chosen here.
        assert_eq!(pattern("Could not start Jam (HTTP 403)."), ("Could not start Jam (HTTP {status}).".into(), Some("403")));
        assert_eq!(pattern("Invalid Spotify link."), ("Invalid Spotify link.".into(), None));
    }
}
