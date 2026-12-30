//! The windows of the fixer: one picture, a name, two lines, a short log and one button.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    None,
    Apply,
    Close,
}

fn image(url: &str) -> ImageSet {
    let mut set = ImageSet::default();
    set.sources.push(Default::default());
    set.sources[0].url = url.to_owned();
    set
}

/// What a window says and offers.
struct Window<'a> {
    key: &'static str,
    heading: &'a str,
    name: &'a str,
    lines: (&'a str, &'a str),
    picture: Option<&'a str>,
    round: bool,
    log: &'a [String],
    apply: Option<&'a str>,
    close: &'a str,
}

impl Desk {
    /// Starts the fixer for one song. The window opens at once and fills in as the answer arrives.
    pub(crate) fn fixer_song(&mut self, t: &Track) {
        preview_song(t)
    }

    /// Starts the fixer for the songs of one artist.
    pub(crate) fn fixer_artist(&mut self, name: &str, ts: &[Track]) {
        let paths = ts.iter().filter(|t| t.artist_names.eq_ignore_ascii_case(name)).filter_map(|t| local_files::path_for_uri(&t.uri)).collect();
        preview_artist(name, paths)
    }

    /// Opens the window that fixes every song with no artist or album.
    pub(crate) fn fixer_missing(&mut self) {
        state().batch = Batch { open: true, ..Batch::default() };
    }

    /// Draws whatever window is open, and reads the songs again after a file was changed.
    pub(crate) fn fixer_popups(&mut self, ui: &mut Ui, ts: &[Track]) {
        if std::mem::take(&mut state().rescan) {
            self.scan();
        }
        self.song_window(ui);
        self.artist_window(ui);
        self.batch_window(ui, ts);
    }

    fn window(&mut self, ui: &mut Ui, w: Window<'_>) -> Choice {
        let ctx = &mut *ui.ctx;
        let t = ctx.animate_bool(Id::new(w.key), true, Tuning::SNAP);
        let s = ctx.screen;
        let area = Rect { min: vec2(s.center().x - 230., s.center().y - 190.), max: vec2(s.center().x + 230., s.center().y + 190.) };
        let block = ctx.layer(Id::new((w.key, "scrim")), Order::Modal);
        ctx.interact(Id::new((w.key, "block")), s, s, block, Sense::Click);
        ctx.painter(block, s).fill(s, 0., Color::black(0.5 * t));
        let mut choice = if ctx.input.take_key(Key::Escape) { Choice::Close } else { Choice::None };
        Panel::new(w.key, area.scale_from_center(0.94 + 0.06 * t, 0.9 + 0.1 * t)).presence(t).order(Order::Popup).padding(24.).corner(28.).show(ctx, |ui| {
            let a = ui.available();
            text(ui, sub(a, 0., 0., a.width(), 20.), w.heading, 13., Weight::Semibold, MUTED);
            let cover = sub(a, 0., 34., 140., 140.);
            match w.picture {
                Some(url) => {
                    self.cover(ui, cover, &image(url), w.round, Icon::Music);
                }
                None => {
                    ui.painter().fill(cover, if w.round { 70. } else { 20. }, tone(0.08));
                    ui.painter().icon(cover.center(), 36., if w.round { Icon::User } else { Icon::Music }, MUTED);
                }
            }
            text(ui, sub(a, 160., 42., a.width() - 160., 56.), w.name, 21., Weight::Bold, WHITE);
            text(ui, sub(a, 160., 100., a.width() - 160., 22.), w.lines.0, 15., Weight::Regular, MUTED);
            text(ui, sub(a, 160., 126., a.width() - 160., 22.), w.lines.1, 13., Weight::Regular, MUTED);
            let shown: Vec<&String> = w.log.iter().rev().take(3).rev().collect();
            for (n, line) in shown.iter().enumerate() {
                let last = n + 1 == shown.len();
                let y = 196. + n as f32 * 24.;
                ui.painter().icon(vec2(a.left() + 8., a.top() + y + 11.), 14., if last { Icon::Sparkles } else { Icon::Check }, if last { WHITE } else { MUTED });
                text(ui, sub(a, 26., y, a.width() - 26., 22.), line, 13.5, if last { Weight::Medium } else { Weight::Regular }, if last { WHITE } else { MUTED });
            }
            let y = a.height() - 42.;
            if pill(ui, "fixer-close", sub(a, a.width() - 280., y, 120., 42.), w.close, None, false) {
                choice = Choice::Close;
            }
            if let Some(label) = w.apply {
                if pill(ui, "fixer-apply", sub(a, a.width() - 150., y, 150., 42.), label, Some(Icon::Check), true) {
                    choice = Choice::Apply;
                }
            }
        });
        choice
    }

