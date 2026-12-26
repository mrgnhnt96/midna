//! Stable binary location: `MIDNA_HOME/bin/current/midnad` (and `bin/current/midna`), one fixed
//! path that every build is renamed over in place.
//!
//! macOS keys midnad's Local Network answer on (signing id, exact program path), so the path
//! midnad runs from never changes between builds. `bin/current` is a real directory;
//! `midnad --install-self` copies the running midnad (and the `midna` CLI next to it, if any) in
//! as `.midnad.new.<pid>`, keeps the build it replaces as `midnad.prev` (a hard link, so a daemon
//! still running that build finds it there) and renames the new one over `midnad`. The same
//! bytes are a no-op. launchd's trampoline, `daemon.restart`, `daemon.upgrade` and the upgrade
//! watchdog's fallback all run `bin/current/midnad`; the fallback first renames `midnad.prev`
//! back over it.
//!
//! Earlier installs made `bin/current` a symlink to `bin/<version>-<hash>/`. The first install
//! after that builds a real directory beside it holding the linked build, swaps it in for the
//! symlink in one step and then installs over it as usual, so the linked build becomes
//! `midnad.prev`. The versioned directories stay; the app prunes them.
//!
//! Windows keeps a folder per build instead: `install_windows.rs`.
//!
//! The path no longer tells two builds apart, so `daemon.info` reports a `build_id` (see
//! [`build_id`]).
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The executable this process started from, opened at startup so it can still be read (for
/// [`build_id`] and [`save_running_image`]) after an install renames another build over its
/// path. The fd is CLOEXEC, so an upgrade's execv doesn't leak it.
struct Running {
    /// Resolved at startup.
    path: PathBuf,
    file: Option<std::fs::File>,
    /// (st_dev, st_ino) of the image: a rename keeps it, a copy doesn't.
    id: Option<(u64, u64)>,
}

static RUNNING: std::sync::OnceLock<Option<Running>> = std::sync::OnceLock::new();
static BUILD_ID: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

fn running() -> Option<&'static Running> {
    RUNNING
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let file = std::fs::File::open(&exe).ok();
            let id = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| (m.dev(), m.ino()));
            Some(Running { path: std::fs::canonicalize(&exe).unwrap_or(exe), file, id })
        })
        .as_ref()
}

/// The resolved path of the binary this process started from (`bin/current/midnad` when
/// installed). `main` calls this first thing, so the identity it records is the image we run,
/// not a build an install renamed over the path since.
pub fn running_binary() -> Option<PathBuf> {
    running().map(|r| r.path.clone())
}

/// Tells two builds apart now that they share one path: the first 16 hex digits of the
/// SHA-256 of the running executable's bytes (the same as hashing the installed file, since an
/// install copies it unchanged). Read from the file opened at startup, on first use.
pub fn build_id() -> Option<String> {
    BUILD_ID
        .get_or_init(|| {
            use std::io::{Read, Seek};
            let mut f = running()?.file.as_ref()?;
            f.seek(std::io::SeekFrom::Start(0)).ok()?;
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                match f.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => h.update(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => return None,
                }
            }
            Some(h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect())
        })
        .clone()
}

/// `path` is the file this process's image was started from (same inode).
pub fn is_running_image(path: &Path) -> bool {
    let id = std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
    id.is_some() && running().and_then(|r| r.id) == id
}

/// Where the running build lives now: its own path, or `midnad.prev` beside it once an install
/// renamed a newer build over that path. (Today's app compares this path with
/// `bin/current/midnad` to decide whether to upgrade.)
pub fn running_image_path() -> Option<PathBuf> {
    let path = running_binary()?;
    if is_running_image(&path) {
        return Some(path);
    }
    let prev = prev_of(&path);
    Some(if is_running_image(&prev) { prev } else { path })
}

pub fn bin_root(home: &Path) -> PathBuf {
    home.join("bin")
}

pub fn current_dir(home: &Path) -> PathBuf {
    bin_root(home).join("current")
}

/// The one path midnad runs from.
pub fn current_binary(home: &Path) -> PathBuf {
    current_dir(home).join("midnad")
}

/// The installed `midna` CLI, beside it.
pub fn current_cli(home: &Path) -> PathBuf {
    current_dir(home).join("midna")
}

/// The build the last install replaced: the upgrade watchdog's fallback.
pub fn prev_binary(home: &Path) -> PathBuf {
    prev_of(&current_binary(home))
}

fn prev_of(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".prev");
    PathBuf::from(s)
}

