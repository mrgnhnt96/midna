//! The process table on Linux, from `/proc`.
use super::Bsd;
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::sync::OnceLock;

/// What midna reads of `/proc/<pid>/stat`.
pub(crate) struct Stat {
    pub comm: String,
    pub state: char,
    pub ppid: i32,
    pub pgid: i32,
    /// User + system CPU time, in clock ticks.
    pub cpu: u64,
    /// When it started, in clock ticks since boot.
    pub start: u64,
}

impl Stat {
    /// When it started: unix seconds and microseconds.
    pub fn started(&self) -> (i64, i32) {
        let hz = ticks_per_sec();
        (boot_unix() + (self.start / hz) as i64, (self.start % hz * 1_000_000 / hz) as i32)
    }
}

pub(crate) fn stat(pid: i32) -> Option<Stat> {
    parse_stat(&String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/stat")).ok()?))
}

/// `pid (comm) state ppid pgrp …`. The name can hold spaces and parentheses, so the fields are
/// counted from the last `)`.
fn parse_stat(s: &str) -> Option<Stat> {
    let (head, rest) = s.rsplit_once(')')?;
    let comm = head.split_once('(')?.1.to_string();
    let f: Vec<&str> = rest.split_whitespace().collect();
    let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
    Some(Stat {
        comm,
        state: f.first()?.chars().next()?,
        ppid: num(1)? as i32,
        pgid: f.get(2)?.parse().ok()?,
        cpu: num(11)? + num(12)?,
        start: num(19)?,
    })
}

fn ticks_per_sec() -> u64 {
    static HZ: OnceLock<u64> = OnceLock::new();
    *HZ.get_or_init(|| u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|&n| n > 0).unwrap_or(100))
}

/// When the system booted (unix seconds). Read once: the kernel works it out from the clock each
/// time, so it moves by a second now and then, and a process's start with it.
fn boot_unix() -> i64 {
    static BOOT: OnceLock<i64> = OnceLock::new();
    *BOOT.get_or_init(|| {
        let s = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok()).unwrap_or(0)
    })
}

pub fn all_pids() -> Vec<i32> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return vec![] };
    dir.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// A process's working directory.
pub fn cwd(pid: i32) -> Option<String> {
    let p = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?.to_string_lossy().into_owned();
    p.starts_with('/').then_some(p)
}

/// Every process of this user, with its [`Bsd`] info.
pub(super) fn all_bsd() -> Vec<(i32, Bsd)> {
    let me = unsafe { libc::getuid() };
    all_pids().into_iter().filter(|p| std::fs::metadata(format!("/proc/{p}")).is_ok_and(|m| m.uid() == me)).filter_map(|p| bsd_info(p).map(|b| (p, b))).collect()
}

pub(super) fn bsd_info(pid: i32) -> Option<Bsd> {
    let s = stat(pid)?;
    Some(Bsd { ppid: s.ppid, pgid: s.pgid, start: s.started().0, name: full_name(pid, &s.comm) })
}

/// The kernel keeps 15 characters of a name, and Node calls its main thread `MainThread`: take
/// the executable's name instead when it says more.
fn full_name(pid: i32, comm: &str) -> String {
    let cut = comm.len() >= 15;
    if !cut && !comm.ends_with("MainThread") {
        return comm.to_string();
    }
    let base = |p: &str| p.rsplit('/').next().unwrap_or("").to_string();
    let exe = exe_path(pid).map(|p| base(&p));
    let argv0 = argv(pid).and_then(|a| a.first().map(|p| base(p)));
    let fits = |n: &String| !n.is_empty() && (!cut || n.starts_with(comm));
    exe.into_iter().chain(argv0).find(fits).unwrap_or_else(|| comm.to_string())
}

/// The executable `pid` runs. One replaced on disk since it started still has its old path.
pub fn exe_path(pid: i32) -> Option<String> {
    let p = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?.to_string_lossy().into_owned();
    Some(p.strip_suffix(" (deleted)").map(str::to_string).unwrap_or(p))
}

fn argv(pid: i32) -> Option<Vec<String>> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let raw = raw.strip_suffix(&[0]).unwrap_or(&raw);
    (!raw.is_empty()).then(|| raw.split(|&b| b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect())
}

/// Full argv joined by spaces, or None when there is none to read (a kernel thread, a zombie).
pub fn command_line(pid: i32) -> Option<String> {
    argv(pid).map(|a| a.join(" "))
}

/// CPU time a process has used (user + system), in nanoseconds.
pub fn cpu_ns(pid: i32) -> Option<u64> {
    stat(pid).map(|s| s.cpu.saturating_mul(1_000_000_000 / ticks_per_sec()))
}

/// The memory a process holds that nothing else could give back: its own pages in RAM, and those
/// in swap. Files it has mapped are left out, as they are on macOS.
pub fn footprint(pid: i32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    kib(&s, "RssAnon:").map(|rss| rss + kib(&s, "VmSwap:").unwrap_or(0))
}

/// A `Name:   123 kB` line of `/proc/<pid>/status` or `/proc/meminfo`, in bytes.
pub(crate) fn kib(s: &str, name: &str) -> Option<u64> {
    s.lines().find_map(|l| l.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok()).map(|k| k * 1024)
}

/// Put `pid` into the background (half the cores, and the disk only when nothing else wants it)
/// or take it back out. Unlike a nice value or `SCHED_IDLE`, a user can undo both. Children
/// started later inherit it; ones already running don't.
pub fn set_background(pid: i32, on: bool) -> bool {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return false };
    let (all, half) = core_sets();
    let mut ok = true;
    for tid in tasks.flatten().filter_map(|t| t.file_name().to_str()?.parse::<i32>().ok()) {
        ok &= set_idle_io(tid, on);
        // A process that chose its own cores keeps them.
        let (from, to) = if on { (all, half) } else { (half, all) };
        if cores_of(tid).is_some_and(|c| unsafe { libc::CPU_EQUAL(&c, from) }) {
            ok &= unsafe { libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), to) } == 0;
        }
    }
    ok
}

