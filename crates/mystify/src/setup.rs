//! Windows per-user setup. Runs before starting the player or opening a session.
use super::*;
use rust_glass::context::HostCommand;
use std::{
    fs::File,
    path::Path,
    process::{Child, Command},
    sync::OnceLock,
};
use updater::{update_primary, update_secondary, CURRENT_VERSION};

mod drives;
mod install;
pub(crate) use install::{downloads_dir, same_target};

static INSTALLED: OnceLock<bool> = OnceLock::new();

pub fn portable_action(ui: &mut Ui, child: &mut Option<Child>) {
    if !INSTALLED.get().copied().unwrap_or(false)
        && child.is_none()
        && action(ui, tr("Install setup version"), Icon::Download, false)
    {
        match std::env::current_exe().and_then(|exe| Command::new(exe).arg("--install").spawn()) {
            Ok(process) => *child = Some(process),
            Err(_) => ui
                .ctx
                .toast(Some(Icon::Warning), tr("Couldn’t open Setup.")),
        }
    }
}

/// Opens the window that removes the app and what it has kept. It closes this one when the
/// listener agrees there, and not before.
pub fn remove_action(ui: &mut Ui) {
    let label = if INSTALLED.get().copied().unwrap_or(false) { "Uninstall Mystify…" } else { "Erase everything Mystify saved…" };
    if action(ui, tr(label), Icon::Trash, false) && std::env::current_exe().and_then(|exe| Command::new(exe).arg("--uninstall").spawn()).is_err() {
        ui.ctx.toast(Some(Icon::Warning), tr("Couldn’t open Setup."))
    }
}

pub fn handoff(ctx: &mut Context, child: &mut Option<Child>) {
    let Some(process) = child else { return };
    match process.try_wait() {
        Ok(None) => ctx.request_repaint_after(Duration::from_millis(100)),
        _ => *child = None,
    }
}

pub fn startup() -> Option<Result<(), String>> {
    let exe = std::env::current_exe().ok()?;
    let arg = std::env::args_os().nth(1);
    let remove = arg.as_deref() == Some("--uninstall".as_ref());
    let from_player = arg.as_deref() == Some("--install".as_ref());
    if !remove
        && !from_player
        && !File::open(&exe)
            .and_then(|mut f| install::is_setup(&mut f))
            .unwrap_or(false)
    {
        let _ = INSTALLED.set(install::sync_version(&exe));
        return None;
    }
    let existing = install::registered();
    let portable = remove && !install::installed(&exe);
    let dir = existing
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_owned)
        .unwrap_or_else(install::default_dir);
    let app = Setup {
        dir: dir.to_string_lossy().into_owned(),
        desktop: install::desktop_selected(),
        existing: existing.is_some(),
        remove,
        portable,
        erase: true,
        songs: remove.then(install::songs_dir).flatten().map(|d| d.display().to_string()),
        ..Default::default()
    };
    Some(run(
        Options {
            title: if remove {
                tr("Uninstall Mystify")
            } else {
                tr("Mystify Setup")
            }
            .into(),
            icon: Some(chrome::app_icon()),
            size: (610., 506.),
            min_size: (562., 478.),
            low_power: true,
            ..Default::default()
        },
        app,
    ))
}

#[derive(Default)]
struct Setup {
    dir: String,
    desktop: bool,
    existing: bool,
    remove: bool,
    /// There is no program to remove, only what it has kept.
    portable: bool,
    /// Whether that goes as well.
    erase: bool,
    songs: Option<String>,
    window: Option<Arc<Window>>,
    glow: Option<ImageId>,
    since: Option<f64>,
    task: Option<mpsc::Receiver<Result<(), String>>>,
    finishing: bool,
    started: f64,
    drives: drives::Picker,
    error: String,
}

impl Setup {
    fn start(&mut self, ctx: &mut Context) {
        assert!(!cfg!(test), "UI tests must not start a real installation");
        let dir = PathBuf::from(self.dir.trim());
        let desktop = self.desktop;
        let remove = self.remove;
        let (app, erase) = (!self.portable, self.erase || self.portable);
        self.dir = dir.to_string_lossy().into_owned();
        self.error.clear();
        self.started = ctx.time;
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        std::thread::spawn(move || {
            let result = if remove {
                install::uninstall(app, erase)
            } else {
                install::install(&dir, desktop)
            };
            let _ = tx.send(result);
        });
        ctx.set_focus(None);
        ctx.request_repaint();
    }

