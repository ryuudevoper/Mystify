//! Lyrics that come too early or too late, for one song.
use super::*;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn one_song_gets_its_own_timing() {
    for (skin, tag) in [(Skin::Spotify, "flat"), (Skin::Glass, "glass")] {
        let mut w = Walk::playing(NORMAL).await;
        w.app.0.set_skin(&mut w.host.ctx, skin);
        let uri = w.desk().audio.now_playing.as_ref().unwrap().uri.clone();
        w.desk().pages.insert(Route::Lyrics(uri.clone()), Arc::new(sung_page()));
        w.desk().extra.track_offsets.clear();
        w.desk().extra.offset = 100;
        w.desk().v.pane = Pane::Lyrics;
        w.wait().await;
        w.save(&format!("timing-{tag}-0-closed"));
        w.click("Song lyric offset");
        w.wait().await;
        w.save(&format!("timing-{tag}-1-open"));
        for label in ["+0.5s", "+0.5s", "+0.05s"] {
            w.click(label);
            w.wait().await;
        }
        let offsets = |w: &mut Walk| [uri.as_str(), "spotify:track:other"].map(|u| w.desk().extra.effective_lyric_offset(u));
        assert_eq!(offsets(&mut w), [1150, 100]);
        w.save(&format!("timing-{tag}-2-moved"));
        w.click("Reset");
        w.wait().await;
        assert!(w.desk().extra.track_offsets.is_empty());
        // The seconds can be typed as well.
        w.desk().v.collection_tools.lyrics.offset_input = "-1,5".into();
        w.click("Apply");
        w.wait().await;
        assert_eq!(offsets(&mut w), [-1400, 100]);
        w.tap(Key::Escape);
        w.wait().await;
        assert!(!w.desk().v.collection_tools.lyrics.offset_open);
        assert_eq!(w.desk().v.pane, Pane::Lyrics);
        w.save(&format!("timing-{tag}-3-marked"));
        w.desk().v.expanded = true;
        w.desk().v.stage.mode = 1;
        w.wait().await;
        w.click("Song lyric offset");
        w.wait().await;
        w.save(&format!("timing-{tag}-4-stage"));
    }
}

/// While the panels at the sides slide, the lines go along evenly: no new line breaks, no hops.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn lines_follow_the_room_beside_the_panels() {
    for (skin, tag) in [(Skin::Glass, "glass"), (Skin::Spotify, "flat")] {
        let mut w = Walk::playing(NORMAL).await;
        w.app.0.set_skin(&mut w.host.ctx, skin);
        let uri = w.desk().audio.now_playing.as_ref().unwrap().uri.clone();
        let words: Vec<String> = (0..40).map(|n| format!("Line {n} is long enough to need a second row beside open panels, and so it goes")).collect();
        let lines = words.iter().enumerate().map(|(n, x)| lyrics::LyricLine { start_ms: 4000 * n as u64, words: x.clone(), ..Default::default() }).collect();
        w.desk().pages.insert(Route::Lyrics(uri), Arc::new(Page::Lyrics(lyrics::Lyrics { sync_type: "LINE_SYNCED".into(), lines, ..Default::default() })));
        w.desk().v.lyrics_open = true;
        w.desk().v.pane = Pane::None;
        w.wait().await;
        // 74 s in.
        let sung = |w: &Walk| w.node_anywhere(&words[18]).unwrap_or_else(|| panic!("{tag}: the sung line is gone")).rect;
        for (step, open) in [("open", true), ("closed", false)] {
            w.save(&format!("room-{tag}-before-{step}"));
            let first = sung(&w);
            w.desk().v.pane = if open { Pane::Queue } else { Pane::None };
            let mut rects = vec![first];
            for n in 0..60 {
                w.frames(1);
                rects.push(sung(&w));
                if n == 8 {
                    w.save(&format!("room-{tag}-during-{step}"));
                }
            }
            w.wait().await;
            rects.push(sung(&w));
            w.save(&format!("room-{tag}-after-{step}"));
            let last = *rects.last().unwrap();
            assert!((first.width() - last.width()).abs() > 100., "{tag}: the panel took no room");
            let shape = |r: Rect| r.height() / r.width();
            for r in &rects {
                assert!((shape(*r) / shape(first) - 1.).abs() < 0.03, "{tag} {step}: {} then {}", shape(first), shape(*r));
            }
            // The bar may take a second row, which moves the middle a little.
            let hop = rects.windows(2).map(|p| (p[1].center().y - p[0].center().y).abs()).fold(0., f32::max);
            assert!(hop < 3., "{tag} {step}: a hop of {hop}");
            let grows = last.width() > first.width();
            assert!(rects.windows(2).all(|p| if grows { p[1].width() > p[0].width() - 0.5 } else { p[1].width() < p[0].width() + 0.5 }), "{tag} {step}: the width went back and forth");
        }
    }
}
