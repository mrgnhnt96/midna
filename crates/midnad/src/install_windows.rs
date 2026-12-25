//! Windows' half of install.rs: `MIDNA_HOME\bin\current` names `MIDNA_HOME\bin\<version>-<hash>\`.
//! Windows won't replace a program that's running, so each build gets a folder of its own rather
//! than one fixed path. `midnad --install-self` copies the running midnad (and the `midna` CLI
//! next to it, if any) into it and swaps `current` atomically.
//!
//! Making a symlink needs a privilege (or Developer Mode), so `bin\current` is a small text file
//! naming the folder, swapped by write + rename. The newer ConPTY's files beside midnad.exe go
//! with it (`pty::CONPTY_FILES`), and so does the terminal keeper, `midna-pty.exe`
//! ([`KEEPER_EXE`]).
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

static RUNNING: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// The resolved path of the binary this process started from. `current_exe` is the path as
/// launched, so it's resolved once, at startup (`main` calls this first thing).
pub fn running_binary() -> Option<PathBuf> {
    RUNNING.get_or_init(|| std::env::current_exe().ok().map(|p| midna_proto::paths::canonical(&p).unwrap_or(p))).clone()
}

pub fn bin_root(home: &Path) -> PathBuf {
    home.join("bin")
}

/// The midnad `bin\current` names.
pub fn current_binary(home: &Path) -> PathBuf {
    let root = bin_root(home);
    let name = std::fs::read_to_string(root.join("current")).unwrap_or_default();
    root.join(name.trim()).join("midnad.exe")
}

/// The `midna` CLI beside it.
pub fn current_cli(home: &Path) -> PathBuf {
    current_binary(home).with_file_name("midna.exe")
}

/// The `midna` CLI the agents' global config runs, `bin\midna.exe`. The versioned
/// folder's copy moves with every update; this path doesn't, and each install (and midnad, when
/// it finds this one out of date) makes it a copy of `current_cli` again. Nothing in midna
/// removes it, `--uninstall` included.
pub fn stable_cli(home: &Path) -> PathBuf {
    bin_root(home).join("midna.exe")
}

/// Make [`stable_cli`] a copy of [`current_cli`] unless it is one already (a copy keeps the
/// source's time, so the same size and time means current). One that's running (a hook waiting
/// on an approval) can't be replaced, only renamed: it's moved aside and removed on a later call.
/// Returns whether it's current now.
pub fn refresh_stable_cli(home: &Path) -> bool {
    // midnad refreshes from several threads (polls, launches, hooks RPCs): one at a time. The
    // temp and aside names also carry a per-call number, for `--install-self` running alongside.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (src, stable) = (current_cli(home), stable_cli(home));
    let Some(want) = std::fs::metadata(&src).ok().filter(|m| m.is_file()) else { return false };
    let root = bin_root(home);
    for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(".midna.") && name.ends_with(".old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if std::fs::metadata(&stable).is_ok_and(|m| m.len() == want.len() && m.modified().ok() == want.modified().ok()) {
        return true;
    }
    let id = format!("{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let tmp = root.join(format!(".midna.{id}.tmp"));
    if std::fs::copy(&src, &tmp).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    // Straight over the old one when it isn't running, so there's no moment without it.
    if std::fs::rename(&tmp, &stable).is_ok() {
        return true;
    }
    let aside = root.join(format!(".midna.{id}.old"));
    if std::fs::rename(&stable, &aside).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, &stable).is_ok() {
        let _ = std::fs::remove_file(&aside);
        return true;
    }
    // Never leave it missing: the old copy goes back.
    let _ = std::fs::rename(&aside, &stable);
    let _ = std::fs::remove_file(&tmp);
    false
}

/// Tells two builds apart: the first 16 hex digits of the SHA-256 of the running executable,
/// read from its path (Windows doesn't let a running program's file change).
pub fn build_id() -> Option<String> {
    static ID: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ID.get_or_init(|| Some(Sha256::digest(std::fs::read(running_binary()?).ok()?).iter().take(8).map(|b| format!("{b:02x}")).collect())).clone()
}

/// Where the running build lives: installs never move it.
pub fn running_image_path() -> Option<PathBuf> {
    running_binary()
}

/// This process runs an installed build (from `MIDNA_HOME\bin\`), not a dev build elsewhere.
pub fn running_installed(home: &Path) -> bool {
    let root = midna_proto::paths::canonical(&bin_root(home)).unwrap_or_else(|_| bin_root(home));
    running_binary().is_some_and(|p| p.starts_with(&root))
}

/// What `midnad --install-self` did.
#[derive(Debug, PartialEq)]
pub struct Installed {
    /// The midnad `bin\current` names now.
    pub binary: PathBuf,
    /// A new build went in (false: it was already there).
    pub changed: bool,
    /// Only on a Mac: `bin/current` was a symlink and is a directory now.
    pub migrated: bool,
}

