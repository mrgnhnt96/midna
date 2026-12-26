//! Linux: is the process on the other end of the socket the owner's app?
//!
//! Linux has no code signatures and no audit token, so this puts the answer together from what
//! the kernel says about the peer. All of it must hold, and anything that can't be read counts
//! as an agent:
//! - It runs as this user (`SO_PEERCRED`).
//! - Its pid is held by a pidfd until the answer is in, so every `/proc` read below is about the
//!   process that connected and not a later one with its pid ([`Peer`]).
//! - It runs midna's app: the bytes of `/proc/<pid>/exe` end in a signature by the release key
//!   this midnad was built with ([`Image`]). The file's name and place say nothing, so the .deb's
//!   `/usr/bin/midna-app` and the one in an AppImage's mount are the same app, and a renamed copy
//!   of something else isn't. `midna-release sign-app` (packaging/release-tool) signs it.
//! - It doesn't descend from this midnad or one of its terminals, isn't in a terminal's POSIX
//!   session, and isn't in midnad's own systemd service ([`outside`]). midnad is a child
//!   subreaper ([`adopt_orphans`]), so a process that leaves its terminal (`setsid`, `nohup`, a
//!   double fork) becomes midnad's child instead of init's, and is still found here.
//!
//! What this can't stop is in docs/SECURITY.md.
use crate::daemon::Daemon;
use crate::peer::{GuiIdentity, pid_path};
use crate::procs;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

/// A signed app is its executable, then the 64-byte ed25519 signature, then this. It's inside
/// the file (an ELF ignores what follows it) so that a running app keeps its own signature when
/// an update replaces the file on disk. packaging/release-tool writes the same.
const MAGIC: &[u8; 16] = b"midna-app-sig-1\n";
const TRAILER: u64 = 64 + MAGIC.len() as u64;

/// What the signature covers. The release tool's `app_message` must match.
fn app_message(sha256: &str) -> String {
    format!("midna-app-v1\nsha256={sha256}\n")
}

/// The release key's public half (`MIDNA_UPDATE_PUBKEY` at build time, the key the app checks
/// updates with). Debug builds take one from `MIDNA_APP_PUBKEY` instead, for the tests: a release
/// midnad that did would let an agent start one that trusts the agent's own key. Without a key
/// no app is the owner's.
pub fn app_key_from_env() -> Option<[u8; 32]> {
    let built = option_env!("MIDNA_UPDATE_PUBKEY").and_then(parse_key);
    match std::env::var("MIDNA_APP_PUBKEY") {
        Ok(k) if cfg!(debug_assertions) => parse_key(&k),
        _ => built,
    }
}

fn parse_key(b64: &str) -> Option<[u8; 32]> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?.try_into().ok()
}

/// Make this process the parent of every orphan below it (`PR_SET_CHILD_SUBREAPER`), so leaving
/// a terminal doesn't hide that a process came from one. It lasts across an exec, and children
/// don't inherit it. `reaper.rs` waits for the orphans when they exit.
pub fn adopt_orphans() -> std::io::Result<()> {
    match unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Is the process that connected on `fd` the owner's app?
pub(crate) fn is_owner(d: &Daemon, fd: RawFd) -> bool {
    let Ok(peer) = Peer::hold(fd) else { return false };
    let app = match &d.cfg.app_path {
        // Tests and debug builds name the app by its path.
        Some(_) => pid_path(peer.pid).is_some_and(|exe| GuiIdentity { app_path: d.cfg.app_path.clone(), requirement: None }.matches(&exe, peer.pid, None)),
        None => d.cfg.app_key.is_some_and(|key| signed(peer.pid, &key)),
    };
    if !app {
        return false;
    }
    let me = d.cfg.owns_process.then(|| std::process::id() as i32);
    let place = outside(peer.pid, &d.terminal_pids(), me, &midna_proto::paths::daemon_unit());
    match place.and_then(|()| if peer.alive() { Ok(()) } else { Err("it exited") }) {
        Ok(()) => true,
        Err(why) => {
            // It's midna's app, so its person will wonder. Said once per process.
            static SAID: AtomicI32 = AtomicI32::new(0);
            if SAID.swap(peer.pid, Ordering::Relaxed) != peer.pid {
                eprintln!("midnad[{}]: the app (pid {}) gets an agent's role: {why}", std::process::id(), peer.pid);
            }
            false
        }
    }
}

/// The process that connected, held: while `fd` is open and says it's alive, its pid is its own.
struct Peer {
    pid: i32,
    fd: OwnedFd,
}

impl Peer {
    fn hold(sock: RawFd) -> Result<Peer, &'static str> {
        let cred: libc::ucred = sockopt(sock, libc::SO_PEERCRED).map_err(|_| "no peer credentials")?;
        if cred.pid <= 0 || cred.uid != unsafe { libc::getuid() } {
            return Err("another user, or a process outside this pid namespace");
        }
        // Linux 6.5 has a pidfd of the very process that connected. Before that, open one for its
        // pid: that leaves the moment between connecting and this call for the pid to be reused.
        // No pidfd at all (before Linux 5.3): nobody is the owner.
        let fd = match sockopt::<libc::c_int>(sock, libc::SO_PEERPIDFD) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ENOPROTOOPT) => unsafe { libc::syscall(libc::SYS_pidfd_open, cred.pid, 0) as libc::c_int },
            Err(_) => -1,
        };
        if fd < 0 {
            return Err("its pid can't be held");
        }
        // SAFETY: the kernel just made this descriptor for us.
        Ok(Peer { pid: cred.pid, fd: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    /// Still running? A pidfd becomes readable when its process exits.
    fn alive(&self) -> bool {
        let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, 0) == 0 }
    }
}

