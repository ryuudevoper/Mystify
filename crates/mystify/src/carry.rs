//! Takes the settings to another device, as a file or as text for a message.
//!
//! Only what is a matter of taste goes along. What says who someone is, what they play, or where
//! things are on this device stays here.
use super::*;
use crate::settings::setting_hint;
use base64::Engine;
use serde_json::{Map, Value};

const TAKEN: &[&str] = &[
    "skin", "theme", "custom_colors", "bar_tools", "track_columns", "wide_bar", "library_view", "library_sort", "compact", "auto_hide_sidebar",
    "cover_shape", "zoom_percent", "language", "scroll_speed", "double_click_to_play", "close_behavior", "search_plays_all",
    "graphics", "eco", "fps_limit", "reduce", "moving_background", "moving_background_style", "dynamic_accent", "dynamic_theme_scope", "glass_blur",
    "glass_opacity", "glass_tint_strength", "plain", "stage_visualizer", "visualizer_style", "visualizer_color", "canvas", "artwork", "desktop",
    "no_normalize", "volume_level", "no_gapless", "crossfade", "crossfade_length", "manual_crossfade", "audio_quality", "mobile_quality", "download_quality",
    "eq_enabled", "eq_gains", "eq_preset", "eq_pro", "eq_detail", "eq_preamp", "eq_no_spectrum", "eq_effect", "eq_saved", "eq_name", "mix_effects",
    "no_keys", "hotkeys", "hotkey_config", "no_headset_button", "stop_when_closed", "no_row_swipe", "no_buzz", "no_auto_eco",
    "lyric_size", "lyric_mode", "hide_lyric_buttons", "no_furigana", "lyric_latin", "no_living", "no_lyric_live", "lyrics_alone", "no_lyric_pulse", "no_lyric_glint",
    "no_lyric_solo", "no_lyric_spread", "no_lyric_touch", "no_player_live", "no_lyric_voice", "lyric_force", "lyric_long", "lyric_turn", "no_lyric_blur",
    "no_lyric_film", "no_lyric_mini", "no_side_video", "no_lyric_translation", "no_lyric_follow", "no_taskbar_player", "no_taskbar_lyrics", "no_updates",
];
/// What the text begins with, so that nothing else is taken for it.
const MARK: &str = "mystify:1:";
const MOST: u64 = 1 << 20;

pub enum Found {
    Saved(Option<std::path::PathBuf>),
    Read(Option<Map<String, Value>>),
}

fn taken(all: &Extras) -> Map<String, Value> {
    let Ok(Value::Object(all)) = serde_json::to_value(all) else { return Map::new() };
    all.into_iter().filter(|(k, _)| TAKEN.contains(&k.as_str())).collect()
}

/// `now` with what `given` has. Something that does not fit is left as it was.
fn with(now: &Extras, given: &Map<String, Value>) -> Extras {
    let Ok(Value::Object(mut all)) = serde_json::to_value(now) else { return now.clone() };
    for (k, v) in given.iter().filter(|(k, _)| TAKEN.contains(&k.as_str())) {
        let before = all.insert(k.clone(), v.clone());
        if serde_json::from_value::<Extras>(Value::Object(all.clone())).is_err() {
            match before {
                Some(b) => all.insert(k.clone(), b),
                None => all.remove(k),
            };
        }
    }
    serde_json::from_value(Value::Object(all)).unwrap_or_else(|_| now.clone())
}

fn as_text(settings: &Map<String, Value>) -> String {
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = z.write_all(&serde_json::to_vec(settings).unwrap_or_default());
    format!("{MARK}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(z.finish().unwrap_or_default()))
}

/// Reads the text, also from the middle of a message, or the contents of a file.
fn read(text: &str) -> Option<Map<String, Value>> {
    use std::io::Read;
    let bytes = match text.find(MARK) {
        Some(at) => {
            let code: String = text[at + MARK.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            let packed = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(code).ok()?;
            let mut out = Vec::new();
            flate2::read::DeflateDecoder::new(&packed[..]).take(MOST).read_to_end(&mut out).ok()?;
            out
        }
        None => text.trim_start_matches('\u{feff}').as_bytes().to_vec(),
    };
    let Value::Object(all) = serde_json::from_slice(&bytes).ok()? else { return None };
    all.keys().any(|k| TAKEN.contains(&k.as_str())).then_some(all)
}

impl Jobs {
    fn save_settings(&self, settings: Map<String, Value>) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            let folder = offline::default_download_dir();
            let path = folder.join("Mystify settings.json");
            let done = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, serde_json::to_vec_pretty(&settings).unwrap_or_default()));
            j.send(Event::Carried(Found::Saved(done.ok().map(|()| path))))
        });
    }
    #[cfg_attr(target_os = "android", allow(dead_code))]
    fn open_settings(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            let Some(path) = native::pick_settings() else { return };
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MOST);
            let text = small.then(|| std::fs::read_to_string(&path).ok()).flatten();
            j.send(Event::Carried(Found::Read(text.as_deref().and_then(read))))
        });
    }
}

