//! Linux: which app opens a scheme, from the desktop's own files: the human's choice in
//! `mimeapps.list` (`x-scheme-handler/<scheme>`), else an installed app that says it can
//! (`mimeinfo.cache`), by the `Name=` in its `.desktop` file.
use std::path::{Path, PathBuf};

/// No app bundle to read a link preview command from: Linux apps declare none.
pub fn default_app(_url: &str) -> Option<PathBuf> {
    None
}

pub fn app_name(url: &str) -> Option<String> {
    let (config, data) = (midna_proto::paths::config_dir(), midna_proto::paths::app_data_dir());
    let list = |var: &str, default: &str| {
        let v = std::env::var(var).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
        v.split(':').map(PathBuf::from).filter(|p| p.is_absolute()).collect::<Vec<_>>()
    };
    let configs: Vec<PathBuf> = std::iter::once(config).chain(list("XDG_CONFIG_DIRS", "/etc/xdg")).collect();
    let apps: Vec<PathBuf> = std::iter::once(data).chain(list("XDG_DATA_DIRS", "/usr/local/share:/usr/share")).map(|d| d.join("applications")).collect();
    app_in(url.split("://").next()?, &configs, &apps)
}

fn app_in(scheme: &str, configs: &[PathBuf], apps: &[PathBuf]) -> Option<String> {
    let mime = format!("x-scheme-handler/{scheme}");
    let handlers = |file: PathBuf, section: &str| -> Vec<String> {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        value(&text, section, &mime).map(|v| v.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default()
    };
    let chosen = configs.iter().chain(apps).map(|d| d.join("mimeapps.list"));
    let mut found: Vec<String> = chosen.clone().flat_map(|f| handlers(f, "Default Applications")).collect();
    found.extend(chosen.flat_map(|f| handlers(f, "Added Associations")));
    found.extend(apps.iter().flat_map(|d| handlers(d.join("mimeinfo.cache"), "MIME Cache")));
    found.iter().find_map(|id| apps.iter().find_map(|d| desktop_name(d, id)))
}

/// The `Name=` of desktop file `id`, whose dashes can stand for folders (`kde-foo.desktop` is
/// `kde/foo.desktop`).
fn desktop_name(dir: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(id)).or_else(|e| id.split_once('-').map_or(Err(e), |(sub, rest)| std::fs::read_to_string(dir.join(sub).join(rest)))).ok()?;
    value(&text, "Desktop Entry", "Name").filter(|n| !n.is_empty())
}

/// `key` in `[section]` of an ini-like file.
fn value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut within = false;
    for l in text.lines().map(str::trim) {
        if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            within = s == section;
        } else if within && let Some((k, v)) = l.split_once('=') && k.trim() == key {
            return Some(v.trim().to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_for_a_scheme() {
        let root = std::env::temp_dir().join(format!("midna-schemes-{}", std::process::id()));
        let (config, apps) = (root.join("config"), root.join("applications"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(apps.join("kde")).unwrap();
        let find = |s: &str| app_in(s, std::slice::from_ref(&config), std::slice::from_ref(&apps));
        assert_eq!(find("zoommtg"), None);
        std::fs::write(apps.join("Zoom.desktop"), "[Desktop Action x]\nName=New\n[Desktop Entry]\nName=Zoom\nName[de]=Z\n").unwrap();
        std::fs::write(apps.join("kde/other.desktop"), "[Desktop Entry]\nName=Other\n").unwrap();
        std::fs::write(apps.join("mimeinfo.cache"), "[MIME Cache]\nx-scheme-handler/zoommtg=gone.desktop;Zoom.desktop;\n").unwrap();
        assert_eq!(find("zoommtg").as_deref(), Some("Zoom"));
        std::fs::write(config.join("mimeapps.list"), "[Default Applications]\nx-scheme-handler/zoommtg=kde-other.desktop\n").unwrap();
        assert_eq!(find("zoommtg").as_deref(), Some("Other"), "the human's choice first");
        let _ = std::fs::remove_dir_all(&root);
    }
}