fn sockopt<T: Copy>(sock: RawFd, name: libc::c_int) -> std::io::Result<T> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut len = std::mem::size_of::<T>() as libc::socklen_t;
    let r = unsafe { libc::getsockopt(sock, libc::SOL_SOCKET, name, v.as_mut_ptr().cast(), &mut len) };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if len as usize != std::mem::size_of::<T>() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    // SAFETY: the kernel filled all of it, and T is a plain C value.
    Ok(unsafe { v.assume_init() })
}

/// A process already found to run the signed app: the app opens many connections, and reading
/// all of it takes a while. The start time tells the process from a later one with its pid, the
/// rest from another program it became since.
#[derive(Clone, PartialEq)]
struct Seen {
    pid: i32,
    start: u64,
    file: (u64, u64, u64, i64, i64),
    key: [u8; 32],
}

/// Does `pid` run an executable signed with `key`?
fn signed(pid: i32, key: &[u8; 32]) -> bool {
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(vec![]);
    // Most callers aren't the app, and end here.
    let Some(image) = Image::open(pid) else { return false };
    let Some(start) = procs::stat(pid).map(|s| s.start) else { return false };
    let m = &image.meta;
    let this = Seen { pid, start, file: (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()), key: *key };
    // Held while it reads, so the connections an app opens at once wait for the first one's answer.
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&this) {
        return true;
    }
    let ok = image.verify(key);
    if ok {
        seen.push(this);
        if seen.len() > 16 {
            seen.remove(0);
        }
    }
    ok
}

/// An executable that ends in a signature.
struct Image {
    file: File,
    meta: std::fs::Metadata,
    sig: [u8; 64],
}

impl Image {
    /// The file `pid` runs. `/proc/<pid>/exe` opens that very file, even when its path now names
    /// another one, or nothing.
    fn open(pid: i32) -> Option<Image> {
        Image::of(File::open(format!("/proc/{pid}/exe")).ok()?)
    }

    fn of(file: File) -> Option<Image> {
        let meta = file.metadata().ok()?;
        let at = meta.len().checked_sub(TRAILER).filter(|_| meta.is_file())?;
        let mut end = [0u8; TRAILER as usize];
        file.read_exact_at(&mut end, at).ok()?;
        let (sig, magic) = end.split_at(64);
        (magic == MAGIC).then(|| Image { file, sig: sig.try_into().unwrap(), meta: meta.clone() })
    }

    fn verify(&self, key: &[u8; 32]) -> bool {
        let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(key) else { return false };
        let len = self.meta.len() - TRAILER;
        let mut sha = Sha256::new();
        let mut body = BufReader::with_capacity(1 << 18, &self.file).take(len);
        if !std::io::copy(&mut body, &mut sha).is_ok_and(|n| n == len) {
            return false;
        }
        let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
        key.verify_strict(app_message(&hex).as_bytes(), &ed25519_dalek::Signature::from_bytes(&self.sig)).is_ok()
    }
}

/// `Ok` when `pid` comes from none of `terminals` (session id, shell pid) nor from midnad itself
/// (`me`, None for a daemon inside another process: a test's), and isn't in midnad's service.
fn outside(pid: i32, terminals: &[(String, i32)], me: Option<i32>, unit: &str) -> Result<(), &'static str> {
    // A parent that exits while this reads leaves a gap; read again rather than refuse the app
    // because its launcher was just finishing.
    let line = (0..5).find_map(|_| lineage(pid)).ok_or("its ancestors can't be read")?;
    if line.iter().any(|p| terminals.iter().any(|(_, shell)| shell == p)) {
        return Err("it runs inside a terminal");
    }
    if me.is_some_and(|me| line.contains(&me)) {
        return Err("midnad or something in one of its terminals started it");
    }
    let session = match unsafe { libc::getsid(pid) } {
        s if s < 0 => return Err("its session can't be read"),
        s => s,
    };
    if terminals.iter().any(|&(_, shell)| shell == session) {
        return Err("it's in a terminal's session");
    }
    // What left a terminal of an earlier midnad (one that crashed) is nobody's child now, but
    // it's still in the service's control group. A midnad outside its service has none to compare.
    let group = |p: &str| std::fs::read_to_string(format!("/proc/{p}/cgroup")).map_err(|_| "its control group can't be read");
    if in_unit(&group("self")?, unit) && in_unit(&group(&pid.to_string())?, unit) {
        return Err("it's in midnad's own service");
    }
    Ok(())
}

