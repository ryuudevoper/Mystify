//! Native `rust-glass` renderer for declarative custom pages registered via `Mystify.pages`.
use super::engine::PageBlock;
use super::*;

#[derive(Clone, Debug)]
pub struct CustomPageDef {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub blocks: Vec<PageBlock>,
}

impl Desk {
    pub fn custom_extension_page(&mut self, ui: &mut Ui, id: &str) {
        let found = self.extensions.runs.iter().find_map(|r| {
            let page = r.pages.iter().find(|p| p.id == id)?;
            Some((r.id, r.name.clone(), page.clone()))
        });
        let Some((run_id, ext_name, page)) = found else {
            if state(
                ui,
                Icon::Layers,
                tr("Page not available"),
                tr("The extension providing this page is not running."),
                Some((tr("Extensions"), Icon::ChevronLeft)),
            ) {
                self.go(Route::extensions());
            }
            return;
        };

        let w = ui.available_width().min(1040.);
        let mut action_to_send: Option<String> = None;
        let mut open_uri: Option<String> = None;
        let mut play_track: Option<Track> = None;

        ui.vertical(w, |ui| {
            ui.spacing = 12.;
            let head = row(ui, 42.);
            let ic = if page.icon.is_empty() { Icon::Layers } else { icon_named(&page.icon) };
            ui.painter().icon(vec2(head.left() + 14., head.center().y), 22., ic, accent_color());
            text(ui, sub(head, 36., 0., (w - 160.).max(80.), 36.), &page.title, 26., Weight::Bold, WHITE);
            right(ui, sub(head, w - 140., 4., 140., 28.), &ext_name, 12.5, Weight::Medium, faint_color());

            for block in &page.blocks {
                match block {
                    PageBlock::Heading { text: heading } => {
                        ui.space(4.);
                        let r = row(ui, 26.);
                        text(ui, r, heading, 17., Weight::Bold, WHITE);
                    }
                    PageBlock::Text { text: body, muted } => {
                        let color = if *muted { muted_color() } else { text_color() };
                        ui.styled_text(body, TextStyle::new(13.5).wrap(w), color);
                    }
                    PageBlock::Stats { items } => {
                        if items.is_empty() {
                            continue;
                        }
                        let cols = items.len().clamp(1, 4);
                        let gap = 10.;
                        let cw = (w - gap * (cols as f32 - 1.)) / cols as f32;
                        for chunk in items.chunks(cols) {
                            let r = row(ui, 76.);
                            for (i, st) in chunk.iter().enumerate() {
                                let card = sub(r, i as f32 * (cw + gap), 0., cw, 76.);
                                ui.painter().fill(card, 12., tone(0.04));
                                ui.painter().stroke(card, 12., 1., tone(0.09));
                                text(ui, sub(card, 12., 10., cw - 24., 18.), &st.label, 12., Weight::Medium, muted_color());
                                text(ui, sub(card, 12., 28., cw - 24., 26.), &st.value, 20., Weight::Bold, WHITE);
                                if let Some(frac) = st.fraction {
                                    let bar = sub(card, 12., 60., cw - 24., 5.);
                                    ui.painter().fill(bar, Corner::Capsule, tone(0.10));
                                    let fw = bar.width() * frac.clamp(0., 1.);
                                    if fw > 1. {
                                        ui.painter().fill(rect(bar.left(), bar.top(), fw, bar.height()), Corner::Capsule, accent_color());
                                    }
                                }
                            }
                        }
                    }
                    PageBlock::Buttons { items } => {
                        ui.horizontal(|ui| {
                            for b in items.iter().take(12) {
                                let bw = button_width(ui, &b.label, 13.5, 32., 84.);
                                let slot = row(ui, 34.);
                                let btn_rect = sub(slot, 0., 0., bw.min(slot.width()), 34.);
                                if pill(ui, ("ext-page-btn", &page.id, &b.id), btn_rect, &b.label, None, b.primary) {
                                    action_to_send = Some(b.id.clone());
                                }
                            }
                        });
                    }
                    PageBlock::Cards { items } => {
                        if items.is_empty() {
                            continue;
                        }
                        let cols = ((w / 180.).floor() as usize).clamp(2, 5);
                        let gap = 12.;
                        let cw = (w - gap * (cols as f32 - 1.)) / cols as f32;
                        let ch = cw * 0.62 + 54.;
                        for chunk in items.chunks(cols) {
                            let r = row(ui, ch);
                            for (i, card_item) in chunk.iter().enumerate() {
                                let card = sub(r, i as f32 * (cw + gap), 0., cw, ch);
                                let (hr, hover) = hit(ui, ("ext-page-card", &page.id, &card_item.id), card, &card_item.title);
                                ui.painter().fill(card, 12., tone(0.04 + 0.05 * hover));
                                ui.painter().stroke(card, 12., 1., tone(0.09 + 0.06 * hover));
                                let img_rect = sub(card, 8., 8., cw - 16., cw * 0.62 - 8.);
                                let art = if card_item.image.starts_with("https://") {
                                    ImageSet {
                                        sources: vec![ImageSource {
                                            url: card_item.image.clone(),
                                            width: Some(300),
                                            height: Some(300),
                                        }],
                                    }
                                } else {
                                    ImageSet::default()
                                };
                                self.cover(ui, img_rect, &art, false, Icon::Music);
                                text(ui, sub(card, 10., img_rect.bottom() - card.top() + 8., cw - 20., 20.), &card_item.title, 13.5, Weight::Semibold, WHITE);
                                if !card_item.subtitle.is_empty() {
                                    text(ui, sub(card, 10., img_rect.bottom() - card.top() + 28., cw - 20., 16.), &card_item.subtitle, 12., Weight::Regular, muted_color());
                                }
                                if hr.clicked() {
                                    if !card_item.uri.is_empty() {
                                        open_uri = Some(card_item.uri.clone());
                                    } else {
                                        action_to_send = Some(card_item.id.clone());
                                    }
                                }
                            }
                        }
                    }
                    PageBlock::Tracks { items } => {
                        for (i, t) in items.iter().take(200).enumerate() {
                            let r = row(ui, 44.);
                            let (hr, hover) = hit(ui, ("ext-page-track", &page.id, &t.uri, i), r, &t.title);
                            if hover > 0.01 {
                                ui.painter().fill(r, 8., tone(0.06 * hover));
                            }
                            text(ui, sub(r, 10., 4., (w - 90.).max(80.), 20.), &t.title, 13.5, Weight::Semibold, WHITE);
                            text(ui, sub(r, 10., 23., (w - 90.).max(80.), 16.), &t.artist, 12., Weight::Regular, muted_color());
                            if t.duration_ms > 0 {
                                let secs = t.duration_ms / 1000;
                                let dur = format!("{}:{:02}", secs / 60, secs % 60);
                                right(ui, sub(r, w - 70., 0., 60., 44.), &dur, 12., Weight::Medium, muted_color());
                            }
                            if hr.clicked() && playable(&t.uri) {
                                play_track = Some(Track {
                                    uri: t.uri.clone(),
                                    title: t.title.clone(),
                                    artist_names: t.artist.clone(),
                                    duration_ms: t.duration_ms,
                                    playable: true,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            }
            ui.space(20.);
        });

        if let Some(action) = action_to_send {
            self.extensions.send_page_action(run_id, id, &action);
        }
        if let Some(uri) = open_uri {
            self.open(ui.ctx, &uri);
        }
        if let Some(track) = play_track {
            self.play_once(ui.ctx, &track);
        }
    }
}
