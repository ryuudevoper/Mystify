//! What living lyrics add can be turned off, one by one and at once.
use super::*;

const SWITCHES: [&str; 10] = [
    "Moving colors behind lyrics",
    "Colors pulse with the beat",
    "More color while nobody sings",
    "Colors spread into the next song",
    "Colors follow the video",
    "Blur lines that aren't sung",
    "Colors in the mini player",
    "Song next to the lyrics",
    "Video fills the side panel",
    "Translation below each line",
];

fn chosen(w: &mut Walk) -> [bool; 10] {
    let e = &w.desk().extra;
    [
        e.no_lyric_live, e.no_lyric_pulse, e.no_lyric_solo, e.no_lyric_spread, e.no_lyric_film,
        e.no_lyric_blur, e.no_lyric_mini, e.lyrics_alone, e.no_side_video, e.no_lyric_translation,
    ]
    .map(|off| !off)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn living_lyrics_are_a_choice() {
    let mut w = Walk::playing(WIDE).await;
    i18n::set(i18n::Language::Portuguese);
    w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
    let page = Route::Lyrics(w.desk().audio.now_playing.clone().unwrap().uri);
    // As if a translation had come. Nothing is asked for where one is there.
    let translate = |w: &mut Walk| {
        if let Some(Page::Lyrics(l)) = w.desk().pages.get(&page).map(Arc::as_ref) {
            let mut l = l.clone();
            l.lines.iter_mut().for_each(|l| l.translation = Some(format!("({})", l.words)));
            w.desk().pages.insert(page.clone(), Arc::new(Page::Lyrics(l)));
        }
    };
    // Whoever runs this may have chosen something else.
    let e = &mut w.desk().extra;
    for off in [
        &mut e.no_lyric_live, &mut e.no_lyric_pulse, &mut &mut e.no_lyric_solo, &mut e.no_lyric_spread, &mut e.no_lyric_film,
        &mut e.no_lyric_blur, &mut e.no_lyric_mini, &mut e.lyrics_alone, &mut e.no_side_video, &mut e.no_lyric_translation,
    ] {
        *off = false
    }
    w.desk().extra.no_living = true;
    w.desk().flip(Pane::Lyrics);
    w.wait().await;
    assert!(w.desk().v.lyrics_open && w.desk().v.pane == Pane::None && !w.desk().living());
    w.save("living-0-official");
    w.desk().flip(Pane::Lyrics);
    translate(&mut w);
    w.desk().extra.no_living = false;
    w.desk().flip(Pane::Lyrics);
    w.wait().await;
    assert!(w.desk().living() && w.desk().v.pane == Pane::Details);
    w.save("living-1-on");
    w.desk().flip(Pane::Lyrics);

    w.desk().v.settings_tab = settings::SettingsTab::Audio;
    w.go(Route::Settings).await;
    w.scroll_to(tr("Use living lyrics"), 200.).await;
    w.save("living-2-settings");
    assert_eq!(chosen(&mut w), [true; 10]);
    // From the last one up, as the first one takes those that belong to it along.
    for (n, label) in SWITCHES.iter().enumerate().rev() {
        w.scroll_to(tr(label), 330.).await;
        w.click(tr(label));
        w.wait().await;
        assert_eq!(chosen(&mut w), std::array::from_fn(|i| i < n), "{label}");
    }
    assert!(w.node_anywhere(tr("Colors pulse with the beat")).is_none());
    w.scroll_to(tr("Moving colors behind lyrics"), 330.).await;
    w.click(tr("Moving colors behind lyrics"));
    w.wait().await;
    w.scroll_to(tr("Use living lyrics"), 200.).await;
    w.click(tr("Use living lyrics"));
    w.wait().await;
    assert!(w.desk().extra.no_living && !w.desk().living() && !w.desk().pages.contains_key(&page));
    assert!(!SWITCHES.iter().any(|l| w.node_anywhere(tr(l)).is_some()));
    w.save("living-3-off");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn an_update_is_told_and_explained() {
    for (skin, tag, size) in [(Skin::Spotify, "flat", NORMAL), (Skin::Glass, "glass", SMALL)] {
        let mut w = Walk::new(size).await;
        w.app.0.set_skin(&mut w.host.ctx, skin);
        i18n::set(i18n::Language::Portuguese);
        w.desk().extra.compact = true;
        w.desk().extra.dismissed_update.clear();
        w.desk().updater.simulate_update(Some("99.0.0"));
        w.desk().updater.check_now();
        w.wait().await;
        w.save(&format!("update-{tag}-1-sheet"));
        w.click(tr("Not Now"));
        w.wait().await;
        assert!(!w.desk().updater.visible());
        w.save(&format!("update-{tag}-0-icon"));
        let icon = tf("Update to {version}", &[("version", "99.0.0")]);
        // It is looked up again, as there may be a newer one by now.
        w.desk().updater.simulate_update(Some("99.0.0"));
        w.click(&icon);
        w.wait().await;
        assert!(w.desk().updater.visible() && w.find(tr("Update Now")).is_some());
        w.click(tr("Not Now"));
        w.wait().await;
        w.desk().v.settings_tab = settings::SettingsTab::System;
        w.go(Route::Settings).await;
        w.scroll_to(tr("Tell me about updates"), 330.).await;
        w.save(&format!("update-{tag}-2-settings"));
        w.click(tr("Tell me about updates"));
        w.wait().await;
        assert!(w.desk().extra.no_updates && w.find(&icon).is_none());
    }
}
