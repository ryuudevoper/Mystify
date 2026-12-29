//! Windows starts the app minimized: the last song goes on without a single frame.
use super::*;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an isolated MYSTIFY_FIXTURE data directory and fixture token"]
async fn a_hidden_start_goes_on_with_the_last_song() {
    let base = PathBuf::from(std::env::var_os("MYSTIFY_FIXTURE").expect("a fixture directory"));
    assert!(base.is_absolute() && user_data::data_dir().starts_with(&base));
    let session = AuthSession::from_default().await.expect("fixture session");
    let extra = Extras { no_connect: true, play_on_startup: true, ..Default::default() };
    let mut d = Desk::from_preloaded(session::PreloadedDesk::build(session, Some(extra)));
    d.player.set_volume(0.);
    let tracks = fixture::all_tracks();
    let last = tracks[2].uri.clone();
    let playlist = list("m_road");
    d.loading.clear();
    d.pages.clear();
    d.loading.insert(playlist.clone(), 7);
    d.prefs.last_track_uri = last.clone();
    d.prefs.last_position_ms = 4000;
    d.v.restore = Some(playlist.clone());
    d.v.begin = Some(crate::begin::Begin::new(Instant::now()));

    d.begin_hidden();
    assert!(d.v.begin.is_some() && d.v.restore.is_some(), "the songs are not there yet");

    let page = Page::List(PlaylistPage {
        uri: playlist.uri().into(), title: "Road".into(), owner: "You".into(),
        total_tracks: tracks.len() as u64, tracks, ..Default::default()
    });
    d.v.held.push_back(Event::Page(playlist.clone(), 7, Ok(Arc::new(page))));
    let start = Instant::now();
    while d.v.begin.is_some() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never began");
        d.begin_hidden();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let now = d.player.snapshot();
    assert_eq!(now.now_playing.as_ref().map(|t| t.uri.as_str()), Some(last.as_str()));
    // The fixture has no sound to load, so it is enough that the player tried.
    let tried = || {
        let s = d.player.snapshot();
        s.audio_loading || s.playing || s.error.is_some()
    };
    let start = Instant::now();
    while !tried() {
        assert!(start.elapsed() < Duration::from_secs(10), "the song stayed paused");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The page itself still waits for the first frame.
    assert!(d.v.held.iter().any(|e| matches!(e, Event::Page(r, ..) if *r == playlist)));
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn starting_to_play_is_a_choice_of_those_who_start_with_windows() {
    let mut w = Walk::playing(NORMAL).await;
    i18n::set(i18n::Language::Portuguese);
    // What Windows really has stays as it is.
    let started = |w: &mut Walk, mode| w.desk().startup = Some((Instant::now() + Duration::from_secs(60), mode));
    let label = "Start playing when Windows starts";
    w.desk().extra.play_on_startup = false;
    w.desk().v.settings_tab = settings::SettingsTab::General;
    started(&mut w, autostart::Mode::Off);
    w.go(Route::Settings).await;
    assert!(w.node_anywhere(tr(label)).is_none());
    started(&mut w, autostart::Mode::Minimized);
    w.wait().await;
    w.scroll_to(tr(label), 330.).await;
    w.click(tr(label));
    w.wait().await;
    assert!(w.desk().extra.play_on_startup);
    w.save("begin-settings");
}
