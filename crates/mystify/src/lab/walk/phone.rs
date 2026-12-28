//! The layout for telephones, as large as the screen of a common one.
use super::*;

const PHONE: (u32, u32) = (447, 992);

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn everything_fits_a_phone() {
    let mut w = Walk::scaled((PHONE.0 * 2, PHONE.1 * 2), 2.).await;
    w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
    i18n::set(i18n::Language::Portuguese);
    super::super::super::phone::set_insets(74, 40, 0);
    super::super::super::phone::HANDHELD.store(true, std::sync::atomic::Ordering::Relaxed);
    w.wait().await;
    w.save("phone-00-home-empty");
    w.play("water", 1, 74_000, true).await;
    w.go(Route::home()).await;
    w.save("phone-01-home");
    w.click(tr("Library"));
    w.wait().await;
    assert!(matches!(w.desk().route, Route::Library(_)));
    w.save("phone-02-library");
    w.go(list("m_rain")).await;
    w.save("phone-03-playlist");
    w.go(Route::item("spotify:artist:juno")).await;
    w.save("phone-04-artist");
    w.go(Route::Search("m".into())).await;
    w.save("phone-05-search");
    w.go(Route::Settings).await;
    w.save("phone-06-settings");
    w.go(Route::Listening).await;
    w.save("phone-07-history");
    w.click(tr("More"));
    w.wait().await;
    w.save("phone-08-more");
    w.tap(Key::Escape);
    w.click(tr("Expand player"));
    w.wait().await;
    assert!(w.desk().v.expanded);
    w.save("phone-09-player");
    w.click(tr("Lyrics"));
    w.wait().await;
    w.save("phone-10-lyrics");
    w.click(tr("Queue"));
    w.wait().await;
    w.save("phone-11-queue");
    // Back leaves one thing after another.
    w.events(&[E::Back]);
    w.wait().await;
    assert!(w.desk().v.pane == Pane::None && w.desk().v.expanded);
    w.events(&[E::Back]);
    w.wait().await;
    assert!(!w.desk().v.expanded && w.desk().route == Route::Listening);
    w.events(&[E::Back]);
    w.wait().await;
    assert_eq!(w.desk().route, Route::Settings);
    w.desk().updater.simulated_update = Some(true);
    w.desk().updater.check_now();
    w.wait().await;
    w.save("phone-12-update");
    w.events(&[E::Back]);
    w.wait().await;
    assert!(!w.desk().updater.visible());
}
