//! Several songs of a playlist at once, the own profile, and lyrics without buttons.
use super::*;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an isolated MYSTIFY_FIXTURE data directory and a GPU"]
async fn selected_songs_leave_the_playlist_together() {
    for skin in [Skin::Glass, Skin::Spotify] {
        let mut w = Walk::new(NORMAL).await;
        w.app.0.set_skin(&mut w.host.ctx, skin);
        let route = list("m_rain");
        w.go(route.clone()).await;
        let Page::List(l) = Arc::make_mut(w.desk().pages.get_mut(&route).unwrap()) else { panic!("a playlist") };
        l.owner = "You".into();
        let (before, gone) = (l.uids.clone(), [l.tracks[0].clone(), l.tracks[2].clone()]);
        let left = move |w: &mut Walk| match &*w.desk().pages[&route] {
            Page::List(l) => l.uids.clone(),
            _ => panic!("a playlist"),
        };
        let mut expected = before.clone();
        expected.remove(2);
        expected.remove(0);
        for way in ["key", "bar", "menu"] {
            let d = w.desk();
            d.v.selecting = true;
            d.v.selection_uri = canonical_uri("spotify:playlist:m_rain");
            d.v.selected_tracks = gone.iter().map(|t| t.uri.clone()).collect();
            w.frames(3);
            match way {
                "key" => {
                    w.desk().v.editing = false;
                    w.tap(Key::Delete)
                }
                "bar" => {
                    if skin == Skin::Glass { w.save("many-songs-bar") } else { w.save("many-songs-bar-flat") }
                    w.click("Remove from playlist")
                }
                _ => {
                    // Beside the link to the album.
                    let p = w.top(&gone[0].title);
                    w.right_press(vec2(p.x - 100., p.y));
                    w.frames(20);
                    w.save("many-songs-menu");
                    w.click("Remove from playlist (2)")
                }
            }
            w.frames(2);
            assert_eq!(left(&mut w), expected, "{skin:?} by {way}");
            assert!(!w.desk().v.selecting && w.desk().v.selected_tracks.is_empty());
            // Nobody is signed in, so the edit fails and the songs come back.
            let start = Instant::now();
            while w.desk().pending.is_some() || left(&mut w) != before {
                assert!(start.elapsed().as_secs() < 20, "the songs did not come back");
                w.frames(1);
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            w.wait().await;
            let Page::List(l) = Arc::make_mut(w.desk().pages.get_mut(&list("m_rain")).unwrap()) else { panic!("a playlist") };
            l.owner = "You".into();
            w.desk().v.menu = None;
            w.frames(30);
        }
        w.go(Route::Settings).await;
        w.save(if skin == Skin::Glass { "own-profile" } else { "own-profile-flat" });
        w.click("Profile");
        assert_eq!(w.desk().route, Route::User("spotify:user:mira".into()));
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an isolated MYSTIFY_FIXTURE data directory and a GPU"]
async fn lyrics_without_buttons() {
    let mut w = Walk::playing(NORMAL).await;
    w.desk().v.lyrics_open = true;
    w.wait().await;
    for hidden in [false, true] {
        w.desk().extra.hide_lyric_buttons = hidden;
        w.frames(3);
        for label in ["Find in lyrics", "Copy full lyrics", "Song lyric offset"] {
            assert_eq!(w.node(label).is_none(), hidden, "{label}");
        }
    }
    w.save("lyrics-without-buttons");
}