    fn poll(&mut self, ctx: &mut Context) {
        let Some(rx) = &self.task else { return };
        if !ctx.theme.reduce_motion && ctx.time - self.started < 0.42 {
            ctx.request_repaint();
            return;
        }
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(32));
                return;
            }
            Err(_) => Err(tr("Setup stopped unexpectedly. Please try again.").into()),
            Ok(r) => r,
        };
        self.task = None;
        match result {
            Ok(()) => {
                self.finishing = true;
                ctx.request_repaint();
                if self.remove {
                    ctx.host_commands.push(HostCommand::Close);
                    return;
                }
                let player = Path::new(&self.dir).join("Mystify.exe");
                if Command::new(player).current_dir(&self.dir).spawn().is_err() {
                    self.finishing = false;
                    self.existing = true;
                    self.error =
                        tr("Installed. Couldn’t start Mystify. Try the Start menu.").into();
                } else {
                    ctx.host_commands.push(HostCommand::Close);
                }
            }
            Err(error) => self.error = error,
        }
    }

    fn options(&mut self, ui: &mut Ui, a: Rect) {
        let w = a.width();
        text(
            ui,
            sub(a, 0., 144., w, 24.),
            tr("Installation folder"),
            14.,
            Weight::Semibold,
            WHITE,
        );
        if self.existing {
            text(
                ui,
                sub(a, 0., 175., w, 40.),
                &self.dir,
                14.,
                Weight::Medium,
                MUTED,
            );
        } else {
            ui.in_rect("path", sub(a, 0., 175., w - 112., 42.), |ui| {
                let prev = ui.ctx.theme.body_size;
                ui.ctx.theme.body_size = 13.5;
                let changed = ui.add(TextEdit::new(&mut self.dir).width(w - 112.)).changed;
                ui.ctx.theme.body_size = prev;
                if changed {
                    self.error.clear();
                }
            });
            if pill(
                ui,
                "browse",
                sub(a, w - 102., 175., 102., 40.),
                tr("Browse…"),
                None,
                false,
            ) {
                if let Some(selected) = native::pick_folder() {
                    let mut path = PathBuf::from(selected);
                    if path
                        .file_name()
                        .is_none_or(|n| !n.eq_ignore_ascii_case("Mystify"))
                    {
                        path.push("Mystify");
                    }
                    self.dir = path.display().to_string();
                    self.error.clear();
                }
            }
        }
        ui.in_rect("desktop", sub(a, 0., 234., w, 32.), |ui| {
            ui.checkbox(&mut self.desktop, tr("Create a desktop shortcut"));
        });
        self.drives.button(
            ui,
            sub(a, w - 222., 224., 222., 48.),
            &self.dir,
            self.existing,
        );
    }

    fn panel(&mut self, ui: &mut Ui, t: f32) {
        let a = ui.available();
        let w = a.width();
        let busy = self.task.is_some() || self.finishing;
        let title = if self.remove {
            tr(if self.portable { "Erase what Mystify has saved?" } else { "Uninstall Mystify?" })
        } else if self.existing {
            tr("Reinstall Mystify")
        } else {
            tr("Install Mystify")
        };
        let subtitle = if self.remove {
            tr(if self.portable { "Then you can delete this file yourself." } else { "This removes the app and its shortcuts." }).into()
        } else if self.existing {
            tr("Reinstall closes any open Mystify window first.").into()
        } else {
            tf(
                "For your Windows account  ·  {version}",
                &[("version", CURRENT_VERSION)],
            )
        };
        welcome_header(ui, title, &subtitle, t, busy);
        if self.remove {
            if !busy {
                if !self.portable {
                    let label = tr("Also erase everything it has saved");
                    let size = ui.layout_text(label, &TextStyle::new(15.)).size.x + 40.;
                    ui.in_rect("erase", sub(a, (w - size) * 0.5, 158., size, 32.), |ui| {
                        ui.checkbox(&mut self.erase, label);
                    });
                }
                let what = if self.erase || self.portable {
                    tr("Your login, settings, listening history, cache, lyrics, translations and the link to Discord will be gone for good.")
                } else {
                    tr("Your music, account and preferences will stay on this PC.")
                };
                let l = ui.layout_text(what, &TextStyle::new(14.).weight(Weight::Medium).wrap(w).align(rust_glass::text::TextAlign::Center));
                let r = sub(a, 0., 198., w, l.size.y);
                ui.painter().text(vec2(r.center().x - l.size.x * 0.5, r.top()), &l, WHITE);
                let songs = self.songs.as_ref().map_or_else(|| tr("Songs you downloaded as files stay.").to_owned(), |d| tf("Songs in {folder} stay.", &[("folder", d)]));
                let l = clamp(ui, &songs, 13., Weight::Regular, w, 1);
                ui.painter().text(vec2(a.left() + (w - l.size.x) * 0.5, a.top() + 246.), &l, MUTED);
            }
        } else if !busy {
            self.options(ui, a);
        }
        if busy {
            let msg = if self.remove {
                tr("Removing Mystify…")
            } else {
                tr("Installing Mystify…")
            };
            center(
                ui,
                sub(a, 0., 265., w, 32.),
                msg,
                16.,
                Weight::Medium,
                WHITE,
            );
            ui.in_rect("progress", sub(a, w / 2. - 14., 318., 30., 30.), |ui| {
                ui.add(Spinner::new().size(28.));
            });
            return;
        }
        if !self.error.is_empty() {
            center(
                ui,
                sub(a, 0., 273., w, 29.),
                &self.error,
                14.,
                Weight::Medium,
                PINK,
            );
        }
        let label = if self.portable {
            tr("Erase")
        } else if self.remove {
            tr("Uninstall")
        } else if self.existing {
            tr("Reinstall")
        } else {
            tr("Install")
        };
        let primary = sub(a, 142., 306., w - 142., 58.);
        if update_secondary(ui, sub(a, 0., 306., 130., 58.), tr("Cancel")) {
            ui.ctx.host_commands.push(HostCommand::Close);
        }
        if update_primary(ui, primary, label, false, 0., false) {
            self.start(ui.ctx);
        }
    }
}