fn cores_of(tid: i32) -> Option<libc::cpu_set_t> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    (unsafe { libc::sched_getaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &mut set) } == 0).then_some(set)
}

/// The cores midnad may use, and the later half of them (all of them when there is only one).
fn core_sets() -> &'static (libc::cpu_set_t, libc::cpu_set_t) {
    static SETS: OnceLock<(libc::cpu_set_t, libc::cpu_set_t)> = OnceLock::new();
    SETS.get_or_init(|| {
        let all = cores_of(0).unwrap_or_else(|| unsafe { std::mem::zeroed() });
        let cores: Vec<usize> = (0..libc::CPU_SETSIZE as usize).filter(|&c| unsafe { libc::CPU_ISSET(c, &all) }).collect();
        let mut half: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        cores[cores.len() / 2..].iter().for_each(|&c| unsafe { libc::CPU_SET(c, &mut half) });
        (all, half)
    })
}

/// The idle I/O class, or none (the kernel goes by the nice value again).
fn set_idle_io(tid: i32, on: bool) -> bool {
    const IOPRIO_WHO_PROCESS: libc::c_int = 1;
    const IOPRIO_CLASS_IDLE: libc::c_int = 3 << 13;
    unsafe { libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, tid, if on { IOPRIO_CLASS_IDLE } else { 0 }) == 0 }
}

/// Pids of this user's with a TCP socket listening on `port`, any address.
pub fn listening_pids(port: u16) -> Vec<i32> {
    let inodes: HashSet<u64> = listeners().into_iter().filter(|(_, p)| *p == port).map(|(i, _)| i).collect();
    if inodes.is_empty() {
        return vec![];
    }
    let mut pids: Vec<i32> = all_pids().into_iter().filter(|&p| sockets(p).iter().any(|i| inodes.contains(i))).collect();
    pids.sort_unstable();
    pids
}

/// The TCP ports each of `pids` listens on, any address.
pub fn listening_ports(pids: &[i32]) -> HashMap<i32, Vec<u16>> {
    if pids.is_empty() {
        return HashMap::new();
    }
    let ports = listeners();
    let mut out = HashMap::new();
    for &pid in pids {
        let mut mine: Vec<u16> = sockets(pid).iter().filter_map(|i| ports.get(i).copied()).collect();
        mine.sort_unstable();
        mine.dedup();
        if !mine.is_empty() {
            out.insert(pid, mine);
        }
    }
    out
}

/// Every listening TCP socket: its inode and port.
fn listeners() -> HashMap<u64, u16> {
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|s| parse_listeners(&s)).collect()
}

/// `/proc/net/tcp`: `sl local_address rem_address st … uid timeout inode`, with the port in hex
/// after the address and state `0A` for listening.
fn parse_listeners(s: &str) -> Vec<(u64, u16)> {
    s.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let port = u16::from_str_radix(f.get(1)?.rsplit(':').next()?, 16).ok()?;
            (*f.get(3)? == "0A").then_some((f.get(9)?.parse().ok()?, port))
        })
        .collect()
}

/// The inodes of the sockets `pid` has open (none for another user's process).
fn sockets(pid: i32) -> Vec<u64> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { return vec![] };
    dir.flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_lines_with_odd_names() {
        let s = parse_stat("412 (a) b (c) S 7 410 410 34816 412 4194304 1 2 3 4 150 50 0 0 20 0 1 0 98765 1 2 3").unwrap();
        assert_eq!((s.comm.as_str(), s.state, s.ppid, s.pgid, s.cpu, s.start), ("a) b (c", 'S', 7, 410, 200, 98765));
        assert!(parse_stat("412 (cut").is_none());
    }

    #[test]
    fn listening_sockets_only() {
        let t = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   \
                 0: 0100007F:1435 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5501 1 0 100 0 0 10 0\n   \
                 1: 0100007F:1436 0100007F:1435 01 00000000:00000000 00:00000000 00000000  1000        0 5502 1 0 100 0 0 10 0\n";
        assert_eq!(parse_listeners(t), vec![(5501, 0x1435)]);
    }

    #[test]
    fn long_names_are_whole() {
        let dir = std::env::temp_dir().join(format!("midna-procs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("a-name-longer-than-fifteen");
        std::fs::copy("/bin/sleep", &exe).unwrap();
        let mut c = std::process::Command::new(&exe).arg("5").spawn().unwrap();
        let name = crate::procs::name(c.id() as i32);
        let _ = c.kill();
        let _ = c.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(name.as_deref(), Some("a-name-longer-than-fifteen"));
    }

    #[test]
    fn background_goes_on_and_comes_back_off() {
        let mut c = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        let pid = c.id() as i32;
        let io = || unsafe { libc::syscall(libc::SYS_ioprio_get, 1, pid) } >> 13;
        let cores = || (0..libc::CPU_SETSIZE as usize).filter(|&i| unsafe { libc::CPU_ISSET(i, &cores_of(pid).unwrap()) }).count();
        let before = cores();
        assert!(set_background(pid, true));
        assert_eq!((io(), cores()), (3, before.div_ceil(2)));
        assert!(set_background(pid, false));
        assert_ne!(io(), 3);
        assert_eq!(cores(), before);
        let _ = c.kill();
        let _ = c.wait();
    }
}