impl Desk {
    pub fn settings_carried(&mut self, ctx: &mut Context, found: Found) {
        match found {
            Found::Saved(Some(path)) => {
                ctx.toast(Some(Icon::Check), tr("Settings saved to Downloads"));
                css::open_folder(&path)
            }
            Found::Saved(None) => ctx.toast(Some(Icon::Warning), tr("Couldn’t save the settings. Check disk space and permissions.")),
            Found::Read(Some(all)) => self.use_settings(ctx, &all),
            Found::Read(None) => ctx.toast(Some(Icon::Warning), tr("There are no Mystify settings in this.")),
        }
    }

    fn use_settings(&mut self, ctx: &mut Context, all: &Map<String, Value>) {
        self.extra = with(&self.extra, all);
        self.extra.validate_eq();
        i18n::set(self.extra.language.unwrap_or_default());
        mystify_core::spclient::set_audio_quality(self.extra.audio_quality);
        mystify_core::spclient::set_metered_quality(self.extra.mobile_quality.unwrap_or(AudioQuality::High));
        self.extra.apply_sound(&self.player);
        self.set_skin(ctx, self.extra.skin.unwrap_or_default());
        self.v.settings_text.clear();
        self.save();
        ctx.toast(Some(Icon::Check), tr("These settings are in use now. Open Mystify again so that all of them count."))
    }

    pub fn carry_settings(&mut self, ui: &mut Ui) {
        self.settings_card(ui, "carry", tr("Take your settings along"), tr("To another computer, your phone or a friend"), |this, ui| {
            setting_hint(ui, tr("Looks, sound, lyrics and shortcuts go along. Your account, history, playlists and folders stay here."));
            ui.space(4.);
            ui.horizontal(|ui| {
                if !phone::handheld() {
                    if action(ui, tr("Save as a file"), Icon::Download, false) {
                        this.jobs.save_settings(taken(&this.extra))
                    }
                    ui.space(8.);
                    if action(ui, tr("Open a file"), Icon::Folder, false) {
                        this.jobs.open_settings()
                    }
                    ui.space(8.);
                }
                #[cfg(target_os = "android")]
                if action(ui, tr("Send as text"), Icon::Share, false) {
                    android::share(&as_text(&taken(&this.extra)))
                }
                #[cfg(not(target_os = "android"))]
                if action(ui, tr("Copy as text"), Icon::Copy, false) {
                    ui.ctx.copy_text(as_text(&taken(&this.extra)));
                    ui.ctx.toast(Some(Icon::Check), tr("Copied. Send it in a message."))
                }
            });
            ui.space(6.);
            let w = ui.available_width().min(460.);
            ui.add(TextEdit::new(&mut this.v.settings_text).hint(tr("Paste the text of settings here")).width(w));
            if !this.v.settings_text.trim().is_empty() {
                ui.space(4.);
                if action(ui, tr("Use these settings"), Icon::Check, true) {
                    let found = read(&this.v.settings_text);
                    this.settings_carried(ui.ctx, Found::Read(found))
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taste_goes_along_and_nothing_else() {
        let mut from = Extras { theme: "Midnight".into(), crossfade_length: 9, no_lyric_glint: true, connect_id: "secret-device".into(), history: vec!["what I looked for".into()], download_dir: Some("D:/Music".into()), ..Default::default() };
        from.eq_gains[2] = 4.5;
        let text = as_text(&taken(&from));
        assert!(text.starts_with(MARK) && text.len() < 6000 && !text.contains(' '), "{}", text.len());
        let given = read(&format!("Olha as minhas: {text}\nabraço")).unwrap();
        let plain = serde_json::to_string(&given).unwrap();
        for private in ["secret-device", "looked for", "D:/Music"] {
            assert!(!plain.contains(private))
        }
        let here = Extras { connect_id: "mine".into(), history: vec!["kept".into()], ..Default::default() };
        let now = with(&here, &given);
        assert_eq!((now.theme.as_str(), now.crossfade_length, now.no_lyric_glint, now.eq_gains[2]), ("Midnight", 9, true, 4.5));
        assert_eq!((now.connect_id.as_str(), now.history.len()), ("mine", 1));
        // A file may come from anywhere.
        let odd: Map<String, Value> = serde_json::from_str(r#"{"theme": 5, "crossfade_length": 7, "connect_id": "taken over", "lyric_mode": "Sideways", "unknown": 1}"#).unwrap();
        let now = with(&here, &odd);
        assert_eq!((now.theme == here.theme, now.crossfade_length, now.connect_id.as_str()), (true, 7, "mine"));
        assert!(read("hello").is_none() && read("{\"a\":1}").is_none() && read(&format!("{MARK}!!")).is_none());
    }

    #[test]
    fn every_name_is_a_setting() {
        // Some are left out while nothing was chosen.
        let chosen = Extras { zoom_percent: Some(90), fps_limit: Some(Default::default()), glass_blur: Some(1.), glass_opacity: Some(1.), glass_tint_strength: Some(1.), lyric_turn: Some(3), ..Default::default() };
        let Value::Object(all) = serde_json::to_value(chosen).unwrap() else { panic!() };
        let gone: Vec<_> = TAKEN.iter().filter(|k| !all.contains_key(**k)).collect();
        assert!(gone.is_empty(), "{gone:?}");
    }
}
