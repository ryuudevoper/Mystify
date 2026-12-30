//! Playlist-local Discover Weekly dismissals, with no audio playback.
use super::*;

const HIDE: &str = "Hide song in this playlist";
const RESTORE: &str = "Restore hidden songs";

fn frame(d: &mut Desk, ctx: &mut Context, glow: ImageId, events: &[E]) {
    ctx.begin_frame(vec2(NORMAL.0 as f32, NORMAL.1 as f32), 1., ctx.time + 1. / 60., events);
    d.shell(ctx, glow);
    ctx.end_frame();
}

fn settle(d: &mut Desk, ctx: &mut Context, glow: ImageId) {
    for _ in 0..45 {
        frame(d, ctx, glow, &[]);
    }
}

fn action(ctx: &Context, label: &str) -> Node {
    ctx.access_nodes().iter()
        .filter(|n| n.label == label && ctx.screen.contains(n.rect.center()) && !n.disabled)
        .min_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
        .unwrap_or_else(|| panic!("no visible action {label:?}"))
        .clone()
}

fn activate(d: &mut Desk, ctx: &mut Context, glow: ImageId, label: &str, keyboard: bool) {
    let target = action(ctx, label);
    if keyboard {
        frame(d, ctx, glow, &[E::PointerMoved(vec2(1., 1.))]);
        for _ in 0..160 {
            if ctx.shows_focus(target.id) { break }
            frame(d, ctx, glow, &[E::Key(Key::Tab)]);
        }
        assert!(ctx.shows_focus(target.id), "Tab cannot reach {label:?}");
        frame(d, ctx, glow, &[E::Key(Key::Enter)]);
    } else {
        for event in [E::PointerMoved(target.rect.center()), E::PointerDown, E::PointerUp] {
            frame(d, ctx, glow, &[event]);
        }
    }
    settle(d, ctx, glow);
}

fn songs(d: &Desk) -> Vec<String> {
    d.v.right_targets.iter().filter_map(|(_, menu)| match menu {
        menus::Menu::Song(t, _) => Some(t.title.clone()),
        _ => None,
    }).collect()
}

