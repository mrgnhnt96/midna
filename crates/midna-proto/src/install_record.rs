//! Windows: which `midna-app.exe` is the installed one. Installing or updating Midna writes it
//! to `MIDNA_HOME\app.json`, and midnad takes only a process running that very file, with these
//! bytes, for the owner's app (midnad's `peer_windows.rs`). Our Windows builds aren't
//! code-signed, so this stands in for the signature; docs/SECURITY.md says what it can't stop.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub path: PathBuf,
    /// Of the whole file, in lower-case hex.
    pub sha256: String,
    pub version: String,
    /// The file's size and modified time (ns since 1970) when it was hashed. They only tell the
    /// app that its record is out of date ([`InstalledApp::describes`]); midnad goes by the hash.
    pub size: u64,
    pub modified: u64,
}

impl InstalledApp {
    pub fn file(home: &Path) -> PathBuf {
        home.join("app.json")
    }

    /// The record for `exe` as it is now. The caller hashes the file.
    pub fn new(exe: &Path, version: &str, sha256: String) -> std::io::Result<InstalledApp> {
        let (size, modified) = stamp(exe)?;
        Ok(InstalledApp { path: exe.to_path_buf(), sha256, version: version.to_string(), size, modified })
    }

    /// `home`'s record. `Ok(None)` when there is none; one that can't be read is an error, never
    /// the same as none.
    pub fn read(home: &Path) -> std::io::Result<Option<InstalledApp>> {
        match std::fs::read(InstalledApp::file(home)) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(std::io::Error::from),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Written whole or not at all: midnad may be reading it.
    pub fn write(&self, home: &Path) -> std::io::Result<()> {
        let file = InstalledApp::file(home);
        crate::paths::guard_write(&file)?;
        std::fs::create_dir_all(home)?;
        let new = home.join(format!("app.json.{}.new", std::process::id()));
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&new, &file).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
    }

    /// Is this still the record of `exe` at `version`, as far as can be told without reading all
    /// of the file?
    pub fn describes(&self, exe: &Path, version: &str) -> bool {
        self.version == version
            && crate::paths::same_path(&self.path.to_string_lossy(), &exe.to_string_lossy())
            && stamp(exe).is_ok_and(|s| s == (self.size, self.modified))
    }
}

fn stamp(exe: &Path) -> std::io::Result<(u64, u64)> {
    let m = std::fs::metadata(exe)?;
    let modified = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    Ok((m.len(), modified))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("midna-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_record_reads_back_and_a_later_one_replaces_it() {
        let d = scratch("roundtrip");
        let (home, exe) = (d.join("home"), d.join("midna-app.exe"));
        std::fs::write(&exe, "one").unwrap();
        assert!(InstalledApp::read(&home).unwrap().is_none());
        let a = InstalledApp::new(&exe, "1.0.0", "aa".into()).unwrap();
        a.write(&home).unwrap();
        assert_eq!(InstalledApp::read(&home).unwrap(), Some(a));
        let b = InstalledApp::new(&exe, "1.1.0", "bb".into()).unwrap();
        b.write(&home).unwrap();
        assert_eq!(InstalledApp::read(&home).unwrap(), Some(b));
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1, "a temporary file was left");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// midnad accepts nobody on a broken record, where a debug build with none goes by name.
    #[test]
    fn a_broken_record_is_an_error_and_not_a_missing_one() {
        let d = scratch("broken");
        for text in ["", "{", "{}", "[]"] {
            std::fs::write(InstalledApp::file(&d), text).unwrap();
            assert!(InstalledApp::read(&d).is_err(), "{text:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_record_is_stale_once_the_file_the_version_or_the_place_changes() {
        let d = scratch("stale");
        let (exe, other) = (d.join("midna-app.exe"), d.join("other.exe"));
        std::fs::write(&exe, "one").unwrap();
        std::fs::copy(&exe, &other).unwrap();
        let r = InstalledApp::new(&exe, "1.0.0", "aa".into()).unwrap();
        assert!(r.describes(&exe, "1.0.0"));
        assert!(!r.describes(&exe, "1.1.0"));
        assert!(!r.describes(&other, "1.0.0"));
        std::fs::write(&exe, "longer").unwrap();
        assert!(!r.describes(&exe, "1.0.0"));
        std::fs::remove_file(&exe).unwrap();
        assert!(!r.describes(&exe, "1.0.0"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