impl App for Setup {
    fn decorations(&self) -> bool {
        false
    }
    fn host_window(&mut self, window: Arc<Window>) {
        chrome::native_frame(&window, true);
        self.window = Some(window);
    }
    fn close_requested(&mut self, _: &mut Context) -> bool {
        self.task.is_none()
    }
    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
        ctx.theme.body_size = 15.;
        ctx.theme.scroll_bars = false;
        ctx.theme.control_height = 40.;
        ctx.theme.accent = Color::hex(0x518fff);
        ctx.quality = Quality::Reduced;
        self.glow = Some(glow(ctx));
        if !self.remove {
            self.drives.setup(ctx);
        }
    }
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.poll(ctx);
        self.drives.update(ctx, &self.dir);
        if self.task.is_none() && ctx.input.take_key(Key::Escape) {
            ctx.host_commands.push(HostCommand::Close);
        }
        background(ctx, self.glow.unwrap(), 0x8056fa);
        let now = ctx.time;
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            stage::phase(now, *self.since.get_or_insert(now), 0.36)
        };
        if t < 1. {
            ctx.request_repaint();
        }
        welcome_panel("setup", ctx.screen, t, 12.).show(ctx, |ui| self.panel(ui, t));
        if let Some(path) = self.drives.popup(ctx, &self.dir) {
            self.dir = path;
            self.error.clear();
        }
        if let Some(window) = &self.window {
            chrome::controls(ctx, window);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "renders the setup and post-update screens on a GPU"]
