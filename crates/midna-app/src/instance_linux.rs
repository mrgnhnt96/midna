//! Linux: one app per MIDNA_HOME, and asking it to quit (the API of `instance.rs`, Windows').
//!
//! The app listens on an abstract Unix socket named after its user and MIDNA_HOME, so there's no
//! file to be left behind: the name goes with the process, however it ends. A launch that finds
//! the name taken asks the app holding it to come to the front ("show"), or to open the folder it
//! was started with ("open", a line break and the path), and exits ([`claim`]). `midna-app --quit`
//! asks it to quit ("quit").
//!
//! Every user on the machine shares the abstract names, so each end checks that the other is the
//! same user: another one's socket never stops midna from starting, nor quits it.
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::Mutex;
use std::time::Duration;

const SHOW: &str = "show";
const QUIT: &str = "quit";
const OPEN: &str = "open\n";
/// The longest request read: a path is at most 4096 bytes.
const MAX: u64 = 8192;
/// How long either end waits for the other.
const TIMEOUT: Duration = Duration::from_secs(2);

/// What `--quit` calls, once the app is far enough along to quit; and whether it asked before that.
struct OnQuit {
    call: Option<Box<dyn FnOnce() + Send>>,
    asked: bool,
}

static ON_QUIT: Mutex<OnQuit> = Mutex::new(OnQuit { call: None, asked: false });

fn name() -> String {
    // SAFETY: a plain query.
    let uid = unsafe { libc::geteuid() };
    format!("midna-app-{uid}-{:016x}", fnv(&midna_proto::paths::midna_home().to_string_lossy()))
}

/// FNV-1a: stable across builds, unlike std's hasher.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Is the other end of `s` run by this user?
fn same_user(s: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are ours, and `len` is `cred`'s size.
    let ok = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) } == 0;
    // SAFETY: a plain query.
    ok && cred.uid == unsafe { libc::geteuid() }
}

/// Ask the app listening on `name` for `what`. False when there's none, or it's another user's.
fn ask(name: &str, what: &str) -> std::io::Result<bool> {
    let mut s = match UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => return Ok(false),
        Err(e) => return Err(e),
    };
    if !same_user(&s) {
        return Ok(false);
    }
    s.set_write_timeout(Some(TIMEOUT))?;
    s.set_read_timeout(Some(TIMEOUT))?;
    s.write_all(what.as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    // Wait until it has it (it closes its end): this process may exit next.
    let _ = s.read(&mut [0u8; 1]);
    Ok(true)
}

/// Call `f` with each thing this user's other processes ask for, on a thread of its own.
fn serve(listener: UnixListener, mut f: impl FnMut(&str) + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("midna-instance".into())
        .spawn(move || {
            for s in listener.incoming() {
                let Ok(s) = s else {
                    // Out of file descriptors, say: don't spin.
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                };
                if !same_user(&s) || s.set_read_timeout(Some(TIMEOUT)).is_err() {
                    continue;
                }
                let mut what = String::new();
                if (&s).take(MAX).read_to_string(&mut what).is_ok() {
                    f(&what);
                }
            }
        })
        .map(drop)
}

/// Be this home's one app: true, and `handed` is called (on another thread) whenever another
/// launch hands over to this one, with the folder it was asked to open. False when another copy
/// already runs: it has been asked to open `folder`, or to come to the front, and this one should
/// exit. A socket that can't be made doesn't stop the launch.
pub fn claim(folder: Option<&str>, mut handed: impl FnMut(Option<String>) + Send + 'static) -> bool {
    let name = name();
    let made = SocketAddr::from_abstract_name(&name).and_then(|a| UnixListener::bind_addr(&a));
    let served = match made {
        Ok(l) => serve(l, move |what| match what {
            SHOW => handed(None),
            QUIT => quit_asked(),
            _ => {
                if let Some(folder) = what.strip_prefix(OPEN) {
                    handed(Some(folder.to_string()));
                }
            }
        }),
        Err(e) if e.kind() == ErrorKind::AddrInUse => match ask(&name, &folder.map_or(SHOW.into(), |f| format!("{OPEN}{f}"))) {
            Ok(shown) => return !shown,
            Err(e) => Err(e),
        },
        Err(e) => Err(e),
    };
    if let Err(e) = served {
        eprintln!("midna-app: one app per home: {e}");
    }
    true
}

fn quit_asked() {
    let mut q = ON_QUIT.lock().unwrap();
    q.asked = true;
    if let Some(call) = q.call.take() {
        drop(q);
        call();
    }
}

/// Call `quit` (on another thread) when `--quit` asks this app to.
pub fn on_quit_request(quit: impl FnOnce() + Send + 'static) {
    let mut q = ON_QUIT.lock().unwrap();
    if q.asked {
        drop(q);
        quit();
    } else {
        q.call = Some(Box::new(quit));
    }
}

/// Is an app using this home still running?
pub fn running() -> bool {
    listening(&name())
}

fn listening(name: &str) -> bool {
    SocketAddr::from_abstract_name(name).and_then(|a| UnixStream::connect_addr(&a)).is_ok_and(|s| same_user(&s))
}

/// Ask the app using this home to quit. False when none is running.
pub fn ask_to_quit() -> bool {
    ask(&name(), QUIT).unwrap_or_else(|e| {
        eprintln!("midna-app: couldn't ask it to quit: {e}");
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_to_take_the_name_hears_what_the_next_one_asks() {
        let name = format!("midna-app-test-{}", std::process::id());
        assert!(!ask(&name, SHOW).unwrap() && !listening(&name), "nothing listens yet");
        let addr = SocketAddr::from_abstract_name(&name).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        serve(UnixListener::bind_addr(&addr).unwrap(), move |what| {
            let _ = tx.send(what.to_string());
        })
        .unwrap();
        assert_eq!(UnixListener::bind_addr(&addr).unwrap_err().kind(), ErrorKind::AddrInUse);
        let folder = format!("{OPEN}/{}", "long ".repeat(800));
        for what in [SHOW, SHOW, &folder, QUIT] {
            assert!(ask(&name, what).unwrap());
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), what);
        }
        assert!(listening(&name));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "", "looking asks for nothing");
    }

    #[test]
    fn a_home_hashes_the_same_in_every_build() {
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
