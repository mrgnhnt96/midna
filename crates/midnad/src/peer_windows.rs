//! Windows: is the process on the other end of the socket the owner's app?
//!
//! Our Windows builds aren't code-signed, so this puts the answer together from what the kernel
//! says about the peer. All of it must hold, and anything that can't be read counts as an agent:
//! - A handle holds the process until the answer is in, so its pid can't become another
//!   process's while this looks ([`Peer`]).
//! - It runs as this user.
//! - It runs the installed app: the file that the install recorded
//!   (`midna_proto::install_record`) is the one its image was mapped from, asked of the kernel
//!   with that file open rather than by comparing paths, and its bytes are the ones recorded.
//!   So a copy of another program named midna-app.exe isn't the app, nor is one put in the
//!   installed app's place. Windows lets nobody write to a file while a process runs it.
//! - It didn't come from one of this home's terminals: it's in none of their jobs
//!   (`terminal_jobs_windows.rs`), and neither a terminal's shell nor this midnad is among its
//!   ancestors.
//!
//! A debug build goes by the app's name while its home has no record, so that a `cargo` build
//! works uninstalled. What this can't stop is in docs/SECURITY.md.
use crate::daemon::Daemon;
use crate::peer::{self, GuiIdentity};
use crate::terminal_jobs_windows as jobs;
use midna_proto::install_record::InstalledApp;
use midna_proto::ipc::UnixStream;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessImageFileMapping};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// Is the process that connected on `s` the owner's app?
pub(crate) fn is_owner(d: &Daemon, s: &UnixStream) -> bool {
    let Some(pid) = peer::stream_pid(s) else { return false };
    let Err(why) = check(d, pid) else { return true };
    // Its person will wonder why the app can't do things. Said once per process.
    static SAID: AtomicI32 = AtomicI32::new(0);
    if let Some(exe) = peer::pid_path(pid).filter(|e| peer::is_gui_name(e))
        && SAID.swap(pid, Ordering::Relaxed) != pid
    {
        eprintln!("midnad[{}]: the app (pid {pid}, {exe}) gets an agent's role: {why}", std::process::id());
    }
    false
}

/// `Ok` when `pid` is the owner's app, else why it isn't.
fn check(d: &Daemon, pid: i32) -> Result<(), String> {
    let peer = Peer::hold(pid).map_err(|e| format!("its process can't be opened ({e}); an app run as administrator can't be"))?;
    if !peer.same_user().map_err(|e| format!("its user can't be read: {e}"))? {
        return Err("it runs as another user".into());
    }
    is_app(d, &peer)?;
    if jobs::holds(&d.cfg.home, peer.raw()).map_err(|e| format!("whether it came from a terminal can't be read: {e}"))? {
        return Err("it was started from a terminal".into());
    }
    outside(&peer::ancestry(pid), &d.terminal_pids(), d.cfg.owns_process.then(|| std::process::id() as i32))?;
    if !peer.alive() {
        return Err("it exited".into());
    }
    Ok(())
}

fn is_app(d: &Daemon, peer: &Peer) -> Result<(), String> {
    if d.cfg.app_path.is_some() {
        // Tests and debug builds name the app by its path.
        let named = GuiIdentity { app_path: d.cfg.app_path.clone(), requirement: None };
        return match peer::pid_path(peer.pid) {
            Some(exe) if named.matches(&exe, peer.pid, None) => Ok(()),
            _ => Err("it isn't the app at MIDNA_APP_PATH".into()),
        };
    }
    match InstalledApp::read(&d.cfg.home) {
        Ok(Some(app)) => match runs(peer, &app) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("it isn't the installed app, {} ({})", app.path.display(), app.version)),
            Err(e) => Err(format!("it can't be compared with the installed app, {}: {e}", app.path.display())),
        },
        // Never in a release build: anything can have a name.
        Ok(None) if cfg!(debug_assertions) => match peer::pid_path(peer.pid) {
            Some(exe) if peer::is_gui_name(&exe) => Ok(()),
            _ => Err("it isn't named midna-app.exe".into()),
        },
        Ok(None) => Err("no installed app is recorded".into()),
        Err(e) => Err(format!("{} can't be read: {e}", InstalledApp::file(&d.cfg.home).display())),
    }
}

/// The process that connected, held: while this is open its pid is its own.
struct Peer {
    pid: i32,
    process: OwnedHandle,
}

impl Peer {
    /// The socket only gives a pid, which leaves the moment between connecting and this call for
    /// it to be reused.
    fn hold(pid: i32) -> io::Result<Peer> {
        let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid as u32) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: just opened, and ours.
        Ok(Peer { pid, process: unsafe { OwnedHandle::from_raw_handle(h) } })
    }

    fn raw(&self) -> HANDLE {
        self.process.as_raw_handle()
    }

    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_TIMEOUT }
    }

    fn same_user(&self) -> io::Result<bool> {
        let (theirs, ours) = (token_user(self.raw())?, token_user(unsafe { GetCurrentProcess() })?);
        // SAFETY: both buffers hold a TOKEN_USER, whose SID points into the same buffer.
        Ok(unsafe { EqualSid((*theirs.as_ptr().cast::<TOKEN_USER>()).User.Sid, (*ours.as_ptr().cast::<TOKEN_USER>()).User.Sid) != 0 })
    }

    /// When it started, in 100 ns: with the pid, this names one process.
    fn started(&self) -> io::Result<u64> {
        let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
        let [created, exited, kernel, user] = &mut t;
        if unsafe { GetProcessTimes(self.raw(), created, exited, kernel, user) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
    }

    /// Is `file` (open with FILE_EXECUTE) the one this process's image was mapped from? The file
    /// itself, whatever it's called now and was called then.
    fn runs_file(&self, file: &File) -> bool {
        let mut h: HANDLE = file.as_raw_handle();
        unsafe { NtQueryInformationProcess(self.raw(), ProcessImageFileMapping, (&raw mut h).cast(), std::mem::size_of::<HANDLE>() as u32, std::ptr::null_mut()) == 0 }
    }
}

