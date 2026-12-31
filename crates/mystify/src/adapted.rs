//! New versions of this copy. `versoes.json` names the official releases that living lyrics were
//! adapted to, and what turns the official program into this one.
use super::*;
use std::path::{Path, PathBuf};

/// `gerar.ps1` looks for this in the program, so that the list never promises another version.
pub const TAG: &str = "living-lyrics/1.7.0";
/// The version of what is added to the official app.
pub const VERSION: &str = TAG.split_at(14).1;

/// The same list without the copy that [`SOURCE`] hands out for some minutes. It answers only so
/// often in an hour, so it is asked when it matters.
const FRESH: &str = "https://api.github.com/repos/ryuudevoper/mystify-letras-vivas/contents/versoes.json";
const SOURCE: &str = "https://raw.githubusercontent.com/ryuudevoper/mystify-letras-vivas/main";

#[derive(serde::Deserialize)]
struct List {
    versoes: Vec<Entry>,
}

#[derive(Clone, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    /// Of the official app.
    versao: String,
    /// Of what is added to it.
    modificacoes: String,
    /// Checksums of the official program, of this one and of the difference between them.
    original: String,
    modificado: String,
    soma_diferenca: String,
    diferenca: String,
    tamanho: u64,
    tamanho_diferenca: u64,
    /// What is new, by language.
    novidades: HashMap<String, Vec<String>>,
    /// The whole app for Android, which nothing can be made of there.
    apk: Apk,
}

#[derive(Clone, Default, serde::Deserialize)]
#[serde(default)]
struct Apk {
    url: String,
    soma: String,
    tamanho: u64,
}

/// A file to download, and what it has to be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// Both versions, as they are shown.
pub fn named(version: &str, living: &str) -> String {
    format!("{version} + {} {living}", tr("Living lyrics"))
}

fn newer(e: &Entry, version: &str, living: &str) -> bool {
    use updater::version_newer as newer;
    newer(&e.versao, version) || !newer(version, &e.versao) && newer(&e.modificacoes, living)
}

/// The newest entry that is newer than this copy and complete.
fn pick(list: List, version: &str, living: &str, android: bool) -> Option<Entry> {
    let sum = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let apk = |a: &Apk| sum(&a.soma) && a.tamanho > 0 && a.url.starts_with("https://github.com/ryuudevoper/");
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
    list.versoes
        .into_iter()
        .filter(|e| plain(&e.versao) && newer(e, version, living))
        .filter(|e| if android { apk(&e.apk) } else { plain(&e.diferenca) && sum(&e.original) && sum(&e.modificado) && sum(&e.soma_diferenca) && e.tamanho > 0 && e.tamanho_diferenca > 0 })
        .reduce(|best, e| if newer(&e, &best.versao, &best.modificacoes) { e } else { best })
}

fn notes(e: &Entry, language: &str) -> Vec<String> {
    e.novidades.get(language).or_else(|| e.novidades.get("en")).or_else(|| e.novidades.get("pt")).cloned().unwrap_or_default()
}

pub async fn latest(client: &reqwest::Client, fresh: bool) -> Result<Option<updater::UpdateRelease>, String> {
    // Other systems have no difference to download yet.
    let android = cfg!(target_os = "android");
    if !cfg!(windows) && !android {
        return Ok(None);
    }
    let read = |url: String| async move {
        let ask = client.get(url).header("Cache-Control", "no-cache").header("Accept", "application/vnd.github.raw+json, */*");
        ask.send().await?.error_for_status()?.json::<List>().await
    };
    let first = if fresh { read(FRESH.into()).await.ok() } else { None };
    let list = match first {
        Some(list) => list,
        None => read(format!("{SOURCE}/versoes.json")).await.map_err(|e| format!("update check: {e}"))?,
    };
    Ok(pick(list, updater::CURRENT_VERSION, VERSION, android).map(|e| {
        let version = &e.versao;
        if android {
            return updater::UpdateRelease {
                version: version.clone(),
                living: e.modificacoes.clone(),
                asset: "Mystify.apk".into(),
                url: e.apk.url.clone(),
                size: e.apk.tamanho,
                official: e.apk.tamanho,
                sha256: e.apk.soma.to_ascii_lowercase(),
                notes: notes(&e, i18n::current().code()),
                ..Default::default()
            };
        }
        let official = Part {
            url: format!("https://github.com/Angelydapeely56/Mystify/releases/download/v{version}/Mystify-{version}-Portable.exe"),
            size: e.tamanho,
            sha256: e.original.to_ascii_lowercase(),
        };
        let change = Part {
            url: format!("{SOURCE}/diferencas/{}", e.diferenca),
            size: e.tamanho_diferenca,
            sha256: e.soma_diferenca.to_ascii_lowercase(),
        };
        // It is kept to go back to the official app, and need not be downloaded again.
        let here = sum_of(&official_copy(version)).is_some_and(|s| s == official.sha256);
        updater::UpdateRelease {
            version: version.clone(),
            living: e.modificacoes.clone(),
            asset: format!("Mystify-{version}.exe"),
            url: official.url,
            size: change.size + if here { 0 } else { official.size },
            sha256: official.sha256,
            official: if here { 0 } else { official.size },
            change,
            result: e.modificado.to_ascii_lowercase(),
            notes: notes(&e, i18n::current().code()),
        }
    }))
}

fn copies() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(mystify_core::user_data::data_dir);
    base.join("MystifyLetrasVivas").join("originais")
}