fn setup_screens() {
    use rust_glass::{headless::Headless, input::Event as E};
    let mut host = Headless::new(610, 506, 1.).unwrap();
    let save = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("MYSTIFY_SETUP_SHOTS") {
            image::RgbaImage::from_raw(610, 506, h.pixels())
                .unwrap()
                .save(Path::new(&dir).join(name))
                .unwrap();
        }
    };
    let mut app = Setup {
        dir: r"C:\Users\Listener\AppData\Local\Programs\Mystify".into(),
        desktop: true,
        drives: drives::Picker::preview(),
        ..Default::default()
    };
    app.setup(&mut host.ctx);
    host.step(&mut app, 0.02, &[E::Focus(true)]);
    host.settle(&mut app, 1.);
    save(&host, "install.png");
    let before = host.pixels();
    host.step(&mut app, 0.21, &[]);
    let after = host.pixels();
    let changed = |left: usize, right: usize| {
        (84..140).any(|y| {
            let range = (y * 610 + left) * 4..(y * 610 + right) * 4;
            before[range.clone()] != after[range]
        })
    };
    assert!(changed(95, 260) && changed(350, 515));
    assert!(!changed(277, 333), "the central logo must stay still");
    let click = |host: &mut Headless, app: &mut Setup, x, y| {
        host.step(app, 0.04, &[E::PointerMoved(vec2(x, y))]);
        host.step(app, 0.04, &[E::PointerDown]);
        host.step(app, 0.04, &[E::PointerUp]);
        host.settle(app, 0.35);
    };
    app.dir = r"C:\Programs\Mystify".into();
    click(&mut host, &mut app, 469., 333.);
    save(&host, "drives.png");
    click(&mut host, &mut app, 411., 332.);
    assert_eq!(app.dir, r"D:\Programs\Mystify");
    save(&host, "drive-selected.png");
    click(&mut host, &mut app, 469., 333.);
    host.step(&mut app, 0.04, &[E::Key(Key::Down)]);
    host.step(&mut app, 0.04, &[E::Key(Key::Enter)]);
    host.settle(&mut app, 0.35);
    assert_eq!(app.dir, r"E:\Programs\Mystify");
    click(&mut host, &mut app, 469., 333.);
    click(&mut host, &mut app, 52., 420.);
    assert!(!app.drives.is_open());
    assert!(app.task.is_none(), "outside click reached Install");
    click(&mut host, &mut app, 469., 333.);
    for (dy, stays_open) in [(30., true), (96., false)] {
        host.step(&mut app, 0.02, &[E::PointerMoved(vec2(305., 143.))]);
        host.step(&mut app, 0.02, &[E::PointerDown]);
        host.step(&mut app, 0.02, &[E::PointerMoved(vec2(305., 143. + dy))]);
        host.step(&mut app, 0.02, &[E::PointerUp]);
        host.settle(&mut app, 0.45);
        assert_eq!(app.drives.is_open(), stays_open);
    }
    click(&mut host, &mut app, 469., 333.);
    click(&mut host, &mut app, 499., 173.);
    assert!(!app.drives.is_open());
    host.ctx.theme.reduce_motion = true;
    click(&mut host, &mut app, 469., 333.);
    assert!(app.drives.is_open());
    host.step(&mut app, 0.02, &[E::Key(Key::Escape)]);
    host.settle(&mut app, 0.35);
    assert!(!app.drives.is_open());
    assert_eq!(app.dir, r"E:\Programs\Mystify");
    host.ctx.theme.reduce_motion = false;
    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(82., 331.))]);
    host.step(&mut app, 0.04, &[E::PointerDown]);
    host.step(&mut app, 0.04, &[E::PointerUp]);
    assert!(!app.desktop);
    struct Preview(updater::News, ImageId, bool);
    impl App for Preview {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            background(ctx, self.1, 0x8364ff);
            self.2 = self.0.show(ctx);
        }
    }
    let mut preview = Preview(updater::News::default(), app.glow.unwrap(), false);
    host.settle(&mut preview, 1.);
    save(&host, "updated.png");
    assert!(!preview.2);
    host.step(&mut preview, 0.04, &[E::PointerMoved(vec2(300., 406.))]);
    host.step(&mut preview, 0.04, &[E::PointerDown]);
    host.step(&mut preview, 0.04, &[E::PointerUp]);
    host.settle(&mut preview, 0.5);
    assert!(preview.2);
}

#[cfg(test)]
#[test]
#[ignore = "renders the screens that remove the app on a GPU"]
fn uninstall_screens() {
    use rust_glass::{headless::Headless, input::Event as E};
    i18n::set(i18n::Language::Portuguese);
    let shots = PathBuf::from(std::env::var_os("MYSTIFY_SETUP_SHOTS").expect("a folder for pictures"));
    for (name, portable, songs) in [("uninstall", false, None), ("erase", true, Some(r"D:\Musicas\Uma pasta com um nome bem comprido para ver onde ela acaba".to_owned()))] {
        let mut host = Headless::new(610, 506, 1.).unwrap();
        let mut app = Setup { dir: r"C:\Users\Listener\AppData\Local\Programs\Mystify".into(), existing: true, remove: true, erase: true, portable, songs, ..Default::default() };
        app.setup(&mut host.ctx);
        host.step(&mut app, 0.02, &[E::Focus(true)]);
        host.settle(&mut app, 1.);
        let save = |h: &Headless, name: String| image::RgbaImage::from_raw(610, 506, h.pixels()).unwrap().save(shots.join(name)).unwrap();
        save(&host, format!("{name}.png"));
        let node = |h: &Headless| h.ctx.access_nodes().iter().find(|n| n.label == tr("Also erase everything it has saved")).map(|n| n.rect.center());
        host.ctx.set_accessibility(true);
        host.settle(&mut app, 0.1);
        assert_eq!(node(&host).is_some(), !portable);
        if let Some(at) = node(&host) {
            for e in [E::PointerMoved(at), E::PointerDown, E::PointerUp] {
                host.step(&mut app, 0.04, &[e]);
            }
            host.settle(&mut app, 0.4);
            assert!(!app.erase && app.task.is_none());
            save(&host, format!("{name}-keep.png"));
        }
    }
}
