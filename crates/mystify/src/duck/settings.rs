//! The card in the settings: the connection to Discord and everyone in the call.
use super::{call::{Call, Status, View}, Person};
use crate::*;

impl Desk {
    /// Follows calls while the listener wants it. Works for a hidden window as well.
    pub fn duck_tick(&mut self) {
        if !self.extra.duck.on {
            self.v.call = None;
        } else if let Some(call) = &self.v.call {
            call.set(&self.extra.duck);
        } else {
            self.v.call = Some(Call::follow(self.extra.duck.clone(), self.player.clone()));
        }
    }

    pub fn call_settings(&mut self, ui: &mut Ui) {
        self.settings_card(ui, "calls", tr("Calls on Discord"), tr("Lower the music while people talk"), |this, ui| {
            let on = this.extra.duck.on;
            if this.setting_switch(ui, tr("Lower the music when someone talks"), on) {
                this.extra.duck.on = !on;
                this.duck_tick();
                this.save();
            }
            settings::setting_hint(ui, tr("Only voices count, not the noise of an open microphone. The sound of the call is measured on this computer and never recorded or sent."));
            if !this.extra.duck.on {
                return;
            }
            let view = this.v.call.as_ref().map(Call::view).unwrap_or_default();
            this.call_link(ui, &view);
            let mut lowers = 100 - this.extra.duck.keep.min(100);
            if this.lowers(ui, "duck-all", tr("How much the music goes down"), &mut lowers) {
                this.extra.duck.keep = 100 - lowers;
                this.save();
            }
            let chosen = this.extra.duck.others_off;
            if this.setting_switch(ui, tr("Only for the people I choose"), chosen) {
                this.extra.duck.others_off = !chosen;
                this.save();
            }
            for p in &view.people {
                this.call_person(ui, &p.id, &p.name, p.talks);
            }
            if view.status == Status::InCall {
                settings::setting_hint(ui, tr(if view.people.is_empty() { "Nobody else is in this call." } else { "Each person can lower the music by a different amount, or not at all." }));
            }
            if view.deaf {
                settings::setting_hint(ui, tr("This version of Windows cannot tell voices from noise, so every open microphone counts."));
            }
            let mut away: Vec<_> = this.extra.duck.people.iter().filter(|(id, _)| view.people.iter().all(|p| p.id != **id)).map(|(id, p)| (id.clone(), p.name.clone())).collect();
            away.sort_by_key(|(_, name)| name.to_lowercase());
            if !away.is_empty() && this.fold(ui, "duck-away", tr("People not in this call"), &away.len().to_string()) {
                this.fold_body(ui, |this, ui| {
                    for (id, name) in &away {
                        this.call_person(ui, id, name, false);
                    }
                });
            }
        });
    }

    fn call_link(&mut self, ui: &mut Ui, view: &View) {
        let (text, button) = match view.status {
            Status::Off | Status::Closed => ("Open the Discord app on this computer.", None),
            Status::Unlinked => ("Connect once, so Discord tells who is talking.", Some("Connect")),
            Status::Asking => ("Answer the question that Discord shows.", None),
            Status::Refused => ("Discord did not allow it. Only invited people can use this for now.", Some("Try again")),
            Status::Linked => ("Connected. Waiting for a call.", Some("Disconnect")),
            Status::InCall => ("Connected to your call.", Some("Disconnect")),
        };
        let slot = self.setting_with(ui, tr(text), if button.is_some() { 132. } else { 0. });
        let Some(button) = button else { return };
        if pill(ui, "duck-link", slot, tr(button), None, false) {
            if button == "Disconnect" {
                mystify_core::discord::forget();
                self.v.call = None;
                self.duck_tick();
            } else if let Some(call) = &self.v.call {
                call.link();
            }
        }
    }

    fn call_person(&mut self, ui: &mut Ui, id: &str, name: &str, talks: bool) {
        let keeps = self.extra.duck.keeps(id);
        let slot = self.setting_with(ui, name, 330.);
        if talks {
            ui.painter().fill(rect(slot.left() - 18., slot.center().y - 4., 8., 8.), Corner::Capsule, accent_color());
        }
        let mut on = keeps.is_some();
        let toggle = ui.in_rect(("duck-on", id), sub(slot, slot.width() - 52., 1., 52., 32.), |ui| ui.add(Toggle::new(&mut on).scale(0.86).tint(accent_color())));
        ui.ctx.access_label(toggle.id, &format!("{name}: {}", tr("Lower the music when someone talks")));
        if toggle.changed() {
            self.change_person(id, name, |p| p.off = !on);
        }
        if let Some(keeps) = keeps {
            let mut lowers = 100 - (keeps * 100.).round() as u8;
            if Self::lower_slider(ui, &format!("duck-{id}"), &format!("{name}: {}", tr("How much the music goes down")), sub(slot, 0., 0., slot.width() - 66., 34.), &mut lowers) {
                self.change_person(id, name, |p| p.keep = Some(100 - lowers));
            }
        }
    }

    fn change_person(&mut self, id: &str, name: &str, change: impl FnOnce(&mut Person)) {
        let off = self.extra.duck.keeps(id).is_none();
        let person = self.extra.duck.people.entry(id.to_owned()).or_insert(Person { off, ..Default::default() });
        person.name = name.to_owned();
        change(person);
        self.save();
    }

    fn lowers(&self, ui: &mut Ui, key: &str, label: &str, lowers: &mut u8) -> bool {
        let slot = self.setting_with(ui, label, 264.);
        Self::lower_slider(ui, key, label, slot, lowers)
    }

    fn lower_slider(ui: &mut Ui, key: &str, label: &str, slot: Rect, lowers: &mut u8) -> bool {
        let mut v = *lowers as f32;
        let track = sub(slot, 0., 1., (slot.width() - 56.).max(40.), 32.);
        let r = ui.in_rect(key, track, |ui| ui.add(Slider::new(&mut v, 0.0..=100.).step(5.).width(track.width()).scale(0.72).tint(accent_color())));
        ui.ctx.access_label(r.id, label);
        right(ui, sub(slot, slot.width() - 48., 0., 48., 34.), &format!("{v:.0}%"), 13.5, Weight::Semibold, WHITE);
        let new = v.round() as u8;
        std::mem::replace(lowers, new) != new
    }
}
