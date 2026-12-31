//! The layout for telephones, as large as the screen of a common one.
use super::*;

const PHONE: (u32, u32) = (447, 992);

impl Walk {
    /// Puts a finger down at `from` and lifts it `by` away from there.
    async fn finger(&mut self, from: Vec2, by: Vec2) {
        self.events(&[E::TouchStart(1, from)]);
        for n in 1..=6 {
            self.events(&[E::TouchMove(1, from + by * (n as f32 / 6.))]);
        }
        self.events(&[E::TouchEnd(1, from + by)]);
        self.wait().await
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn everything_fits_a_phone() {
    let mut w = Walk::scaled((PHONE.0 * 2, PHONE.1 * 2), 2.).await;
    w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
    i18n::set(i18n::Language::Portuguese);
    super::super::super::phone::set_insets([74, 40, 0, 0, 0]);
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
    // A menu lies above the buttons of the system, whole and in reach.
    let song = w.desk().audio.now_playing.clone().unwrap();
    {
        let ctx = &mut w.host.ctx;
        w.app.0.popup(ctx, menus::Menu::track(song, None))
    }
    w.wait().await;
    w.save("phone-13-menu");
    let last = w.find(tr("Share")).unwrap();
    assert!(last.y < PHONE.1 as f32 - 20. - 8. - 23., "{last:?}");
    w.events(&[E::Back]);
    w.wait().await;
    assert!(w.desk().v.menu.is_none() && w.find(tr("Share")).is_none());
    // Thrown to the left, the bar goes on to the next song. Up, it opens the player.
    let before = w.desk().player.snapshot().now_playing.clone().unwrap().uri;
    let bar = w.find(tr("Expand player")).unwrap();
    w.finger(bar, vec2(-160., 0.)).await;
    assert_ne!(w.desk().player.snapshot().now_playing.clone().unwrap().uri, before);
    assert!(!w.desk().v.expanded);
    w.finger(bar, vec2(0., -120.)).await;
    assert!(w.desk().v.expanded);
    w.finger(vec2(220., 300.), vec2(0., 160.)).await;
    assert!(!w.desk().v.expanded);
    // What is chosen while another device plays, starts there and not here.
    let own = w.desk().player.snapshot().now_playing.clone().unwrap().uri;
    w.desk().player.send(PlayerCommand::SetPaused(true));
    w.wait().await;
    let connected = {
        let device = |id: &str, name: &str| connect::DeviceView { id: id.into(), name: name.into(), can_play: true, can_transfer: true, can_be_controlled: true, volume_raw: 30000, ..Default::default() };
        let mut player = connect::RemotePlayerView { is_playing: true, duration_ms: 200_000, ..Default::default() };
        player.track.uri = own.clone();
        let cluster = connect::ClusterView { active_device_id: "pc".into(), player, devices: vec![device("pc", "RMATO"), device("phone", "M52")], ..Default::default() };
        connect::ConnectState { local_id: "phone".into(), enabled: true, connected: true, cluster: Some(cluster), ..Default::default() }
    };
    w.desk().extra.connect_id = "phone".into();
    w.desk().extra.no_connect = false;
    w.desk().v.connect = connected;
    w.wait().await;
    assert_eq!(w.desk().plays_away().as_deref(), Some("pc"));
    w.save("phone-14-away");
    let other = Track { uri: "spotify:track:3zOYmiNOuyDL0ClxJcEJ0T".into(), playable: true, ..Default::default() };
    w.desk().single(&other);
    w.wait().await;
    let here = w.desk().player.snapshot();
    assert!(!here.is_playing() && here.now_playing.as_ref().unwrap().uri == own);
    w.desk().v.connect = Default::default();
    w.wait().await;
    w.click(tr("More"));
    w.wait().await;
    w.save("phone-08-more");
    // A press on the bar below it closes the menu, and does not leave it behind.
    let bar = w.find(tr("Expand player")).unwrap();
    w.press(bar);
    w.wait().await;
    assert!(!w.host.ctx.any_popup_open());
    w.events(&[E::Back]);
    w.wait().await;
    w.click(tr("Expand player"));
    w.wait().await;
    assert!(w.desk().v.expanded);
    w.save("phone-09-player");
    // The three dots tell about the song, with nothing that only a computer has.
    w.click(tr("Song options"));
    w.wait().await;
    assert!(w.find(tr("Share")).is_some() && w.find(tr("Download to…")).is_none());
    w.click(tr("Song details"));
    w.wait().await;
    assert!(w.desk().v.pane == Pane::Details);
    w.events(&[E::Back]);
    w.wait().await;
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
    w.desk().updater.simulate_update(Some("99.0.0"));
    w.desk().updater.check_now();
    w.wait().await;
    w.save("phone-12-update");
    w.events(&[E::Back]);
    w.wait().await;
    assert!(!w.desk().updater.visible());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn a_phone_on_its_side_shows_large_lyrics() {
    let mut w = Walk::scaled((PHONE.1 * 2, PHONE.0 * 2), 2.).await;
    w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
    i18n::set(i18n::Language::Portuguese);
    super::super::super::phone::set_insets([48, 0, 0, 60, 90]);
    super::super::super::phone::HANDHELD.store(true, std::sync::atomic::Ordering::Relaxed);
    w.play("water", 1, 74_000, true).await;
    w.save("lying-1-controls");
    assert!(w.find(tr("Close player")).is_some());
    w.click(tr("Close player"));
    w.frames(3);
    assert!(w.desk().v.lying_closed);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn fingers_push_pull_and_tap_twice() {
    let mut w = Walk::scaled((PHONE.0 * 2, PHONE.1 * 2), 2.).await;
    w.app.0.set_skin(&mut w.host.ctx, Skin::Spotify);
    super::super::super::phone::set_insets([74, 40, 0, 0, 0]);
    super::super::super::phone::HANDHELD.store(true, std::sync::atomic::Ordering::Relaxed);
    w.play("water", 1, 74_000, true).await;
    w.go(list("m_rain")).await;
    let song = match w.desk().pages.get(&list("m_rain")).map(AsRef::as_ref) {
        Some(Page::List(l)) => l.tracks[2].clone(),
        _ => panic!("no songs"),
    };
    let at = w.top(&song.title);
    let playing = w.desk().audio.now_playing.clone().unwrap().uri;
    let queued = |w: &mut Walk| w.desk().audio.upcoming.iter().any(|u| u.track.uri == song.uri);
    assert!(!queued(&mut w));
    // Not far enough, and then far enough.
    w.finger(at, vec2(50., 4.)).await;
    assert!(!queued(&mut w));
    w.events(&[E::TouchStart(1, at)]);
    for n in 1..=8 { w.events(&[E::TouchMove(1, at + vec2(14. * n as f32, 0.))]) }
    w.frames(6);
    w.save("phone-swipe");
    w.events(&[E::TouchEnd(1, at + vec2(112., 0.))]);
    w.wait().await;
    assert!(queued(&mut w), "pushed aside, the song is in the queue");
    assert_eq!(w.desk().audio.now_playing.clone().unwrap().uri, playing, "and does not play at once");
    // Up and down still scrolls.
    let before = w.desk().v.page_scroll;
    w.finger(at, vec2(6., -160.)).await;
    assert!(w.desk().v.page_scroll > before + 60.);

    w.desk().expand_player();
    w.wait().await;
    let cover = vec2(330., 400.);
    let from = w.desk().audio.position_ms;
    for _ in 0..2 {
        w.events(&[E::TouchStart(1, cover)]);
        w.frames(2);
        w.events(&[E::TouchEnd(1, cover)]);
        w.frames(3);
    }
    w.frames(6);
    w.save("phone-tap-twice");
    w.wait().await;
    let now = w.desk().audio.position_ms;
    assert!((9_000..11_500).contains(&now.saturating_sub(from)), "{from} -> {now}");
    // The player goes along with the finger, and comes back when it is not far.
    w.events(&[E::TouchStart(1, cover)]);
    for n in 1..=10 { w.events(&[E::TouchMove(1, cover + vec2(0., 20. * n as f32))]) }
    w.frames(4);
    w.save("phone-pull");
    assert!(w.desk().v.player_pull > 150.);
    let title = w.desk().audio.now_playing.clone().unwrap().title;
    let lower = w.node_anywhere(&title).unwrap().rect.top();
    assert!(lower > 850., "it goes along with the finger: {lower}");
    for n in 1..=9 { w.events(&[E::TouchMove(1, cover + vec2(0., 200. - 20. * n as f32))]) }
    w.events(&[E::TouchEnd(1, cover + vec2(0., 20.))]);
    w.wait().await;
    assert!(w.desk().v.expanded && w.desk().v.player_pull == 0.);
    w.finger(cover, vec2(0., 170.)).await;
    assert!(!w.desk().v.expanded);
    super::super::super::phone::HANDHELD.store(false, std::sync::atomic::Ordering::Relaxed);
}
