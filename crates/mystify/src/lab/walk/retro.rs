//! The year in music, on a computer and a phone.
use super::*;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn a_year_is_told_in_pictures() {
    for (name, size, scale) in [("wide", (1600, 900), 1.), ("phone", (894, 1984), 2.)] {
        let mut w = Walk::scaled(size, scale).await;
        w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
        i18n::set(i18n::Language::Portuguese);
        if name == "phone" {
            super::super::super::phone::set_insets([74, 40, 0, 0, 0]);
            super::super::super::phone::HANDHELD.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        w.go(list("m_rain")).await;
        let songs = match w.desk().pages.get(&list("m_rain")).map(AsRef::as_ref) {
            Some(Page::List(l)) => l.tracks.clone(),
            _ => panic!("no songs"),
        };
        let many: Vec<Track> = songs.iter().cycle().take(50).cloned().collect();
        let mut artists: Vec<Card> = Vec::new();
        for t in &songs {
            let Some(a) = t.artists.first() else { continue };
            if !artists.iter().any(|c| c.title == a.name) {
                artists.push(Card { uri: a.uri.clone(), kind: EntityKind::Artist, title: a.name.clone(), subtitle: String::new(), art: t.art.clone(), color: None, round: true, track: None })
            }
        }
        w.app.0.open_retro(&mut w.host.ctx);
        for _ in 0..40 { w.frames(1) }
        w.save(&format!("retro-{name}-0"));
        w.app.0.year_loaded(&mut w.host.ctx, Some(mystify_core::catalog::YearTop { artists: artists.clone(), songs: many.clone(), here: false }));
        // Also without a pointer.
        assert!(w.find(tr("Next")).is_some() && w.find(tr("Previous")).is_some());
        for n in 1..8 {
            w.wait().await;
            w.save(&format!("retro-{name}-{n}"));
            w.tap(Key::Right);
        }
        assert!(w.desk().v.retro.is_some());
        w.tap(Key::Escape);
        w.wait().await;
        assert!(w.desk().v.retro.is_none());
        super::super::super::phone::HANDHELD.store(false, std::sync::atomic::Ordering::Relaxed);
        super::super::super::phone::set_insets([0; 5]);
    }
}