    fn song_window(&mut self, ui: &mut Ui) {
        let Some(fix) = state().song.clone() else { return };
        let (mut name, mut by, mut more, mut picture, mut meta) = (fix.title.clone(), fix.artist.clone(), fix.album.clone(), None, None);
        if let SongState::Ready(m) = &fix.state {
            name = m.title.clone();
            by = m.artist.clone();
            more = format!("{}{}", m.album, m.year.map(|y| format!("  ·  {y}")).unwrap_or_default());
            picture = m.cover_url.clone();
            meta = Some(m.clone());
        }
        let finished = matches!(fix.state, SongState::Done | SongState::NotFound | SongState::Failed(_));
        let choice = self.window(
            ui,
            Window {
                key: "fixer-song",
                heading: tr("Fix song info"),
                name: &name,
                lines: (&by, &more),
                picture: picture.as_deref(),
                round: false,
                log: &fix.log,
                apply: meta.is_some().then(|| tr("Apply")),
                close: if finished { tr("Close") } else { tr("Cancel") },
            },
        );
        match (choice, meta) {
            (Choice::Apply, Some(meta)) => apply_song(meta),
            (Choice::Close, _) => state().song = None,
            _ => (),
        }
    }

    fn artist_window(&mut self, ui: &mut Ui) {
        let Some(fix) = state().artist.clone() else { return };
        let name = if fix.spelling.is_empty() { fix.name.clone() } else { fix.spelling.clone() };
        let songs = tf("{count} songs", &[("count", &fix.paths.len().to_string())]);
        let finished = matches!(fix.state, ArtistState::Done | ArtistState::NotFound);
        let choice = self.window(
            ui,
            Window {
                key: "fixer-artist",
                heading: tr("Fix artist info"),
                name: &name,
                lines: (&songs, &fix.genre),
                picture: fix.photo.as_deref(),
                round: true,
                log: &fix.log,
                apply: (fix.state == ArtistState::Ready).then(|| tr("Apply")),
                close: if finished { tr("Close") } else { tr("Cancel") },
            },
        );
        match choice {
            Choice::Apply => apply_artist(),
            Choice::Close => state().artist = None,
            Choice::None => (),
        }
    }

    fn batch_window(&mut self, ui: &mut Ui, ts: &[Track]) {
        let batch = state().batch.clone();
        if !batch.open {
            return;
        }
        let items: Vec<(PathBuf, String, String)> = ts
            .iter()
            .filter(|t| needs_info(t))
            .filter_map(|t| {
                let artist = if t.artist_names == "Unknown artist" { String::new() } else { t.artist_names.clone() };
                local_files::path_for_uri(&t.uri).map(|path| (path, t.title.clone(), artist))
            })
            .collect();
        let count = items.len().to_string();
        let (name, line, log, apply): (String, String, Vec<String>, bool) = match (&batch.progress, batch.finished) {
            (Some((done, total, current)), _) => (tr("Fixing your songs").to_owned(), format!("{} / {}", done + 1, total), vec![current.clone()], false),
            (None, true) => (tr("All done").to_owned(), tr("Your songs have their info").to_owned(), vec![tr("Every file was checked before it was replaced").to_owned()], false),
            _ if items.is_empty() => (tr("Nothing to fix").to_owned(), tr("Every song has an artist and an album").to_owned(), Vec::new(), false),
            _ => (tf("{count} songs need info", &[("count", &count)]), tr("The right name, artist, album and cover").to_owned(), vec![tr("Each file is copied, fixed, tested and only then replaced").to_owned()], true),
        };
        let choice = self.window(
            ui,
            Window {
                key: "fixer-batch",
                heading: tr("Fix missing info"),
                name: &name,
                lines: (&line, ""),
                picture: None,
                round: false,
                log: &log,
                apply: apply.then(|| tr("Apply")),
                close: if batch.progress.is_some() { tr("Hide") } else { tr("Close") },
            },
        );
        match choice {
            Choice::Apply => fix_missing(items),
            Choice::Close => state().batch = Batch::default(),
            Choice::None => (),
        }
        if batch.progress.is_some() {
            ui.ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