/// Install the running executable and what's beside it.
pub fn install_self(home: &Path) -> std::io::Result<Installed> {
    let before = current_binary(home);
    let binary = install(&std::env::current_exe()?, home)?.join("midnad.exe");
    Ok(Installed { changed: binary != before, binary, migrated: false })
}

/// Install the midnad at `exe` and what's beside it. Returns the build's folder.
fn install(exe: &Path, home: &Path) -> std::io::Result<PathBuf> {
    let bytes = std::fs::read(exe)?;
    let hash: String = Sha256::digest(&bytes).iter().take(4).map(|b| format!("{b:02x}")).collect();
    let name = format!("{}-{hash}", midna_proto::VERSION);
    let root = bin_root(home);
    midna_proto::paths::guard_write(&root)?;
    let dir = root.join(&name);
    std::fs::create_dir_all(&dir)?;
    // Files whose copy there is the same are skipped: a daemon or CLI running from `dir` has them
    // in use, and Windows won't replace a file that's in use.
    if !same_bytes(exe, &dir.join("midnad.exe")) {
        copy_exec(exe, &dir.join("midnad.exe"))?;
    }
    if let Some(cli) = exe.parent().map(|p| p.join("midna.exe")).filter(|p| p.is_file() && !same_bytes(p, &dir.join("midna.exe"))) {
        copy_exec(&cli, &dir.join("midna.exe"))?;
    }
    for name in crate::pty::CONPTY_FILES {
        let (from, to) = (exe.with_file_name(name), dir.join(name));
        if from.is_file() && !same_bytes(&from, &to) {
            copy_exec(&from, &to)?;
        }
    }
    // The terminal keeper goes with midnad, so a keeper runs from the folder of the build that
    // started it and keeps it until its terminal closes. A running one is moved aside rather
    // than replaced (a dev build can change the keeper without changing midnad).
    {
        let (from, to) = (exe.with_file_name(KEEPER_EXE), dir.join(KEEPER_EXE));
        if from.is_file() && !same_bytes(&from, &to) {
            replace_running(&from, &to)?;
        }
        clear_aside(&dir);
    }
    // Atomic swap: a new pointer file renamed over the old one.
    let tmp = root.join(format!(".current.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&tmp, &name)?;
    std::fs::rename(&tmp, root.join("current"))?;
    // midnad does it later if this can't (one still running that can't be moved either).
    refresh_stable_cli(home);
    Ok(dir)
}

/// The terminal keeper, `midna-pty.exe` (crates/midna-pty), installed beside midnad.
pub const KEEPER_EXE: &str = "midna-pty.exe";

/// Copy `from` over `to`, which may be running: Windows won't replace a running program but
/// will rename it, so a running `to` is renamed to `.<name>.<n>.old` first (and put back if the
/// copy can't take its place).
fn replace_running(from: &Path, to: &Path) -> std::io::Result<()> {
    let tmp = to.with_extension("tmp");
    std::fs::copy(from, &tmp)?;
    if std::fs::rename(&tmp, to).is_ok() {
        return Ok(());
    }
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let aside = to.with_file_name(format!(".{name}.{}.old", std::process::id()));
    if let Err(e) = std::fs::rename(to, &aside) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, to).inspect_err(|_| {
        let _ = std::fs::rename(&aside, to);
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Remove the copies [`replace_running`] moved aside, once nothing runs them.
fn clear_aside(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && name.ends_with(".old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) if x.len() == y.len() => std::fs::read(a).ok().is_some_and(|a| std::fs::read(b).ok().is_some_and(|b| a == b)),
        _ => false,
    }
}

fn copy_exec(from: &Path, to: &Path) -> std::io::Result<()> {
    let tmp = to.with_extension("tmp");
    std::fs::copy(from, &tmp)?;
    std::fs::rename(&tmp, to)
}

#[cfg(test)]
mod tests {
    #[test]
    fn install_self_versions_and_points_current() {
        let home = std::env::temp_dir().join(format!("midna-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let first = super::install_self(&home).unwrap();
        assert!(first.binary.is_file() && first.changed && !first.migrated);
        let cur = super::current_binary(&home);
        assert!(cur.is_file());
        assert_eq!(std::fs::canonicalize(&cur).unwrap(), std::fs::canonicalize(&first.binary).unwrap());
        // Re-installing the same binary is idempotent.
        assert_eq!(super::install_self(&home).unwrap(), super::Installed { changed: false, ..first });
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The agents' global config names `bin\midna.exe`: an update leaves the path alone and makes
    /// it the new CLI, even while a hook is running the old one.
    #[test]
    fn the_stable_cli_follows_updates_even_while_running() {
        let home = std::env::temp_dir().join(format!("midna-inst-stable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin = super::bin_root(&home);
        let point = |v: &str, body: &[u8]| {
            std::fs::create_dir_all(bin.join(v)).unwrap();
            std::fs::write(bin.join(v).join("midna.exe"), body).unwrap();
            std::fs::write(bin.join("current"), v).unwrap();
        };
        let stable = super::stable_cli(&home);
        assert!(!super::refresh_stable_cli(&home), "nothing installed, nothing to copy");
        assert!(!stable.exists());

        point("v1", b"one");
        assert!(super::refresh_stable_cli(&home));
        assert_eq!(std::fs::read(&stable).unwrap(), b"one");
        assert!(super::refresh_stable_cli(&home), "already current");

        // A hook running it: a real program, since only a running image refuses to be replaced.
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::fs::copy(std::path::Path::new(&system).join(r"System32\PING.EXE"), &stable).unwrap();
        let mut running = std::process::Command::new(&stable).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        point("v2", b"two, a new version");
        let refreshed = super::refresh_stable_cli(&home);
        let _ = running.kill();
        let _ = running.wait();
        assert!(refreshed);
        assert_eq!(std::fs::read(&stable).unwrap(), b"two, a new version");
        // The running one was moved aside; the next call clears it away.
        let left = || -> Vec<String> { std::fs::read_dir(&bin).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(".midna.")).collect() };
        assert_eq!(left().len(), 1, "{:?}", left());
        assert!(super::refresh_stable_cli(&home));
        assert!(left().is_empty(), "{:?}", left());

        // midnad's threads refreshing at once leave one whole, current copy.
        let big: Vec<u8> = (0..4_000_000u32).map(|i| i as u8).collect();
        point("v3", &big);
        let all: Vec<bool> = std::thread::scope(|s| (0..8).map(|_| s.spawn(|| super::refresh_stable_cli(&home))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
        assert!(all.iter().all(|&ok| ok), "{all:?}");
        assert!(std::fs::read(&stable).unwrap() == big);
        let tmps: Vec<_> = std::fs::read_dir(&bin).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(tmps.is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_newer_conpty_goes_with_midnad_and_one_in_use_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("midna-inst-conpty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (bundle, home) = (root.join("bundle"), root.join("home"));
        std::fs::create_dir_all(&bundle).unwrap();
        let exe = bundle.join("midnad.exe");
        std::fs::write(&exe, "midnad").unwrap();
        let dir = super::install(&exe, &home).unwrap();
        assert!(!dir.join("conpty.dll").exists(), "none beside it, none installed");

        for name in crate::pty::CONPTY_FILES {
            std::fs::write(bundle.join(name), name).unwrap();
        }
        assert_eq!(super::install(&exe, &home).unwrap(), dir);
        for name in crate::pty::CONPTY_FILES {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), name);
        }
        // A daemon running from there has them (and itself) open the way a loaded DLL is (no
        // sharing for delete): installing the same files again leaves them be.
        let held: Vec<_> = crate::pty::CONPTY_FILES
            .iter()
            .chain(&["midnad.exe"])
            .map(|name| std::fs::OpenOptions::new().read(true).share_mode(1 /* FILE_SHARE_READ */).open(dir.join(name)).unwrap())
            .collect();
        assert_eq!(super::install(&exe, &home).unwrap(), dir);
        drop(held);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The keeper goes with midnad; one a live terminal runs is moved aside for a new copy, and
    /// cleared away once it has stopped.
    #[test]
    fn the_keeper_goes_with_midnad_even_while_one_runs() {
        let root = std::env::temp_dir().join(format!("midna-inst-keeper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (bundle, home) = (root.join("bundle"), root.join("home"));
        std::fs::create_dir_all(&bundle).unwrap();
        let exe = bundle.join("midnad.exe");
        std::fs::write(&exe, "midnad").unwrap();
        let dir = super::install(&exe, &home).unwrap();
        let keeper = dir.join(super::KEEPER_EXE);
        assert!(!keeper.exists(), "none beside it, none installed");

        // A real program, since only a running image refuses to be replaced.
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::fs::copy(std::path::Path::new(&system).join(r"System32\PING.EXE"), bundle.join(super::KEEPER_EXE)).unwrap();
        assert_eq!(super::install(&exe, &home).unwrap(), dir);
        let mut running = std::process::Command::new(&keeper).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();

        std::fs::write(bundle.join(super::KEEPER_EXE), "a newer keeper").unwrap();
        let installed = super::install(&exe, &home);
        let aside: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".old")).collect();
        let _ = running.kill();
        let _ = running.wait();
        assert_eq!(installed.unwrap(), dir);
        assert_eq!(std::fs::read_to_string(&keeper).unwrap(), "a newer keeper");
        assert_eq!(aside.len(), 1, "{aside:?}");
        super::install(&exe, &home).unwrap();
        assert!(!dir.join(&aside[0]).exists(), "the old copy is cleared once it stops");
        let _ = std::fs::remove_dir_all(&root);
    }
}