/// Is a `/proc/<pid>/cgroup` in systemd unit `unit`, or in a group below it?
fn in_unit(cgroup: &str, unit: &str) -> bool {
    cgroup.lines().filter_map(|l| l.splitn(3, ':').nth(2)).any(|path| path.split('/').any(|part| part == unit))
}

/// `pid` and all its ancestors, nearest first, up to init (or the pid namespace's edge). None
/// when any of them can't be read: `peer::ancestry` ends there instead, which would hide a
/// terminal further up.
fn lineage(pid: i32) -> Option<Vec<i32>> {
    let mut line = vec![pid];
    let mut parent = procs::stat(pid)?.ppid;
    while parent > 1 {
        // Nobody's app is this deep; an endless chain isn't worth following.
        if line.len() >= 256 || line.contains(&parent) {
            return None;
        }
        let up = procs::stat(parent)?.ppid;
        // Still its parent, so what was just read is the parent's and not a later process's.
        if procs::stat(*line.last()?)?.ppid != parent {
            return None;
        }
        line.push(parent);
        parent = up;
    }
    if parent == 1 {
        line.push(1);
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    const UNIT: &str = "com.mrgnhnt.midna.daemon.service";

    fn key() -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&[7; 32])
    }

    fn sign(body: &[u8]) -> Vec<u8> {
        use ed25519_dalek::Signer;
        let hex: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        [body, &key().sign(app_message(&hex).as_bytes()).to_bytes(), MAGIC].concat()
    }

    fn verifies(bytes: &[u8], key: &[u8; 32]) -> bool {
        static N: AtomicI32 = AtomicI32::new(0);
        let p = std::env::temp_dir().join(format!("midna-image-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&p, bytes).unwrap();
        let ok = Image::of(File::open(&p).unwrap()).is_some_and(|i| i.verify(key));
        std::fs::remove_file(&p).unwrap();
        ok
    }

    #[test]
    fn only_the_signed_bytes_are_the_app() {
        let pk = key().verifying_key().to_bytes();
        let app = sign(b"an app");
        assert!(verifies(&app, &pk));
        assert!(!verifies(&app, &ed25519_dalek::SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes()), "another key");
        assert!(!verifies(b"an app", &pk), "not signed");
        assert!(!verifies(b"", &pk), "too short");
        assert!(!verifies(&app[app.len() - TRAILER as usize..], &pk), "a signature with no app");
        // The app's signature on something else.
        assert!(!verifies(&[b"an agent", &app[b"an app".len()..]].concat(), &pk));
        assert!(!verifies(&[app.as_slice(), b"\n"].concat(), &pk), "something after the signature");
    }

    /// What `midna-release sign-app` writes (its own test signs the same bytes with the same key).
    #[test]
    fn the_release_tools_signature_verifies() {
        let pk = parse_key("6kpsY+KcUgq+9VB7Ey7F+ZVHdq6+vnuSQh7qaRRG0iw=").unwrap();
        assert_eq!(pk, key().verifying_key().to_bytes());
        assert!(verifies(include_bytes!("../tests/fixtures/signed-app.bin"), &pk));
    }

    #[test]
    fn lineage_goes_all_the_way_up() {
        let me = std::process::id() as i32;
        let line = (0..5).find_map(|_| lineage(me)).expect("readable");
        assert_eq!(line[0], me);
        assert!(line.len() >= 2, "{line:?}");
        assert_eq!(lineage(i32::MAX), None, "a process that isn't there");
    }

    #[test]
    fn a_process_from_a_terminal_or_midnad_is_not_outside() {
        let me = std::process::id() as i32;
        let mut child = Command::new("sleep").arg("30").stdin(Stdio::null()).spawn().unwrap();
        let pid = child.id() as i32;
        let of = |t: &[(String, i32)], me| outside(pid, t, me, UNIT);
        assert_eq!(of(&[], None), Ok(()));
        assert_eq!(of(&[("a".into(), 999_999)], None), Ok(()));
        assert!(of(&[("a".into(), me)], None).unwrap_err().contains("inside a terminal"));
        assert!(of(&[], Some(me)).unwrap_err().contains("midnad"));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(outside(pid, &[], None, UNIT).unwrap_err().contains("ancestors"), "a process that's gone");
    }

    #[test]
    fn midnads_service_is_told_from_other_units() {
        let base = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/";
        assert!(in_unit(&format!("{base}{UNIT}\n"), UNIT));
        assert!(in_unit(&format!("{base}{UNIT}/below\n"), UNIT));
        assert!(!in_unit(&format!("{base}app-gnome-midna-4242.scope\n"), UNIT));
        assert!(!in_unit(&format!("{base}not-{UNIT}\n"), UNIT));
    }

    #[test]
    fn the_peer_is_held_and_seen_to_exit() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let p = Peer::hold(a.as_raw_fd()).ok().expect("this process");
        assert_eq!(p.pid, std::process::id() as i32);
        assert!(p.alive());
        let mut child = Command::new("true").spawn().unwrap();
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0) } as i32;
        assert!(fd >= 0);
        child.wait().unwrap();
        assert!(!Peer { pid: child.id() as i32, fd: unsafe { OwnedFd::from_raw_fd(fd) } }.alive());
    }
}