/// A TOKEN_USER and the SID it points at, aligned for both.
fn token_user(process: HANDLE) -> io::Result<Vec<u64>> {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just opened, and ours.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // A SID is at most 68 bytes, so this always fits.
    let mut buf = vec![0u64; 32];
    let mut len = 0;
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(buf)
}

/// A process already found to run the recorded app: the app opens many connections, and reading
/// all of it takes a while. Its file can't have changed since, because it's running.
#[derive(Clone, PartialEq)]
struct Seen {
    pid: i32,
    started: u64,
    sha256: String,
}

/// Does `peer` run the app that `app` records?
fn runs(peer: &Peer, app: &InstalledApp) -> io::Result<bool> {
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(vec![]);
    let mut file = open_image(&app.path)?;
    // Most callers aren't the app, and end here.
    if !peer.runs_file(&file) {
        return Ok(false);
    }
    let this = Seen { pid: peer.pid, started: peer.started()?, sha256: app.sha256.to_ascii_lowercase() };
    // Held while it reads, so the connections an app opens at once wait for the first one's answer.
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&this) {
        return Ok(true);
    }
    let mut sha = Sha256::new();
    io::copy(&mut file, &mut sha)?;
    let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if hex != this.sha256 {
        return Ok(false);
    }
    seen.push(this);
    if seen.len() > 16 {
        seen.remove(0);
    }
    Ok(true)
}

/// Open an executable to read and to ask [`Peer::runs_file`] about.
fn open_image(exe: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().access_mode(FILE_GENERIC_READ | FILE_GENERIC_EXECUTE).open(exe)
}

/// `Ok` when `line` (a process and its ancestors, [`peer::ancestry`]) has none of `terminals`
/// (session id, shell pid) in it, nor midnad itself (`me`, None for a daemon inside another
/// process: a test's).
fn outside(line: &[i32], terminals: &[(String, i32)], me: Option<i32>) -> Result<(), String> {
    if line.len() >= peer::MAX_ANCESTRY {
        return Err("it has too many ancestors to read".into());
    }
    if line.iter().any(|p| terminals.iter().any(|(_, shell)| shell == p)) {
        return Err("it runs inside a terminal".into());
    }
    if me.is_some_and(|me| line.contains(&me)) {
        return Err("midnad started it".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("midnad-peer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sha_of(p: &Path) -> String {
        Sha256::digest(std::fs::read(p).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn this_process_is_this_user_and_alive() {
        let me = Peer::hold(std::process::id() as i32).unwrap();
        assert!(me.same_user().unwrap());
        assert!(me.alive());
        assert!(me.started().unwrap() > 0);
    }

    #[test]
    fn a_process_runs_its_own_file_and_no_copy_of_it() {
        let d = scratch("image");
        let exe = std::env::current_exe().unwrap();
        let me = Peer::hold(std::process::id() as i32).unwrap();
        assert!(me.runs_file(&open_image(&exe).unwrap()));
        let copy = d.join(exe.file_name().unwrap());
        std::fs::copy(&exe, &copy).unwrap();
        assert!(!me.runs_file(&open_image(&copy).unwrap()), "a copy with the same bytes and name");
        // Another name for the same file is the same file.
        let link = d.join("link.exe");
        if std::fs::hard_link(&exe, &link).is_ok() {
            assert!(me.runs_file(&open_image(&link).unwrap()));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_record_must_name_the_running_file_and_its_bytes() {
        let exe = std::env::current_exe().unwrap();
        let me = Peer::hold(std::process::id() as i32).unwrap();
        let right = InstalledApp::new(&exe, "1.0.0", sha_of(&exe)).unwrap();
        assert!(!runs(&me, &InstalledApp { sha256: "00".repeat(32), ..right.clone() }).unwrap());
        assert!(runs(&me, &right).unwrap());
        assert!(runs(&me, &right).unwrap(), "from the cache");
        assert!(!runs(&me, &InstalledApp { sha256: "00".repeat(32), ..right.clone() }).unwrap(), "after a match was cached");
        assert!(runs(&me, &InstalledApp { path: r"C:\none\midna-app.exe".into(), ..right }).is_err());
    }

    #[test]
    fn a_terminal_or_midnad_among_the_ancestors_is_refused() {
        let terminals = [("s1".to_string(), 30)];
        assert!(outside(&[10, 20], &terminals, Some(40)).is_ok());
        assert!(outside(&[10, 20, 30], &terminals, Some(40)).is_err());
        assert!(outside(&[10, 40], &terminals, Some(40)).is_err());
        assert!(outside(&[10, 40], &terminals, None).is_ok());
        let long: Vec<i32> = (100..100 + peer::MAX_ANCESTRY as i32).collect();
        assert!(outside(&long, &terminals, None).is_err());
    }
}