/// Where the official program is kept, as `letras-vivas.ps1` expects it.
pub fn official_copy(version: &str) -> PathBuf {
    copies().join(version).join("Mystify.exe")
}

/// Forgets the official programs of other versions than this one.
pub fn prune() {
    let Ok(all) = std::fs::read_dir(copies()) else { return };
    for e in all.flatten().filter(|e| e.file_name() != updater::CURRENT_VERSION) {
        let _ = std::fs::remove_file(e.path().join("Mystify.exe"));
        let _ = std::fs::remove_dir(e.path());
    }
}

pub fn sum_of(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0; 1 << 20];
    loop {
        match std::io::Read::read(&mut file, &mut buf).ok()? {
            0 => break,
            n => hash.update(&buf[..n]),
        }
    }
    Some(hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes to `out` what `change` makes of `original`.
#[cfg(windows)]
pub fn apply(original: &Path, change: &Path, out: &Path) -> Result<(), String> {
    use windows::{core::HSTRING, Win32::System::ApplicationInstallationAndServicing::ApplyDeltaW};
    let [original, change, out] = [original, change, out].map(|p| HSTRING::from(p.as_os_str()));
    unsafe { ApplyDeltaW(0, &original, &change, &out) }.ok().map_err(|e| format!("apply update: {e}"))
}
#[cfg(not(windows))]
pub fn apply(_: &Path, _: &Path, _: &Path) -> Result<(), String> {
    Err(tr("Automatic updates aren't supported on this platform").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(entries: &[(&str, &str)]) -> List {
        let sum = "a".repeat(64);
        let entry = |(v, m): &(&str, &str)| Entry {
            versao: v.to_string(),
            modificacoes: m.to_string(),
            original: sum.clone(),
            modificado: sum.clone(),
            soma_diferenca: sum.clone(),
            diferenca: format!("{v}-{m}.delta"),
            tamanho: 5,
            tamanho_diferenca: 5,
            ..Default::default()
        };
        List { versoes: entries.iter().map(entry).collect() }
    }

    #[test]
    fn the_newest_version_of_both_is_offered() {
        let all = [("0.9.2", "1.0.0"), ("0.9.4", "1.2.0"), ("0.9.4", "1.3.0"), ("0.9.3", "1.9.0")];
        let found = |version, living| pick(list(&all), version, living, false).map(|e| (e.versao, e.modificacoes));
        assert_eq!(found("0.9.3", "1.2.0"), Some(("0.9.4".into(), "1.3.0".into())));
        assert_eq!(found("0.9.4", "1.2.0"), Some(("0.9.4".into(), "1.3.0".into())));
        assert_eq!(found("0.9.4", "1.3.0"), None);
        assert_eq!(found("0.9.5", "1.0.0"), None, "never back to an older app");
        // Not enough to download from, or a name that leads elsewhere.
        let mut bad = list(&[("0.9.9", "2.0.0"), ("0.9.8", "2.0.0")]);
        bad.versoes[0].tamanho = 0;
        bad.versoes[1].diferenca = "../x".into();
        assert!(pick(bad, "0.9.3", "1.2.0", false).is_none());
        // On Android only what comes with an app of ours counts.
        let mut droid = list(&all);
        assert!(pick(list(&all), "0.9.3", "1.2.0", true).is_none());
        let apk = |url: &str| Apk { url: url.into(), soma: "b".repeat(64), tamanho: 9 };
        droid.versoes[1].apk = apk("https://github.com/ryuudevoper/Mystify/releases/download/x/Mystify.apk");
        droid.versoes[2].apk = apk("https://example.com/Mystify.apk");
        assert_eq!(pick(droid, "0.9.3", "1.2.0", true).unwrap().modificacoes, "1.2.0");
    }

    #[test]
    fn the_list_is_read_as_the_script_writes_it() {
        let text = r#"{"versoes": [{"versao": "0.9.4", "modificacoes": "1.3.0", "original": "x", "modificado": "y", "diferenca": "0.9.4-1.3.0.delta",
            "somaDiferenca": "z", "tamanho": 51, "tamanhoDiferenca": 6, "anteriores": ["w"], "novidades": {"pt": ["Um"], "en": ["One"]}},
            {"versao": "0.9.2", "original": "x", "modificado": "y", "diferenca": "0.9.2.delta", "somaDiferenca": "z"}]}"#;
        let l: List = serde_json::from_str(text).unwrap();
        let e = &l.versoes[0];
        assert_eq!((e.soma_diferenca.as_str(), e.tamanho_diferenca, l.versoes[1].tamanho), ("z", 6, 0));
        assert_eq!((notes(e, "pt"), notes(e, "de")), (vec!["Um".to_owned()], vec!["One".to_owned()]));
        assert!(VERSION.split('.').count() == 3 && VERSION.starts_with(|c: char| c.is_ascii_digit()), "{VERSION}");
    }

    /// `ORIGINAL`, `CHANGE` and `RESULT` name the files.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs an official program and its difference"]
    fn a_difference_makes_this_program() {
        let file = |name| PathBuf::from(std::env::var_os(name).expect(name));
        let out = std::env::temp_dir().join(format!("mystify-apply-{}.exe", std::process::id()));
        apply(&file("ORIGINAL"), &file("CHANGE"), &out).unwrap();
        let same = sum_of(&out) == sum_of(&file("RESULT"));
        std::fs::remove_file(&out).unwrap();
        assert!(same);
        assert!(apply(&file("CHANGE"), &file("CHANGE"), &out).is_err() && !out.exists());
    }
}