/// This process runs an installed build (from `MIDNA_HOME/bin/`), not a dev build elsewhere.
pub fn running_installed(home: &Path) -> bool {
    let root = std::fs::canonicalize(bin_root(home)).unwrap_or_else(|_| bin_root(home));
    running_binary().is_some_and(|p| p.starts_with(&root))
}

/// What `midnad --install-self` did.
#[derive(Debug, PartialEq)]
pub struct Installed {
    /// `bin/current/midnad`.
    pub binary: PathBuf,
    /// A new build went in (false: it was already there).
    pub changed: bool,
    /// `bin/current` was a symlink to a versioned directory and is a real directory now.
    pub migrated: bool,
}

/// Install the running executable (and the `midna` next to it) at the fixed path.
pub fn install_self(home: &Path) -> std::io::Result<Installed> {
    let exe = std::env::current_exe()?;
    let root = bin_root(home);
    midna_proto::paths::guard_write(&root)?;
    std::fs::create_dir_all(&root)?;
    let migrated = ensure_current_dir(&root)?;
    let dir = root.join("current");
    let mut changed = replace_in_place(&exe, &dir.join("midnad"))?;
    if let Some(cli) = exe.parent().map(|p| p.join("midna")).filter(|p| p.is_file()) {
        changed |= replace_in_place(&cli, &dir.join("midna"))?;
    }
    Ok(Installed { binary: dir.join("midnad"), changed, migrated })
}

/// Make `bin/current` a real directory. An old symlink to `bin/<version>-<hash>/` is replaced
/// by a directory holding the same builds (hard links), swapped in atomically where the volume
/// allows (`renamex_np` RENAME_SWAP on APFS, `renameat2` RENAME_EXCHANGE on Linux), so `bin/current/midnad` never goes missing.
/// Returns whether it migrated.
fn ensure_current_dir(root: &Path) -> std::io::Result<bool> {
    let cur = root.join("current");
    let meta = match std::fs::symlink_metadata(&cur) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(&cur)?;
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        return Ok(false);
    }
    if !meta.file_type().is_symlink() {
        return Err(std::io::Error::other(format!("{} is neither a directory nor a symlink", cur.display())));
    }
    let tmp = root.join(format!(".current.new.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir(&tmp)?;
    for name in ["midnad", "midna"] {
        let linked = cur.join(name);
        if linked.is_file() {
            link_or_copy(&linked, &tmp.join(name))?;
        }
    }
    if swap(&tmp, &cur).is_ok() {
        // `tmp` is the old symlink now.
        let _ = std::fs::remove_file(&tmp);
    } else {
        std::fs::remove_file(&cur)?;
        std::fs::rename(&tmp, &cur)?;
    }
    Ok(true)
}

/// Exchange two entries on one volume atomically.
#[cfg(target_os = "linux")]
fn swap(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let a = std::ffi::CString::new(a.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(b.as_os_str().as_bytes())?;
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_EXCHANGE) };
    if r == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// Exchange two entries on one volume atomically.
#[cfg(target_os = "macos")]
fn swap(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn renamex_np(from: *const libc::c_char, to: *const libc::c_char, flags: libc::c_uint) -> libc::c_int;
    }
    const RENAME_SWAP: libc::c_uint = 0x2;
    let a = std::ffi::CString::new(a.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(b.as_os_str().as_bytes())?;
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), RENAME_SWAP) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// Put `from`'s bytes at `to` by renaming a fresh copy over it, keeping what was there as
/// `<to>.prev`. Returns false (and touches nothing) when `to` already has those bytes.
fn replace_in_place(from: &Path, to: &Path) -> std::io::Result<bool> {
    if same_bytes(from, to) {
        return Ok(false);
    }
    let dir = to.parent().ok_or_else(|| std::io::Error::other("no parent directory"))?;
    let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let pid = std::process::id();
    let new = dir.join(format!(".{name}.new.{pid}"));
    let _ = std::fs::remove_file(&new);
    std::fs::copy(from, &new)?;
    std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    if std::fs::symlink_metadata(to).is_ok_and(|m| m.is_file()) {
        // A link can't replace an existing name, so make it beside and rename it over.
        let prev_tmp = dir.join(format!(".{name}.prev.{pid}"));
        let _ = std::fs::remove_file(&prev_tmp);
        link_or_copy(to, &prev_tmp)?;
        std::fs::rename(&prev_tmp, prev_of(to))?;
    }
    std::fs::rename(&new, to)?;
    Ok(true)
}

fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    Ok(())
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    ma.len() == mb.len() && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// Write the running image's bytes (read from the file opened at startup) to `to`, by a rename
/// over it. For a fallback when no file on disk holds our build any more.
pub fn save_running_image(to: &Path) -> std::io::Result<()> {
    use std::io::Seek;
    let mut f = running().and_then(|r| r.file.as_ref()).ok_or_else(|| std::io::Error::other("the running image isn't open"))?;
    f.seek(std::io::SeekFrom::Start(0))?;
    let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let tmp = to.with_file_name(format!(".{name}.save.{}", std::process::id()));
    let mut out = std::fs::File::create(&tmp)?;
    std::io::copy(&mut f, &mut out)?;
    std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    std::fs::rename(&tmp, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let h = PathBuf::from(format!("/tmp/midna-inst-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&h);
        h
    }

    fn ino(p: &Path) -> u64 {
        std::fs::metadata(p).unwrap().ino()
    }

    #[test]
    fn install_self_renames_over_the_fixed_path() {
        let home = home("fixed");
        let r = install_self(&home).unwrap();
        let cur = current_binary(&home);
        assert_eq!(r, Installed { binary: cur.clone(), changed: true, migrated: false });
        assert!(std::fs::symlink_metadata(current_dir(&home)).unwrap().is_dir(), "bin/current is a real directory");
        assert_eq!(std::fs::canonicalize(&cur).unwrap(), std::fs::canonicalize(&home).unwrap().join("bin/current/midnad"));
        assert!(same_bytes(&std::env::current_exe().unwrap(), &cur));
        assert!(!prev_binary(&home).exists(), "nothing to keep on a first install");
        // The same bytes again: nothing changes.
        let before = ino(&cur);
        assert_eq!(install_self(&home).unwrap().changed, false);
        assert_eq!(ino(&cur), before);
        assert!(!prev_binary(&home).exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_new_build_keeps_the_old_one_as_prev() {
        let home = home("prev");
        std::fs::create_dir_all(current_dir(&home)).unwrap();
        let cur = current_binary(&home);
        std::fs::write(&cur, b"old build").unwrap();
        let old = ino(&cur);
        let r = install_self(&home).unwrap();
        assert!(r.changed && !r.migrated);
        assert!(same_bytes(&std::env::current_exe().unwrap(), &cur));
        let prev = prev_binary(&home);
        assert_eq!(std::fs::read(&prev).unwrap(), b"old build");
        assert_eq!(ino(&prev), old, "prev is the replaced file itself, so a daemon running it finds it");
        // No temp files left behind.
        let names: Vec<String> = std::fs::read_dir(current_dir(&home)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.starts_with('.')), "{names:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_symlinked_current_becomes_a_real_directory() {
        let home = home("migrate");
        let root = bin_root(&home);
        let versioned = root.join("0.1.0-abcd1234");
        std::fs::create_dir_all(&versioned).unwrap();
        std::fs::write(versioned.join("midnad"), b"linked build").unwrap();
        std::os::unix::fs::symlink("0.1.0-abcd1234", root.join("current")).unwrap();
        let linked = ino(&versioned.join("midnad"));
        let r = install_self(&home).unwrap();
        assert!(r.changed && r.migrated);
        let meta = std::fs::symlink_metadata(current_dir(&home)).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert!(same_bytes(&std::env::current_exe().unwrap(), &current_binary(&home)));
        assert_eq!(std::fs::read(prev_binary(&home)).unwrap(), b"linked build");
        assert_eq!(ino(&prev_binary(&home)), linked, "the linked build itself, as prev");
        assert!(versioned.join("midnad").is_file(), "versioned directories stay");
        let names: Vec<String> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.starts_with('.')), "{names:?}");
        // Installing again is a no-op on the real directory.
        assert_eq!(install_self(&home).unwrap(), Installed { binary: current_binary(&home), changed: false, migrated: false });
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_running_image_is_found_by_inode() {
        let exe = std::env::current_exe().unwrap();
        assert!(is_running_image(&exe));
        assert_eq!(running_image_path(), running_binary());
        let home = home("image");
        std::fs::create_dir_all(&home).unwrap();
        let copy = home.join("copy");
        std::fs::copy(&exe, &copy).unwrap();
        assert!(!is_running_image(&copy), "a copy is another file");
        let saved = home.join("saved");
        save_running_image(&saved).unwrap();
        assert!(same_bytes(&exe, &saved));
        let id = build_id().unwrap();
        assert_eq!(id.len(), 16);
        let want: String = Sha256::digest(std::fs::read(&exe).unwrap()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        assert_eq!(id, want);
        let _ = std::fs::remove_dir_all(&home);
    }
}