fn tracks() -> Vec<Track> {
    [("z", "Zulu"), ("a", "Amber Coast"), ("c", "Cobalt"), ("b", "Amber Sky")]
        .into_iter().map(|(id, title)| Track {
            uri: format!("spotify:track:hidden-{id}"), title: title.into(),
            artist_names: "Fixture artist".into(), duration_ms: 180_000, playable: true,
            ..Default::default()
        }).collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an isolated MYSTIFY_FIXTURE data directory and fixture token"]
async fn discover_weekly_hidden_tracks_interactions() {
    let base = PathBuf::from(std::env::var_os("MYSTIFY_FIXTURE").expect("a fixture directory"));
    assert!(base.is_absolute() && user_data::data_dir().starts_with(&base));
    assert!(std::env::var("SPOTIFY_ACCESS_TOKEN").is_ok_and(|s| s == "fixture"));
    i18n::set(i18n::Language::English);
    let session = AuthSession::from_default().await.expect("fixture session");
    for skin in [Skin::Glass, Skin::Spotify] {
        let extra = Extras { skin: Some(skin), language: Some(i18n::Language::English), reduce: true, ..Default::default() };
        let mut d = Desk::from_preloaded(session::PreloadedDesk::build(session.clone(), Some(extra)));
        d.player.set_volume(0.);
        d.news = None;
        d.jobs.user = "fixture".into();
        d.look = Look::of(skin);
        d.v.restore = None;
        d.loading.clear();
        let prefs = base.join(format!("hidden-tracks-{skin:?}.json"));
        d.v.test_interface = Some(prefs.clone());
        let weekly = list("hidden-weekly");
        let ordinary = list("hidden-ordinary");
        for (route, format, title, owner) in [
            (&weekly, "discover-weekly", "Треки недели", "spotify"),
            (&ordinary, "", "Discover Weekly", "fixture"),
        ] {
            d.pages.insert(route.clone(), Arc::new(Page::List(PlaylistPage {
                uri: route.uri().into(), title: title.into(), owner: owner.into(), owner_id: owner.into(),
                format: format.into(), tracks: tracks(), total_tracks: 4, ..Default::default()
            })));
        }
        d.extra.playlist_sort.insert(weekly.uri().into(), PlaylistSortSetting::new(PlaylistSort::Title));
        d.likes.insert("spotify:track:hidden-a".into());
        d.go(weekly.clone());
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let glow = glow(&mut ctx);
        frame(&mut d, &mut ctx, glow, &[E::Focus(true)]);
        settle(&mut d, &mut ctx, glow);
        assert_eq!(songs(&d), ["Amber Coast", "Amber Sky", "Cobalt", "Zulu"], "{skin:?} title order");
        assert!(d.player.snapshot().now_playing.is_none());

        activate(&mut d, &mut ctx, glow, HIDE, false);
        assert!(d.hidden_track(weekly.uri(), "spotify:track:hidden-a"));
        assert!(d.saved("spotify:track:hidden-a"), "hiding must preserve the like");
        assert_eq!(songs(&d), ["Amber Sky", "Cobalt", "Zulu"]);
        assert!(d.player.snapshot().now_playing.is_none(), "X must not start playback");
        assert!(!d.v.selecting && d.v.selected_tracks.is_empty());
        assert!(d.v.menu.is_none());
        action(&ctx, RESTORE);

        d.v.playlist_find_open = true;
        d.v.playlist_find_query = "Amber".into();
        settle(&mut d, &mut ctx, glow);
        assert_eq!(songs(&d), ["Amber Sky"], "filter keeps original row indices");
        d.v.offline = true;
        activate(&mut d, &mut ctx, glow, HIDE, true);
        assert!(d.hidden_track(weekly.uri(), "spotify:track:hidden-b"));
        assert!(songs(&d).is_empty());
        assert!(d.player.snapshot().now_playing.is_none(), "keyboard dismissal must not play");
        d.close_playlist_find(&mut ctx);
        settle(&mut d, &mut ctx, glow);
        assert_eq!(songs(&d), ["Cobalt", "Zulu"]);

        let saved: Extras = serde_json::from_slice(&std::fs::read(&prefs).expect("saved preferences")).unwrap();
        d.extra = Extras { skin: Some(skin), language: Some(i18n::Language::English), reduce: true, ..Default::default() };
        d.v.list_order = None;
        settle(&mut d, &mut ctx, glow);
        assert_eq!(songs(&d).len(), 4);
        d.extra = saved;
        d.v.list_order = None;
        settle(&mut d, &mut ctx, glow);
        assert!(d.hidden_track(weekly.uri(), "spotify:track:hidden-a"));
        assert!(d.hidden_track(weekly.uri(), "spotify:track:hidden-b"));
        assert_eq!(songs(&d), ["Cobalt", "Zulu"], "dismissals survive a preference reload");

        d.go(ordinary);
        settle(&mut d, &mut ctx, glow);
        assert_eq!(songs(&d).len(), 4, "another playlist retains the same songs");
        assert!(!ctx.access_nodes().iter().any(|n| n.label == HIDE || n.label == RESTORE), "a user playlist named Discover Weekly has no dismiss action");
        d.go(weekly.clone());
        settle(&mut d, &mut ctx, glow);
        for expected in [1, 0] {
            activate(&mut d, &mut ctx, glow, HIDE, false);
            assert_eq!(songs(&d).len(), expected);
        }
        action(&ctx, RESTORE);
        activate(&mut d, &mut ctx, glow, RESTORE, false);
        assert_eq!(songs(&d), ["Amber Coast", "Amber Sky", "Cobalt", "Zulu"], "all-hidden playlists remain recoverable");
        for track in tracks() { assert!(!d.hidden_track(weekly.uri(), &track.uri)); }
        assert!(!ctx.access_nodes().iter().any(|n| n.label == RESTORE));
        assert!(d.player.snapshot().now_playing.is_none());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an isolated MYSTIFY_FIXTURE data directory and a GPU"]
async fn discover_weekly_hidden_tracks_screenshots() {
    let base = PathBuf::from(std::env::var_os("MYSTIFY_FIXTURE").expect("a fixture directory"));
    assert!(base.is_absolute() && user_data::data_dir().starts_with(&base));
    for (skin, tag) in [(Skin::Glass, "glass"), (Skin::Spotify, "flat")] {
        for (size, narrow) in [(NORMAL, false), (SMALL, true)] {
            let mut w = Walk::new(size).await;
            w.app.0.extra.language = Some(i18n::Language::English);
            i18n::set(i18n::Language::English);
            w.app.0.set_skin(&mut w.host.ctx, skin);
            w.app.0.extra.hidden_tracks = Default::default();
            let route = list("m_rain");
            w.go(route.clone()).await;
            let page = w.app.0.pages.get_mut(&route).expect("fixture playlist");
            let Page::List(playlist) = Arc::make_mut(page) else { panic!("a playlist") };
            playlist.format = "discover-weekly".into();
            playlist.title = "Discover Weekly".into();
            playlist.description = "Your weekly mixtape of fresh music and discoveries.".into();
            w.frames(3);
            if narrow {
                let at = vec2(w.app.0.v.library_edge.right() + 20., 240.);
                w.at(at);
                w.events(&[E::Scroll(vec2(0., -260.))]);
                w.wait().await;
            }
            w.at(w.top(HIDE));
            w.wait().await;
            if !narrow {
                w.save(&format!("discover-weekly-{tag}-dismiss"));
            }
            w.press(w.top(HIDE));
            w.wait().await;
            assert!(w.node(RESTORE).is_some());
            w.at(w.top(HIDE));
            w.wait().await;
            let state = if narrow { "narrow-hidden" } else { "hidden" };
            w.save(&format!("discover-weekly-{tag}-{state}"));
            assert!(w.desk().player.snapshot().now_playing.is_none(), "screenshots never start audio");
        }
    }
}
