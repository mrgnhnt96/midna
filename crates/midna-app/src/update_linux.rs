//! Replacing a Linux AppImage with a newer one: [`stage`] checks the download, [`apply`] puts it
//! where the running one is. The app carries on from the old file, which stays readable until it
//! exits; `install::relaunch_after_exit` then starts the new one.
//!
//! A .deb is never replaced from here (`install::updates_itself`): apt owns its files.
use crate::install::{self, BUNDLE_MARKER, Package};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Check the AppImage at `archive` (its signature has been) and move it into `dir`: it runs here,
/// and is the version the feed named.
pub fn stage(archive: &Path, dir: &Path, expect_version: &str, _bundle: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(dir);
    let scratch = dir.join("check");
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(&scratch).map_err(|e| io(&scratch, e))?;
    std::fs::set_permissions(archive, std::fs::Permissions::from_mode(0o755)).map_err(|e| io(archive, e))?;
    let marker = format!("usr/lib/midna/{BUNDLE_MARKER}");
    let o = Command::new(archive).args(["--appimage-extract", &marker]).current_dir(&scratch).stdin(Stdio::null()).output().map_err(|e| format!("the update doesn't run here: {e}"))?;
    let text = std::fs::read_to_string(scratch.join("squashfs-root").join(&marker))
        .map_err(|_| format!("the update isn't a Midna AppImage: {}", String::from_utf8_lossy(&o.stderr).trim()))?;
    check_marker(&text, expect_version)?;
    let _ = std::fs::remove_dir_all(&scratch);
    let staged = dir.join(archive.file_name().unwrap_or_default());
    std::fs::rename(archive, &staged).map_err(|e| io(&staged, e))?;
    Ok(staged)
}

fn check_marker(text: &str, expect_version: &str) -> Result<(), String> {
    match install::package(text) {
        Some((Package::AppImage, v)) if v == expect_version => Ok(()),
        Some((Package::AppImage, v)) => Err(format!("the update says it is {v}, the feed said {expect_version}")),
        _ => Err("the update isn't a Midna AppImage".into()),
    }
}

/// Put `staged` in the place of the AppImage this app runs from.
pub fn apply(staged: &Path, _bundle: &Path) -> Result<(), String> {
    let to = install::appimage().ok_or("this Midna isn't running from an AppImage")?;
    replace(staged, to)?;
    let _ = std::fs::remove_dir_all(staged.parent().unwrap_or(staged));
    Ok(())
}

/// Copy `from` over `to` in one step: `to` is always the whole old file or the whole new one. A
/// symlink stays one, and what it points at is replaced.
fn replace(from: &Path, to: &Path) -> Result<(), String> {
    let to = std::fs::canonicalize(to).map_err(|e| format!("{}: {e}", to.display()))?;
    midna_proto::paths::guard_write(&to).map_err(|e| e.to_string())?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let tmp = to.with_file_name(format!(".{name}.update-{}", std::process::id()));
    let copy = || -> std::io::Result<()> {
        let mode = std::fs::metadata(&to)?.permissions().mode() | 0o500;
        let mut out = std::fs::File::create(&tmp)?;
        std::io::copy(&mut std::fs::File::open(from)?, &mut out)?;
        out.flush()?;
        out.set_permissions(std::fs::Permissions::from_mode(mode & 0o7777))?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&tmp, &to)
    };
    copy().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("can't replace {}: {e}", to.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_appimage_of_the_version_the_feed_named_passes() {
        assert_eq!(check_marker("Midna 1.2.3 appimage. With this file\n", "1.2.3"), Ok(()));
        assert!(check_marker("Midna 1.2.2 appimage.\n", "1.2.3").unwrap_err().contains("says it is 1.2.2"));
        assert!(check_marker("Midna 1.2.3 deb.\n", "1.2.3").is_err());
        assert!(check_marker("", "1.2.3").is_err());
    }

    #[test]
    fn a_file_is_replaced_through_its_symlink_and_stays_executable() {
        let d = std::env::temp_dir().join(format!("midna-update-linux-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (new, real, link) = (d.join("new"), d.join("Midna.AppImage"), d.join("link"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // The running app has it open.
        let mut running = std::fs::File::open(&real).unwrap();
        replace(&new, &link).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(std::fs::read_link(&link).unwrap(), real);
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o700);
        let mut old = String::new();
        std::io::Read::read_to_string(&mut running, &mut old).unwrap();
        assert_eq!(old, "old");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no copy left behind");
        assert!(replace(&new, &d.join("gone")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
