//! Discover Weekly controls against invented catalog data, without playing audio.
use super::*;
use mystify_core::playlist_signals::RESET_SIGNAL;

const INDIE: &str = "Go deeper into indie";
const RNB: &str = "Lean into r&b";
const EMPTY: &str = "More phonk vibes";
static WEEKLY_WALK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn isolated_fixture() {
    let base =
        PathBuf::from(std::env::var_os("MYSTIFY_FIXTURE").expect("isolated fixture directory"));
    assert!(base.is_absolute() && user_data::data_dir().starts_with(&base));
    assert!(std::env::var("SPOTIFY_ACCESS_TOKEN").is_ok_and(|s| s == "fixture"));
}

fn weekly(desk: &Desk) -> &PlaylistPage {
    let Page::List(list) = desk.pages[&Route::item(fixture::DISCOVER_WEEKLY)].as_ref() else {
        panic!("weekly playlist")
    };
    list
}

/// The real shell and worker events, driven without allocating a graphics device.
struct SignalsWalk {
    desk: Desk,
    ctx: Context,
    glow: ImageId,
}
impl SignalsWalk {
    async fn new(skin: Skin) -> Self {
        isolated_fixture();
        fixture::weekly_signal(fixture::DISCOVER_WEEKLY, Some(RESET_SIGNAL))
            .await
            .unwrap()
            .unwrap();
        let extra = Extras {
            skin: Some(skin),
            language: Some(i18n::Language::English),
            reduce: true,
            ..Default::default()
        };
        let session = AuthSession::from_default().await.expect("fixture session");
        let mut desk = Desk::from_preloaded(session::PreloadedDesk::build(session, Some(extra)));
        desk.player.set_volume(0.);
        desk.news = None;
        desk.v.restore = None;
        let mut ctx = Context::new();
        ctx.theme.dark = true;
        ctx.theme.accent = ACCENT;
        ctx.theme.body_size = 15.;
        ctx.theme.scroll_bars = false;
        ctx.set_accessibility(true);
        let glow = glow(&mut ctx);
        desk.set_skin(&mut ctx, skin);
        let mut walk = Self { desk, ctx, glow };
        walk.step(&[E::Focus(true)]);
        walk.desk.go(Route::item(fixture::DISCOVER_WEEKLY));
        walk.wait().await;
        walk
    }
    fn step(&mut self, events: &[E]) {
        self.ctx.begin_frame(
            vec2(NORMAL.0 as f32, NORMAL.1 as f32),
            1.,
            self.ctx.time + 1. / 60.,
            events,
        );
        self.desk.tick(&mut self.ctx);
        self.desk.shell(&mut self.ctx, self.glow);
        self.ctx.end_frame();
    }
    async fn wait(&mut self) {
        let start = Instant::now();
        loop {
            self.step(&[]);
            if !self.desk.loading.contains_key(&self.desk.route)
                && !self.desk.v.weekly.busy(self.desk.route.uri())
                && self.desk.pages.contains_key(&self.desk.route)
            {
                // Let selection and disabled state catch up with the worker reply.
                self.step(&[]);
                return;
            }
            assert!(start.elapsed().as_secs() < 10, "playlist did not settle");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    fn node(&self, label: &str) -> Option<&Node> {
        self.ctx
            .access_nodes()
            .iter()
            .rev()
            .find(|n| n.label == label && self.ctx.screen.contains(n.rect.center()))
    }
    fn click(&mut self, label: &str) {
        let at = self
            .node(label)
            .unwrap_or_else(|| panic!("missing {label:?}"))
            .rect
            .center();
        for event in [E::PointerMoved(at), E::PointerDown, E::PointerUp] {
            self.step(&[event]);
        }
        self.step(&[]);
    }
    fn selected(&self, label: &str) -> bool {
        let node = self
            .node(label)
            .unwrap_or_else(|| panic!("missing {label:?}"));
        node.selected
            .or(node.toggled)
            .expect("a chip exposes selection")
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs isolated MYSTIFY_FIXTURE, LOCALAPPDATA and fixture token; no GPU or audio"]
async fn discover_weekly_choices_in_both_layouts() {
    let _walk = WEEKLY_WALK.lock().await;
    for skin in [Skin::Glass, Skin::Spotify] {
        let mut w = SignalsWalk::new(skin).await;
        let all: Vec<_> = weekly(&w.desk)
            .tracks
            .iter()
            .map(|t| t.uri.clone())
            .collect();
        assert_eq!(all.len(), 30);
        assert!(w.selected("All"));
        assert!(!w.selected(INDIE));
        w.desk.v.selected_tracks.insert(all[0].clone());
        w.click(INDIE);
        assert!(w.desk.v.weekly.busy(fixture::DISCOVER_WEEKLY));
        for label in ["All", INDIE, RNB, EMPTY] {
            assert!(
                w.node(label).unwrap().disabled,
                "{skin:?}: {label} during update"
            );
        }
        w.wait().await;
        assert!(w.selected(INDIE));
        assert!(!w.selected("All"));
        assert!(weekly(&w.desk)
            .signals
            .iter()
            .any(|s| s.selected && s.label == INDIE));
        assert!(
            w.desk.v.selected_tracks.is_empty(),
            "old row selections must be cleared"
        );
        let indie: Vec<_> = weekly(&w.desk)
            .tracks
            .iter()
            .map(|t| t.uri.clone())
            .collect();
        assert_ne!(indie, all, "the choice regenerates the playlist");
        w.click(INDIE);
        w.wait().await;
        assert!(w.selected("All"), "clicking the selected choice resets it");
        assert_eq!(
            weekly(&w.desk)
                .tracks
                .iter()
                .map(|t| t.uri.clone())
                .collect::<Vec<_>>(),
            all
        );
        w.click(RNB);
        w.wait().await;
        assert!(w.selected(RNB));
        w.click("All");
        w.wait().await;
        assert!(w.selected("All"));

        // Language and cover changes invalidate the page request while Spotify
        // is still applying the choice. The reply must release its busy state
        // and start a fresh read instead of leaving the controls disabled.
        w.click(INDIE);
        let route = Route::item(fixture::DISCOVER_WEEKLY);
        w.desk.loading.remove(&route);
        w.desk.pages.remove(&route);
        w.wait().await;
        assert!(!w.desk.v.weekly.busy(fixture::DISCOVER_WEEKLY));
        assert!(w.selected(INDIE));
        w.click("All");
        w.wait().await;

        // Simulate a lost refresh reply after Spotify accepted the choice.
        // Queue the error first, then let the fixture complete without draining
        // events. The late successful reply must not bypass the Retry state.
        w.click(INDIE);
        let request = w.desk.loading[&route];
        w.desk.jobs.send(Event::PlaylistSignal(
            fixture::DISCOVER_WEEKLY.into(),
            request,
            Err(crate::discover_weekly::UpdateError {
                message: "fixture: refresh failed",
                applied: true,
            }),
        ));
        tokio::time::sleep(Duration::from_millis(450)).await;
        w.step(&[]);
        assert!(!w.desk.v.weekly.busy(fixture::DISCOVER_WEEKLY));
        assert_eq!(
            weekly(&w.desk)
                .tracks
                .iter()
                .map(|t| t.uri.clone())
                .collect::<Vec<_>>(),
            all
        );
        assert!(w.node("Retry").is_some());
        assert!(!w.node(INDIE).unwrap().disabled);
        w.click("Retry");
        w.wait().await;
        assert!(w.selected(INDIE));
        assert!(w.node("Retry").is_none());
        w.click("All");
        w.wait().await;

        w.desk.v.offline = true;
        w.step(&[]);
        assert!(w.node(INDIE).unwrap().disabled);
        w.click(INDIE);
        assert!(!w.desk.v.weekly.busy(fixture::DISCOVER_WEEKLY));
        assert!(w.selected("All"));
        w.desk.v.offline = false;
        w.step(&[]);

        w.click(EMPTY);
        w.wait().await;
        assert!(weekly(&w.desk).tracks.is_empty());
        assert!(w.selected(EMPTY));
        assert!(
            !w.node("All").unwrap().disabled,
            "empty variants retain reset"
        );
        w.click("All");
        w.wait().await;
        assert_eq!(weekly(&w.desk).tracks.len(), all.len());
        w.desk.go(list("m_road"));
        w.wait().await;
        assert!(
            w.node(INDIE).is_none(),
            "ordinary playlists do not show weekly choices"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs isolated MYSTIFY_FIXTURE and GPU; saves fixture screenshots without playing audio"]
async fn discover_weekly_screenshots() {
    let _walk = WEEKLY_WALK.lock().await;
    isolated_fixture();
    for (skin, tag) in [(Skin::Glass, "glass"), (Skin::Spotify, "flat")] {
        fixture::weekly_signal(fixture::DISCOVER_WEEKLY, Some(RESET_SIGNAL))
            .await
            .unwrap()
            .unwrap();
        let mut w = Walk::new(NORMAL).await;
        w.app.0.extra.reduce = true;
        w.app.0.set_skin(&mut w.host.ctx, skin);
        w.go(Route::item(fixture::DISCOVER_WEEKLY)).await;
        w.save(&format!("discover-weekly-{tag}-all"));
        w.click(INDIE);
        w.frames(1);
        w.save(&format!("discover-weekly-{tag}-loading"));
        w.wait().await;
        assert!(weekly(&w.app.0)
            .signals
            .iter()
            .any(|s| s.label == INDIE && s.selected));
        w.save(&format!("discover-weekly-{tag}-indie"));
        w.click(EMPTY);
        w.wait().await;
        assert!(weekly(&w.app.0).tracks.is_empty());
        assert!(w.node("All").is_some());
        w.save(&format!("discover-weekly-{tag}-empty"));
        w.click("All");
        w.wait().await;
        assert_eq!(weekly(&w.app.0).tracks.len(), 30);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs isolated fixture and GPU; checks narrow layouts and light themes without audio"]
async fn discover_weekly_narrow_and_light_screenshots() {
    let _walk = WEEKLY_WALK.lock().await;
    isolated_fixture();
    for (skin, tag) in [(Skin::Glass, "glass"), (Skin::Spotify, "flat")] {
        fixture::weekly_signal(fixture::DISCOVER_WEEKLY, Some(RESET_SIGNAL))
            .await
            .unwrap()
            .unwrap();
        let mut narrow = Walk::new(SMALL).await;
        narrow.app.0.extra.reduce = true;
        narrow.app.0.set_skin(&mut narrow.host.ctx, skin);
        narrow.go(Route::item(fixture::DISCOVER_WEEKLY)).await;
        // On a short window the header takes most of the first viewport.
        // Bring the choices into view before checking their wrapped layout.
        narrow.scroll_to("All", 240.).await;
        narrow.save(&format!("discover-weekly-{tag}-narrow"));
        for label in ["All", INDIE, RNB, EMPTY] {
            assert!(
                narrow.node(label).is_some(),
                "{skin:?}: {label} must be visible after scrolling"
            );
        }
        for node in narrow
            .host
            .ctx
            .access_nodes()
            .iter()
            .filter(|n| [INDIE, RNB, EMPTY].contains(&n.label.as_str()))
        {
            assert!(node.rect.left() >= 0. && node.rect.right() <= SMALL.0 as f32);
        }
        drop(narrow);

        let mut light = Walk::new(NORMAL).await;
        light.app.0.extra.reduce = true;
        light.app.0.set_skin(&mut light.host.ctx, skin);
        light.go(Route::item(fixture::DISCOVER_WEEKLY)).await;
        let (colors, _) = css::parse_css_with_stats(":root { --bg-top: #f6f7fb; --bg-bottom: #ffffff; --panel: #f4f4f7; --raised: #e5e6ee; --hover: #d8d9e3; --popup: #ffffff; --text: #1a1c27; --muted: #52576a; --faint: #686e82; --accent: #5b4abb; --ink: #ffffff; --play-bg: #5b4abb; --play-color: #ffffff; }");
        css::set_active(colors);
        css::apply_to_context(&mut light.host.ctx, ACCENT);
        light.app.0.look = Look::of(skin).themed(&css::active());
        light.app.0.look.apply(&mut light.host.ctx);
        light.wait().await;
        assert!(css::light());
        light.save(&format!("discover-weekly-{tag}-light"));
        light.click(INDIE);
        light.wait().await;
        light.save(&format!("discover-weekly-{tag}-light-indie"));
        css::set_active(Default::default());
        css::apply_to_context(&mut light.host.ctx, ACCENT);
    }
}
