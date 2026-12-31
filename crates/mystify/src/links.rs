//! Opens `spotify:` links from other programs. Mystify only offers itself to Windows, which asks
//! the listener, so what the Spotify app registered stays as it is.
use crate::model::Route;

/// The page a link leads to, also written as `spotify://track/…` or with `?si=…` behind it.
fn page(link: &str) -> Option<String> {
    let rest = link.strip_prefix("spotify:")?.split(['?', '#']).next()?.trim_matches('/');
    let uri = format!("spotify:{}", rest.replace('/', ":"));
    Route::link(&uri).map(|_| uri)
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::{io, path::Path, sync::Mutex};
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    use windows_registry::CURRENT_USER;

    const CLASS: &str = "Mystify.spotify";
    static WAITING: Mutex<Option<String>> = Mutex::new(None);

    /// Keeps a link until the window can open it. Anything else is ignored.
    pub fn put(link: &str) {
        if let (Some(uri), Ok(mut waiting)) = (super::page(link), WAITING.lock()) {
            *waiting = Some(uri);
        }
    }

    pub fn take() -> Option<String> {
        WAITING.lock().ok()?.take()
    }

    pub fn offered() -> bool {
        std::env::current_exe().is_ok_and(|exe| read("Software", &exe))
    }

    pub fn offer(on: bool) -> io::Result<()> {
        let exe = std::env::current_exe()?;
        if !on {
            return clear_for(&exe);
        }
        write("Software", &exe)?;
        changed();
        // Only the listener can choose the app, on this page.
        std::process::Command::new("explorer.exe").arg("ms-settings:defaultapps?registeredAppUser=Mystify").spawn()?;
        Ok(())
    }

    pub fn clear_for(exe: &Path) -> io::Result<()> {
        // An installed copy and a portable copy may coexist.
        if read("Software", exe) {
            remove("Software")?;
            changed();
        }
        Ok(())
    }

    fn changed() {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
    }

    fn read(root: &str, exe: &Path) -> bool {
        let command = CURRENT_USER.open(format!(r"{root}\Classes\{CLASS}\shell\open\command")).and_then(|k| k.get_string(""));
        let path = command.ok().and_then(|c| Some(c.strip_prefix('"')?.split_once('"')?.0.to_owned()));
        path.is_some_and(|path| crate::setup::same_target(Path::new(&path), exe))
    }

    fn write(root: &str, exe: &Path) -> io::Result<()> {
        let exe = exe.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let class = CURRENT_USER.create(format!(r"{root}\Classes\{CLASS}"))?;
        class.set_string("", "Spotify link")?;
        class.set_string("URL Protocol", "")?;
        class.create(r"shell\open\command")?.set_string("", format!("\"{exe}\" \"%1\""))?;
        let about = CURRENT_USER.create(format!(r"{root}\Mystify\Capabilities"))?;
        about.set_string("ApplicationName", "Mystify")?;
        about.set_string("ApplicationDescription", "Mystify")?;
        about.create("URLAssociations")?.set_string("spotify", CLASS)?;
        CURRENT_USER.create(format!(r"{root}\RegisteredApplications"))?.set_string("Mystify", format!(r"{root}\Mystify\Capabilities"))?;
        Ok(())
    }

    fn remove(root: &str) -> io::Result<()> {
        CURRENT_USER.options().write().open(format!(r"{root}\RegisteredApplications"))?.remove_value("Mystify")?;
        CURRENT_USER.remove_tree(format!(r"{root}\Mystify\Capabilities"))?;
        CURRENT_USER.remove_tree(format!(r"{root}\Classes\{CLASS}"))?;
        Ok(())
    }

    #[test]
    fn offer_round_trip() -> io::Result<()> {
        let root = format!(r"Software\MystifyTest-{}", uuid::Uuid::new_v4());
        let installed = Path::new(r"C:\Program Files\Музыка\Mystify.exe");
        assert!(!read(&root, installed));
        write(&root, installed)?;
        assert!(read(&root, installed));
        assert!(!read(&root, Path::new(r"D:\Mystify portable.exe")));
        assert_eq!(
            CURRENT_USER.open(format!(r"{root}\Classes\{CLASS}\shell\open\command"))?.get_string("")?,
            r#""C:\Program Files\Музыка\Mystify.exe" "%1""#
        );
        remove(&root)?;
        assert!(!read(&root, installed));
        assert!(CURRENT_USER.open(format!(r"{root}\RegisteredApplications"))?.get_string("Mystify").is_err());
        CURRENT_USER.remove_tree(root)?;
        Ok(())
    }
}

#[test]
fn only_links_to_pages_are_opened() {
    for (link, uri) in [
        ("spotify:track:3zOYmiNOuyDL0ClxJcEJ0T", "spotify:track:3zOYmiNOuyDL0ClxJcEJ0T"),
        ("spotify://album/3zOYmiNOuyDL0ClxJcEJ0T?si=ab", "spotify:album:3zOYmiNOuyDL0ClxJcEJ0T"),
        ("spotify:user:mira", "spotify:user:mira"),
    ] {
        assert_eq!(page(link).as_deref(), Some(uri), "{link}");
    }
    for link in ["", "--autostart", "spotify:", "spotify:track:", "spotify:track:a b", "https://example.com/track/1", r"C:\Mystify.exe"] {
        assert_eq!(page(link), None, "{link}");
    }
}
