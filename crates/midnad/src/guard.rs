//! Keeps the Mac usable when agents get carried away (see midna_proto::system).
//!
//! Every TICK: read the kernel's CPU tick counters (the Mac's CPU in use), sample CPU time for
//! every process (under a terminal, or grouped by the app it runs from), and
//! - after `guard.overload_secs` CPU busy, emit `system.overloaded` with the heaviest terminals
//!   and other apps (the app says which it is and offers Pause), and `system.calm` once it drops;
//! - stop background poll loops under agent terminals older than `guard.loop_max_hours`
//!   (`until ! pgrep -f X; do sleep 5; done` never ends when two agents wait on each other);
//! - while held (CPU busy because of midna's terminals, `system::midna_is_the_cause`), put what
//!   the heaviest agent terminals started into macOS's background mode
//!   (`guard.background_agents`), and take it back out once that's over. The agent process
//!   itself (known from the hooks it runs) and the shell above it stay as they are, so new
//!   commands start at normal priority and are caught on the next tick.
//!
//! `hold` is the other half: `policy.request` asks it before an agent's tool call, and it denies
//! new subagents past `guard.max_subagents`, and new subagents and heavy commands while held
//! (`guard.busy_gate`). When the human tells the agent to go ahead anyway, it runs
//! `midna system run-anyway` (`system.run_anyway`): the gate lets that terminal through until the
//! human's next prompt.
//!
//! `hold` also hands out build slots: at most `guard.build_slots` heavy commands
//! (`system::heavy_program`, plus the human's own `guard.heavy_commands`) run at once across
//! every terminal. Another one waits in line inside its PreToolUse hook and goes once a
//! slot frees, in the order they asked. A hook can't show anything until it returns, so the wait
//! comes back every SLOT_WAIT with the command's place in line and who holds the slots, and the
//! agent runs it again to keep its place (or does other work first). A slot frees once the
//! command's PostToolUse came (`after_tool`) and none of the build's processes run anymore, so a
//! build sent to the background holds it until it ends; a build that sits idle (a server from
//! `cargo run`) gives it up.
//!
//! `session.pause` stops (SIGSTOP) a terminal's whole process tree, agent included, and
//! `session.resume` continues it; `session.stop_processes` ends what a terminal started
//! (SIGTERM, SIGKILL after 3s) while its shell or agent keeps running. A pause is kept on the
//! terminal (`Session.paused`, so it outlives a daemon upgrade) and dropped once the terminal
//! runs a new process (a restart).
//!
//! Memory (#106): every TICK also reads macOS's memory pressure, compressor and swap, and each
//! terminal's memory footprint. Pressure at or above `system.busy_memory` holds new heavy work
//! back in `hold` (whoever uses the memory: there is nothing else to free it) and raises a
//! needs-you naming the terminals using the most, closed once the pressure has dropped for
//! CALM_TICKS. Local model runs (`system::model_program`) are heavy work too, and hold a model
//! slot (`guard.model_slots`) in their own line, which an idle-looking run keeps: a model on the
//! GPU uses next to no CPU.
//!
//! Orphans: every TICK also notes each process under a tab (not the tab's own process), with
//! its start time, the tab and who opened it (`Session.opened_by`). One that is later alive
//! outside every tab (its tab closed, or it left the tree for launchd: `nohup`, `disown`,
//! `setsid` dev servers holding their ports) is an orphan. When no human opened its tab, it is
//! stopped (SIGTERM, then SIGKILL) after `ORPHAN_GRACE_SECS`; a human's tab's (or one opened
//! before midna recorded who did) are only reported. Only what midnad saw under its own tabs
//! counts, so whatever escaped before it started is never touched. `procs.orphans` lists them.
//!
//! Dev: `MIDNA_DEBUG_LOAD=<load1>` reports that load average instead of the real one,
//! `MIDNA_DEBUG_CPU=<cpu>[:<midna>]` that CPU in use (and midna's terminals' share of it), and
//! `MIDNA_DEBUG_MEMORY=<normal|warning|critical>[:<MB>]` that memory pressure (and that much
//! memory available). `MIDNA_ORPHAN_GRACE_SECS=<secs>` changes the orphans' grace period.
use crate::daemon::Daemon;
use crate::policy::glob_match;
use crate::procs;
use midna_proto::system::{self as sys, BuildSlot, DaemonUsage, HeavyTerminal, MemoryPressure, MemoryTerminal, OrphanProcess, OrphanReason, OtherProcess, Paused, SystemLoad};
use midna_proto::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_secs(10);
/// The load counts as calm again below this share of `system.busy_load` (no flapping).
const CALM_SHARE: f64 = 0.8;
const KILL_GRACE: Duration = Duration::from_secs(3);
/// Terminals and other apps listed in `system.overloaded` / `system.load`.
const TOP: usize = 5;
/// An agent terminal using at least this much CPU (percent of one core) while the Mac is busy
/// goes into background mode.
const BACKGROUND_FROM: u32 = 100;
/// Ticks in a row the memory pressure must stay under `system.busy_memory` before it counts as
/// calm again (pressure flips between levels often).
const CALM_TICKS: u8 = 3;
/// Shells and launchers between an agent and the hook command it runs.
const LAUNCHERS: [&str; 7] = ["sh", "bash", "zsh", "dash", "fish", "env", "midna"];

#[derive(Default)]
pub struct Runtime(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    busy_since: Option<Instant>,
    /// `system.overloaded` went out for this busy spell.
    alerted: bool,
    /// (cpu_ns, process start) per pid at the last sample, and when it was taken.
    last: HashMap<i32, (u64, i64)>,
    last_at: Option<Instant>,
    top: Vec<HeavyTerminal>,
    /// The kernel's CPU tick counters at the last sample (user, system, idle, nice).
    ticks: Option<[u32; 4]>,
    /// Over the last sample, percent of all cores: the Mac's CPU in use, what midna's terminals
    /// used, and what nothing listed accounts for (macOS and other users' processes).
    cpu: f64,
    midna: f64,
    system: f64,
    others: Vec<OtherProcess>,
    /// Agent terminals whose processes are in background mode.
    backgrounded: HashSet<Id>,
    /// Each agent terminal's agent process (pid, start), from the hooks it runs.
    agents: HashMap<Id, (i32, i64)>,
    /// Background mode was cleared from every agent terminal once since midnad started (a
    /// restart forgets which terminals it put there).
    swept: bool,
    /// Heavy commands holding a build slot, and the ones waiting for one in line order.
    builds: Vec<Build>,
    line: Vec<Waiter>,
    tickets: u64,
    /// macOS's memory at the last sample, and the terminals using the most.
    memory: Memory,
    memory_top: Vec<MemoryTerminal>,
    /// The memory pressure reached `system.busy_memory`: the needs-you raised for this spell,
    /// and ticks in a row it has been under it since.
    memory_spell: Option<Option<Id>>,
    memory_calm: u8,
    /// midnad's own CPU over the last sample (percent of one core) and memory footprint.
    daemon_cpu: f64,
    daemon_memory: u64,
    /// Every live process seen under a tab since midnad started (not the tabs' own processes),
    /// by pid.
    seen: HashMap<i32, Seen>,
}

/// A process seen under a tab, kept to notice when it escapes.
#[derive(Clone, Debug)]
struct Seen {
    /// Unix seconds, to tell it from a later process reusing the pid.
    start: i64,
    name: String,
    session: Id,
    tab: String,
    opened_by: Option<Actor>,
    /// Found alive outside its tab: when (unix seconds) and why.
    orphaned: Option<(i64, OrphanReason)>,
}

/// A live tab as the orphan watch sees it.
struct Tab {
    id: Id,
    name: String,
    root: i32,
    opened_by: Option<Actor>,
}

#[derive(Clone, Copy, Default)]
struct Memory {
    pressure: MemoryPressure,
    total: u64,
    compressed: u64,
    swap: u64,
    available: u64,
}

/// A heavy command holding a build slot.
struct Build {
    session: Id,
    command: String,
    /// The program it runs (`cargo`), to find its processes by.
    program: String,
    /// Unix seconds and the instant it got the slot.
    started: i64,
    at: Instant,
    /// Its PostToolUse came: it returned (or went to the background).
    returned: bool,
    /// Ticks in a row its processes ran but used next to no CPU.
    idle: u8,
    /// A local model run holding a model slot (`guard.model_slots`).
    model: bool,
    /// One of the human's own heavy commands (`guard.heavy_commands`), often a script: its
    /// processes are what started with it, whatever they're named.
    listed: bool,
}

/// A heavy command waiting in line for a build slot.
struct Waiter {
    ticket: u64,
    session: Id,
    command: String,
    at: Instant,
    /// It waited SLOT_WAIT and the agent was told to retry: it keeps its place until PARKED.
    parked: Option<Instant>,
    /// In the model runs' line, not the builds'.
    model: bool,
}

fn log(msg: &str) {
    eprintln!("midnad[{}]: {msg}", std::process::id());
}

impl Runtime {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn start(d: &Arc<Daemon>) {
    let w = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("guard".into()).spawn(move || {
        loop {
            let Some(d) = w.upgrade() else { return };
            if d.shutting_down.load(Ordering::Relaxed) {
                return;
            }
            tick(&d);
            drop(d);
            std::thread::sleep(TICK);
        }
    });
}

// ------------------------------------------------------------------ load

/// (load1, load5, load15).
pub fn loadavg() -> (f64, f64, f64) {
    if let Some(l) = std::env::var("MIDNA_DEBUG_LOAD").ok().and_then(|v| v.trim().parse::<f64>().ok()) {
        return (l, l, l);
    }
    os_loadavg()
}

#[cfg(unix)]
fn os_loadavg() -> (f64, f64, f64) {
    let mut a = [0f64; 3];
    let n = unsafe { libc::getloadavg(a.as_mut_ptr(), 3) };
    if n < 3 { (0., 0., 0.) } else { (a[0], a[1], a[2]) }
}

/// Windows has no load average. This one is the busy share of every core (from the kernel's
/// CPU time counters) times the core count, averaged over 1, 5 and 15 minutes the way Unix
/// decays its run queue, sampled whenever it is asked (the guard asks every few seconds).
#[cfg(windows)]
fn os_loadavg() -> (f64, f64, f64) {
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<(Instant, [u32; 4], [f64; 3])>> = Mutex::new(None);
    let Some(now_ticks) = cpu_ticks() else { return (0., 0., 0.) };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let avg = match *last {
        None => [0.; 3],
        Some((at, _, avg)) if now.duration_since(at).as_secs_f64() < 1. => return (avg[0], avg[1], avg[2]),
        Some((at, before, mut avg)) => {
            let dt = now.duration_since(at).as_secs_f64();
            let running = busy_share(before, now_ticks) / 100. * cpus() as f64;
            for (a, window) in avg.iter_mut().zip([60., 300., 900.]) {
                let keep = (-dt / window).exp();
                *a = *a * keep + running * (1. - keep);
            }
            avg
        }
    };
    *last = Some((now, now_ticks, avg));
    (avg[0], avg[1], avg[2])
}

pub fn cpus() -> u32 {
    std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1)
}

/// Index of the idle counter in [`cpu_ticks`].
#[cfg(target_os = "macos")]
const CPU_IDLE: usize = libc::CPU_STATE_IDLE as usize;
#[cfg(not(target_os = "macos"))]
const CPU_IDLE: usize = 2;

/// Windows: user, kernel minus idle, idle, 0, in milliseconds summed over every core (wrapping
/// like the Mach counters).
#[cfg(windows)]
fn cpu_ticks() -> Option<[u32; 4]> {
    use windows_sys::Win32::Foundation::FILETIME;
    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (z, z, z);
    if unsafe { windows_sys::Win32::System::Threading::GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ms = |f: FILETIME| ((((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) / 10_000) as u32;
    let (idle, kernel, user) = (ms(idle), ms(kernel), ms(user));
    Some([user, kernel.wrapping_sub(idle), idle, 0])
}

/// Linux: user, system (with interrupts and time a hypervisor took), idle (waiting for the disk
/// included), nice, in clock ticks summed over every core.
#[cfg(target_os = "linux")]
fn cpu_ticks() -> Option<[u32; 4]> {
    cpu_ticks_of(&std::fs::read_to_string("/proc/stat").ok()?)
}

/// The `cpu` line of `/proc/stat`: user nice system idle iowait irq softirq steal (guest time is
/// already in user and nice).
#[cfg(target_os = "linux")]
fn cpu_ticks_of(stat: &str) -> Option<[u32; 4]> {
    let v: Vec<u64> = stat.lines().find_map(|l| l.strip_prefix("cpu "))?.split_whitespace().map_while(|n| n.parse().ok()).collect();
    let at = |i: usize| v.get(i).copied().unwrap_or(0);
    (v.len() >= 4).then(|| [at(0), at(2) + at(5) + at(6) + at(7), at(3) + at(4), at(1)].map(|n| n as u32))
}

/// The kernel's CPU tick counters summed over every core: user, system, idle, nice.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc's mach calls (the mach2 crate isn't worth adding for them)
fn cpu_ticks() -> Option<[u32; 4]> {
    // mach_host_self hands out a send right each call: take one and keep it.
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut info: libc::host_cpu_load_info = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::host_cpu_load_info>() / std::mem::size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
    let kr = unsafe { libc::host_statistics(host, libc::HOST_CPU_LOAD_INFO, &mut info as *mut _ as libc::host_info_t, &mut count) };
    (kr == libc::KERN_SUCCESS).then_some(info.cpu_ticks)
}

/// Percent of the ticks between two samples that weren't idle (the counters wrap).
fn busy_share(before: [u32; 4], now: [u32; 4]) -> f64 {
    let d: Vec<u64> = (0..4).map(|i| now[i].wrapping_sub(before[i]) as u64).collect();
    let total: u64 = d.iter().sum();
    if total == 0 {
        return 0.;
    }
    (total - d[CPU_IDLE]) as f64 / total as f64 * 100.
}

/// Windows: memory load (percent of physical memory in use) as the pressure (normal under
/// 85%, warning under 95%), and page file in use beyond physical memory as swap. Windows
/// doesn't report what its memory compression holds.
#[cfg(windows)]
fn memory_now() -> Memory {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return Memory { pressure: MemoryPressure::Normal, total: 0, compressed: 0, swap: 0, available: 0 };
    }
    let level = match m.dwMemoryLoad {
        0..85 => 1,
        85..95 => 2,
        _ => 4,
    };
    let committed = m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile);
    let resident = m.ullTotalPhys.saturating_sub(m.ullAvailPhys);
    Memory { pressure: MemoryPressure::from_level(level), total: m.ullTotalPhys, compressed: 0, swap: committed.saturating_sub(resident), available: m.ullAvailPhys }
}

/// Linux: the share of memory programs can't get (all but `MemAvailable`) as the pressure, at
/// Windows' levels, swap in use, and what zswap holds compressed.
#[cfg(target_os = "linux")]
fn memory_now() -> Memory {
    memory_of(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
}

#[cfg(target_os = "linux")]
fn memory_of(meminfo: &str) -> Memory {
    let get = |name| procs::kib(meminfo, name);
    let total = get("MemTotal:").unwrap_or(0);
    let available = get("MemAvailable:").unwrap_or(total);
    let level = match (total.saturating_sub(available) * 100).checked_div(total).unwrap_or(0) {
        0..85 => 1,
        85..95 => 2,
        _ => 4,
    };
    let swap = get("SwapTotal:").unwrap_or(0).saturating_sub(get("SwapFree:").unwrap_or(0));
    Memory { pressure: MemoryPressure::from_level(level), total, compressed: get("Zswap:").unwrap_or(0), swap, available }
}

/// A sysctl by name, as `T` (an int, a struct).
#[cfg(target_os = "macos")]
fn sysctl<T: Copy>(name: &str) -> Option<T> {
    let name = std::ffi::CString::new(name).ok()?;
    let mut v: T = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<T>();
    let r = unsafe { libc::sysctlbyname(name.as_ptr(), &mut v as *mut T as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) };
    (r == 0 && size == std::mem::size_of::<T>()).then_some(v)
}

/// macOS's memory pressure, physical memory, what the compressor holds and swap in use.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc's mach calls (the mach2 crate isn't worth adding for them)
fn memory_now() -> Memory {
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let kr = unsafe { libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut vm as *mut _ as libc::host_info64_t, &mut count) };
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
    let total = sysctl::<u64>("hw.memsize").unwrap_or(0);
    let ok = kr == libc::KERN_SUCCESS;
    Memory {
        pressure: MemoryPressure::from_level(sysctl::<i32>("kern.memorystatus_vm_pressure_level").unwrap_or(1)),
        total,
        compressed: if ok { vm.compressor_page_count as u64 * page } else { 0 },
        swap: sysctl::<libc::xsw_usage>("vm.swapusage").map_or(0, |s| s.xsu_used),
        available: if ok { available(total, &vm, page) } else { 0 },
    }
}

/// Memory apps can still get: physical memory less Activity Monitor's Memory Used (app memory,
/// wired, compressed). File cache and purgeable memory count as available; macOS drops them first.
#[cfg(target_os = "macos")]
fn available(total: u64, vm: &libc::vm_statistics64, page: u64) -> u64 {
    let app = (vm.internal_page_count as u64).saturating_sub(vm.purgeable_count as u64);
    let used = (app + vm.wire_count as u64 + vm.compressor_page_count as u64) * page;
    total.saturating_sub(used)
}

/// `MIDNA_DEBUG_MEMORY=<normal|warning|critical>[:<MB available>]`.
fn debug_memory() -> Option<(MemoryPressure, Option<u64>)> {
    let v = std::env::var("MIDNA_DEBUG_MEMORY").ok()?;
    let (level, mb) = match v.split_once(':') {
        Some((l, m)) => (l, m.trim().parse::<u64>().ok()),
        None => (v.as_str(), None),
    };
    let pressure = match level.trim() {
        "normal" => MemoryPressure::Normal,
        "warning" => MemoryPressure::Warning,
        "critical" => MemoryPressure::Critical,
        _ => return None,
    };
    Some((pressure, mb.map(|mb| mb << 20)))
}

/// The memory pressure now: the last sample's, or `MIDNA_DEBUG_MEMORY`.
fn pressure_now(d: &Daemon) -> MemoryPressure {
    debug_memory().map_or_else(|| d.guard.inner().memory.pressure, |(p, _)| p)
}

fn busy_memory_at(d: &Daemon) -> String {
    d.setting("system.busy_memory").as_str().unwrap_or("warning").to_string()
}

/// `MIDNA_DEBUG_CPU=<cpu>[:<midna>]`.
fn debug_cpu() -> Option<(f64, Option<f64>)> {
    let v = std::env::var("MIDNA_DEBUG_CPU").ok()?;
    let (cpu, midna) = match v.split_once(':') {
        Some((c, m)) => (c, Some(m)),
        None => (v.as_str(), None),
    };
    Some((cpu.trim().parse().ok()?, midna.and_then(|m| m.trim().parse().ok())))
}

/// The app a process runs from: the outermost `.app` in its path (`Xcode` for
/// `/Applications/Xcode.app/Contents/Developer/…/clang`).
fn app_name(path: &str) -> Option<String> {
    path.split('/').find_map(|seg| seg.strip_suffix(".app")).filter(|n| !n.is_empty()).map(str::to_string)
}

fn busy_at(d: &Daemon) -> u32 {
    d.setting("system.busy_load").as_i64().unwrap_or(200).max(1) as u32
}

fn busy_cpu_at(d: &Daemon) -> u32 {
    d.setting("system.busy_cpu").as_i64().unwrap_or(90).clamp(1, 100) as u32
}

/// The Mac's CPU in use and midna's terminals' share of it at the last sample, in percent of all
/// cores.
fn cpu_now(d: &Daemon) -> (u32, u32) {
    let (cpu, midna) = {
        let g = d.guard.inner();
        (g.cpu, g.midna)
    };
    let (cpu, midna) = match debug_cpu() {
        Some((c, m)) => (c, m.unwrap_or(midna)),
        None => (cpu, midna),
    };
    (cpu.round().clamp(0., 100.) as u32, midna.round().clamp(0., 100.) as u32)
}

/// The load right now, with the heaviest terminals and other apps from the last sample.
pub fn load(d: &Daemon) -> SystemLoad {
    let (load1, load5, load15) = loadavg();
    let cpus = cpus();
    let busy_at = busy_at(d);
    let pct = sys::load_percent(load1, cpus);
    let (cpu, midna) = cpu_now(d);
    let busy_cpu_at = busy_cpu_at(d);
    let overload_secs = d.setting("guard.overload_secs").as_i64().unwrap_or(120).max(0) as u64;
    let (busy_since, sampled, backgrounded, others, system) = {
        let g = d.guard.inner();
        (g.busy_since, g.top.clone(), g.backgrounded.clone(), g.others.clone(), g.system)
    };
    let busy_for = busy_since.map(|t| t.elapsed().as_secs()).unwrap_or(0);
    // Paused terminals use no CPU now; they're listed with what they used when paused.
    let paused: Vec<HeavyTerminal> = d
        .core()
        .state
        .sessions
        .iter()
        .filter_map(|s| {
            let p = s.paused.as_ref()?;
            Some(HeavyTerminal { session_id: s.id.clone(), name: s.name.clone(), cwd: s.cwd.clone(), cpu_percent: p.cpu_percent, processes: p.processes, busiest: p.busiest.clone(), paused: true, backgrounded: false })
        })
        .collect();
    let mut top: Vec<HeavyTerminal> = sampled.into_iter().filter(|t| !paused.iter().any(|p| p.session_id == t.session_id)).collect();
    top.truncate(TOP);
    for t in &mut top {
        t.backgrounded = backgrounded.contains(&t.session_id);
    }
    top.extend(paused);
    top.sort_by(|a, b| b.cpu_percent.cmp(&a.cpu_percent));
    let builds = {
        let g = d.guard.inner();
        let held = g.builds.iter().map(|b| (b.session.clone(), b.command.clone(), false, b.at, b.model));
        let waiting = g.line.iter().filter(|w| w.parked.is_none()).map(|w| (w.session.clone(), w.command.clone(), true, w.at, w.model));
        held.chain(waiting).collect::<Vec<_>>()
    };
    let builds = {
        let core = d.core();
        builds
            .into_iter()
            .map(|(sid, command, waiting, at, model)| {
                let name = core.state.session(&sid).map(|s| s.name.clone()).unwrap_or_default();
                BuildSlot { session_id: sid, name, command: command.chars().take(200).collect(), waiting, for_secs: at.elapsed().as_secs(), model }
            })
            .collect()
    };
    let (memory, memory_top) = {
        let g = d.guard.inner();
        (g.memory, g.memory_top.clone())
    };
    let pressure = pressure_now(d);
    let memory_available = debug_memory().and_then(|(_, a)| a).unwrap_or(memory.available);
    let busy_memory_at = busy_memory_at(d);
    let daemon = {
        let g = d.guard.inner();
        DaemonUsage { cpu_percent: g.daemon_cpu.round().max(0.) as u32, memory_bytes: g.daemon_memory, uptime_secs: d.started.elapsed().as_secs() }
    };
    SystemLoad {
        load1: round2(load1),
        load5: round2(load5),
        load15: round2(load15),
        cpus,
        load_percent: pct,
        busy_at,
        busy: pct >= busy_at,
        cpu_percent: cpu,
        midna_percent: midna,
        busy_cpu_at,
        cpu_busy: cpu >= busy_cpu_at,
        held: cpu >= busy_cpu_at && sys::midna_is_the_cause(cpu, midna),
        busy_for_secs: busy_for,
        overloaded: busy_since.is_some() && busy_for >= overload_secs,
        top,
        others,
        system_percent: system.round().clamp(0., 100.) as u32,
        build_slots: build_slots(d) as u32,
        builds,
        model_slots: model_slots(d) as u32,
        memory_total_bytes: memory.total,
        memory_pressure: pressure,
        compressed_bytes: memory.compressed,
        swap_used_bytes: memory.swap,
        memory_held: pressure.reaches(&busy_memory_at),
        busy_memory_at,
        memory_top,
        memory_available_bytes: memory_available,
        daemon,
    }
}

/// Whether the load average is high right now (for postponing an upgrade: the handoff can time
/// out when the disk is busy too, not only the CPU).
pub fn busy(d: &Daemon) -> Option<SystemLoad> {
    let l = load(d);
    l.busy.then_some(l)
}

fn round2(v: f64) -> f64 {
    (v * 100.).round() / 100.
}

// ------------------------------------------------------------------ tick

fn tick(d: &Arc<Daemon>) {
    let table = procs::table();
    // Before `sample` replaces the CPU times it measures idle builds against.
    release_builds(d, &table, true);
    sample(d, &table);
    overload(d);
    memory_alert(d);
    background(d, &table);
    stop_old_loops(d, &table);
    watch_orphans(d, &table);
    drop_stale_pauses(d);
}

/// A paused terminal running another process now (restarted, or its process ended) isn't
/// paused anymore.
fn drop_stale_pauses(d: &Daemon) {
    let pids: HashMap<Id, i32> = d.terminal_pids().into_iter().collect();
    let stale: Vec<Id> = {
        let mut core = d.core();
        let mut stale = vec![];
        for s in core.state.sessions.iter_mut() {
            if s.paused.as_ref().is_some_and(|p| pids.get(&s.id) != Some(&p.pid)) {
                s.paused = None;
                stale.push(s.id.clone());
            }
        }
        stale
    };
    if stale.is_empty() {
        return;
    }
    d.mark_dirty();
    for id in stale {
        d.emit(kinds::SESSION_RESUMED, Actor::system(), None, Some(id), json!({ "processes": 0, "reason": "restarted" }));
    }
}

// ------------------------------------------------------------------ background mode

/// Note the agent behind a hook (`pid` runs the hook, the agent is its nearest ancestor that
/// isn't a shell or launcher) and say whether that agent runs inside the terminal's own agent.
///
/// An agent a tool starts (a script's `claude -p` in Claude's Bash tool, say) inherits
/// `MIDNA_SESSION`, so its hooks name this terminal too. Its `SessionStart` and `Stop` are not
/// the terminal agent's: true tells the caller to leave status and turns alone. The outermost
/// agent seen is the terminal's, so a nested one that hooked first (midnad restarted mid-turn)
/// gives way to it.
pub fn hook_from_nested_agent(d: &Daemon, sid: &str, pid: i32) -> bool {
    let Some(agent) = hook_agent(pid, |p| Some((procs::parent(p)?, procs::name(p)?))) else { return false };
    let alive = |(p, start): (i32, i64)| procs::table_start(p) == Some(start);
    let known = d.guard.inner().agents.get(sid).copied().filter(|&k| alive(k)).map(|(p, _)| p);
    match relate(known, agent, |p| procs::parent(p)) {
        Relation::Nested => true,
        Relation::Same | Relation::Unrelated => false,
        Relation::Outer => {
            if let Some(start) = procs::table_start(agent) {
                d.guard.inner().agents.insert(sid.to_string(), (agent, start));
            }
            false
        }
    }
}

/// The agent behind a hook run by `pid`: its nearest ancestor that isn't a shell or launcher.
/// `info` gives a process's parent and name.
fn hook_agent(pid: i32, info: impl Fn(i32) -> Option<(i32, String)>) -> Option<i32> {
    let mut p = pid;
    for _ in 0..8 {
        p = info(p).map(|(up, _)| up).filter(|&up| up > 1)?;
        let (_, name) = info(p)?;
        if !LAUNCHERS.contains(&name.as_str()) {
            return Some(p);
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
enum Relation {
    /// The terminal's agent sent it.
    Same,
    /// An agent running under the terminal's agent sent it.
    Nested,
    /// The first agent seen, or one the known agent runs under: it's the terminal's agent.
    Outer,
    /// Neither above nor below the known agent; left as it is.
    Unrelated,
}

/// Where the hook's `agent` stands to the terminal's `known` agent. `parent` walks up the tree.
fn relate(known: Option<i32>, agent: i32, parent: impl Fn(i32) -> Option<i32>) -> Relation {
    let Some(known) = known else { return Relation::Outer };
    if known == agent {
        return Relation::Same;
    }
    let above = |from: i32, target: i32| {
        let mut p = from;
        for _ in 0..64 {
            match parent(p).filter(|&up| up > 1 && up != p) {
                Some(up) if up == target => return true,
                Some(up) => p = up,
                None => return false,
            }
        }
        false
    };
    if above(agent, known) {
        Relation::Nested
    } else if above(known, agent) {
        Relation::Outer
    } else {
        Relation::Unrelated
    }
}

/// The agent process and everything above it up to the terminal's own process: never put into
/// background mode, so what it starts next begins at normal priority.
fn agent_chain(table: &HashMap<i32, procs::Row>, root: i32, agent: (i32, i64)) -> Option<Vec<i32>> {
    let (mut p, start) = agent;
    if table.get(&p).map(|r| r.start) != Some(start) {
        return None;
    }
    let mut chain = vec![p];
    while p != root {
        p = table.get(&p).map(|r| r.ppid).filter(|&up| up > 1)?;
        chain.push(p);
    }
    Some(chain)
}

/// Every process under `root` but `keep` into (or out of) background mode; how many changed.
fn set_tree_background(table: &HashMap<i32, procs::Row>, root: i32, keep: &[i32], on: bool) -> usize {
    #[cfg(windows)]
    let set = {
        // The shell never goes into it, so it still has the class the terminal started at.
        let normal = procs::priority_class(root);
        move |pid| procs::set_background(pid, on, normal)
    };
    #[cfg(not(windows))]
    let set = |pid| procs::set_background(pid, on);
    procs::descendants(table, root).into_iter().filter(|pid| !keep.contains(pid)).filter(|&pid| set(pid)).count()
}

fn background(d: &Daemon, table: &HashMap<i32, procs::Row>) {
    let enabled = d.setting("guard.background_agents").as_bool().unwrap_or(true);
    let (cpu, midna) = cpu_now(d);
    let busy_at = busy_cpu_at(d) as f64;
    // Other apps keeping the Mac busy: slowing agents down would free nothing.
    let ours = sys::midna_is_the_cause(cpu, midna);
    let (busy, calm) = (cpu as f64 >= busy_at && ours, (cpu as f64) < busy_at * CALM_SHARE || !ours);
    let terms = terminals(d);
    let (heavy, agents, was, swept) = {
        let g = d.guard.inner();
        let heavy: HashSet<Id> = g.top.iter().filter(|t| t.cpu_percent >= BACKGROUND_FROM).map(|t| t.session_id.clone()).collect();
        (heavy, g.agents.clone(), g.backgrounded.clone(), g.swept)
    };
    let mut now = was.clone();
    if !enabled || calm {
        now.clear();
    } else if busy {
        now.extend(heavy);
    }
    for (id, _, _, root, agent) in &terms {
        let chain = agents.get(id).and_then(|&a| agent_chain(table, *root, a));
        if now.contains(id) {
            // Keep the agent itself as it is; without it known, leave the terminal alone.
            let Some(chain) = chain.filter(|_| *agent && !is_paused(d, id)) else {
                now.remove(id);
                continue;
            };
            let n = set_tree_background(table, *root, &chain, true);
            if !was.contains(id) {
                log(&format!("busy: {id}'s processes go into background mode ({n})"));
                d.emit(kinds::GUARD_BACKGROUNDED, Actor::system(), None, Some(id.clone()), json!({ "processes": n }));
            }
        } else if was.contains(id) || (!swept && *agent) {
            let n = set_tree_background(table, *root, &[], false);
            if was.contains(id) {
                log(&format!("calm: {id}'s processes leave background mode ({n})"));
                d.emit(kinds::GUARD_FOREGROUNDED, Actor::system(), None, Some(id.clone()), json!({ "processes": n }));
            }
        }
    }
    let live: HashSet<&Id> = terms.iter().map(|t| &t.0).collect();
    now.retain(|id| live.contains(id));
    let mut g = d.guard.inner();
    g.backgrounded = now;
    g.agents.retain(|id, _| live.contains(id));
    g.swept |= !busy;
}

// ------------------------------------------------------------------ hold

/// Why an agent's tool call should wait, if it should: a subagent past `guard.max_subagents`,
/// or (`guard.busy_gate`) a subagent or heavy command while held (CPU busy because of midna's
/// terminals), unless the human said to run it anyway (`system.run_anyway`). A heavy command
/// let through then waits here for a build slot; `gone` says the caller hung up.
pub fn hold(d: &Daemon, a: &PolicyAction, gone: &dyn Fn() -> bool) -> Option<String> {
    if a.kind != ActionKind::Tool {
        return None;
    }
    let sid = a.session.as_deref()?;
    let (tool, arg) = match a.value.split_once('(') {
        Some((t, rest)) => (t, rest.strip_suffix(')').unwrap_or(rest)),
        None => (a.value.as_str(), ""),
    };
    let subagent = matches!(tool, "Agent" | "Task");
    let shell = sys::is_shell_tool(tool);
    // `arg` as written stays the build's command: after_tool matches it.
    let cmd = sys::tool_command(tool, arg);
    let model = if shell { sys::model_program(&cmd) } else { None };
    let listed = if shell { listed_heavy(d, &cmd) } else { None };
    let reason = subagent.then(|| too_many_subagents(d, sid)).flatten().or_else(|| {
        let heavy = subagent || model.is_some() || listed.is_some() || shell && sys::is_heavy_command(&cmd);
        if !heavy || !d.setting("guard.busy_gate").as_bool().unwrap_or(true) {
            return None;
        }
        let l = load(d);
        if !(l.held || l.memory_held) || runs_anyway(d, sid) {
            return None;
        }
        let what = match () {
            _ if subagent => "more subagents",
            _ if model.is_some() => "model runs",
            _ => "builds, tests or installs",
        };
        let why = if l.memory_held {
            let biggest = l.memory_top.first().map(|t| format!("; `{}` ({}) uses the most, {}", t.name, t.session_id, sys::bytes_label(t.memory_bytes))).unwrap_or_default();
            #[cfg(target_os = "macos")]
            let why = format!(
                "the Mac is short of memory: macOS's memory pressure is {} ({} compressed, {} of swap in use; busy from {}, setting system.busy_memory){biggest}",
                l.memory_pressure.as_str(),
                sys::bytes_label(l.compressed_bytes),
                sys::bytes_label(l.swap_used_bytes),
                l.busy_memory_at
            );
            #[cfg(target_os = "linux")]
            let why = format!(
                "the PC is short of memory: its memory pressure is {} ({} available, {} of swap in use; busy from {}, setting system.busy_memory){biggest}",
                l.memory_pressure.as_str(),
                sys::bytes_label(l.memory_available_bytes),
                sys::bytes_label(l.swap_used_bytes),
                l.busy_memory_at
            );
            #[cfg(windows)]
            let why = format!(
                "the PC is short of memory: Windows' memory load is {} ({} of the page file in use beyond memory; busy from {}, setting system.busy_memory){biggest}",
                l.memory_pressure.as_str(),
                sys::bytes_label(l.swap_used_bytes),
                l.busy_memory_at
            );
            why
        } else {
            format!("the {} is busy: {}% of its CPU is in use, {}% of it by midna's terminals (busy from {}%)", midna_proto::wording::MAC, l.cpu_percent, l.midna_percent, l.busy_cpu_at)
        };
        Some(format!(
            "{why}. Don't start {what} now: tell the human you're waiting for the {mac} to calm down, run `midna system wait` as a background command (it returns once it has) and try again when it finishes. Work already running carries on. If the human tells you to go ahead anyway, run `midna system run-anyway` first, then retry: it lets this terminal through until their next prompt.",
            mac = midna_proto::wording::MAC
        ))
    });
    if reason.is_some() && subagent {
        // A denied Agent call never starts its subagent: it mustn't count as one about to.
        let mut core = d.core();
        if let Some(info) = core.state.session_mut(sid).and_then(|s| s.agent_info.as_mut()) {
            info.pending_agents.pop();
        }
    }
    if reason.is_some() || !shell || runs_anyway(d, sid) {
        return reason;
    }
    match (model, sys::heavy_program(&cmd)) {
        (Some(program), _) => build_slot(d, sid, arg, program, true, false, gone),
        (None, Some(program)) => build_slot(d, sid, arg, program, false, false, gone),
        (None, None) => build_slot(d, sid, arg, listed?, false, true, gone),
    }
}

/// The program, as written, of the first of the human's own heavy commands
/// (`guard.heavy_commands`) a shell command runs.
fn listed_heavy(d: &Daemon, command: &str) -> Option<String> {
    let entries: Vec<String> = d.setting("guard.heavy_commands").as_array()?.iter().filter_map(|e| e.as_str().map(str::to_string)).collect();
    if entries.is_empty() {
        return None;
    }
    sys::listed_program(command, &|run| entries.iter().any(|e| listed_matches(e, run)))
}

/// Whether a `guard.heavy_commands` entry matches a simple command's words from its program on:
/// its first glob matches the program as written or the end of its path after any `/`
/// (`scripts/test*.sh` matches `./scripts/test.sh` and `/repo/scripts/test-rust.sh`), and its
/// other globs match the words right after it, in order (`just test*`).
fn listed_matches(entry: &str, run: &[String]) -> bool {
    let mut globs = entry.split_whitespace();
    let Some(first) = globs.next() else { return false };
    let prog = run[0].as_str();
    let mut ends = std::iter::once(prog).chain(prog.match_indices('/').map(|(i, _)| &prog[i + 1..]));
    ends.any(|p| glob_match(first, p)) && globs.enumerate().all(|(k, g)| run.get(k + 1).is_some_and(|w| glob_match(g, w)))
}

// ------------------------------------------------------------------ build slots

/// The longest a heavy command waits in line inside its PreToolUse hook (Claude gives the hook
/// 600s). Then the agent is told where it stands and to run it again, and it keeps its place for
/// PARKED. The hook shows nothing while it waits: this is how often the agent and the human
/// (reading its transcript) hear how the line moves, rather than a tool line counting minutes.
const SLOT_WAIT: Duration = Duration::from_secs(60);
const PARKED: Duration = Duration::from_secs(120);
const SLOT_POLL: Duration = Duration::from_millis(500);
/// A build with nothing running yet holds its slot this long without its PostToolUse (the
/// agent was interrupted, or the hook never came).
const STARTING: Duration = Duration::from_secs(30);
/// A build whose processes use under IDLE_CPU percent of one core for IDLE_TICKS ticks in a row
/// is serving (`cargo run`) or stuck, not building: it gives its slot up.
const IDLE_CPU: f64 = 5.;
const IDLE_TICKS: u8 = 3;
/// A listed command's processes are those that started within this many seconds of its slot
/// (its shell and the script it runs), with everything under them.
const LISTED_START: i64 = 5;
/// No build holds a slot longer.
const SLOT_MAX: Duration = Duration::from_secs(2 * 3600);

fn build_slots(d: &Daemon) -> usize {
    d.setting("guard.build_slots").as_i64().unwrap_or(2).max(0) as usize
}

fn model_slots(d: &Daemon) -> usize {
    d.setting("guard.model_slots").as_i64().unwrap_or(1).max(0) as usize
}

/// Wait in line for a build slot (a model slot for a `model` run, in its own line): None once it
/// holds one, else why it didn't get one.
fn build_slot(d: &Daemon, sid: &str, command: &str, program: String, model: bool, listed: bool, gone: &dyn Fn() -> bool) -> Option<String> {
    let slots = if model { model_slots(d) } else { build_slots(d) };
    if slots == 0 {
        return None;
    }
    let started = Instant::now();
    let ticket = {
        let mut g = d.guard.inner();
        g.line.retain(|w| w.parked.is_none_or(|p| p.elapsed() < PARKED));
        // The agent running it again after SLOT_WAIT takes back its place.
        match g.line.iter_mut().find(|w| w.parked.is_some() && w.session == sid && w.command == command) {
            Some(w) => {
                w.parked = None;
                w.ticket
            }
            None => {
                g.tickets += 1;
                let ticket = g.tickets;
                g.line.push(Waiter { ticket, session: sid.into(), command: command.into(), at: started, parked: None, model });
                ticket
            }
        }
    };
    let mut waited = false;
    loop {
        {
            let mut g = d.guard.inner();
            let running = g.builds.iter().filter(|b| b.model == model).count();
            if has_turn(g.line.iter().filter(|w| w.model == model), ticket, running, slots) {
                g.line.retain(|w| w.ticket != ticket);
                g.builds.push(Build { session: sid.into(), command: command.into(), program, started: time::now_unix(), at: Instant::now(), returned: false, idle: 0, model, listed });
                if waited {
                    log(&format!("build slot: {sid} goes after {}s in line", started.elapsed().as_secs()));
                }
                return None;
            }
            if !waited {
                let ahead = g.line.iter().take_while(|w| w.ticket != ticket).filter(|w| w.parked.is_none() && w.model == model).count();
                log(&format!("{} slot: {sid} waits in line ({running} running, {ahead} ahead)", if model { "model" } else { "build" }));
                waited = true;
            }
        }
        if gone() {
            d.guard.inner().line.retain(|w| w.ticket != ticket);
            return Some("the agent stopped waiting for a build slot".into());
        }
        if started.elapsed() >= SLOT_WAIT {
            let mut g = d.guard.inner();
            if let Some(w) = g.line.iter_mut().find(|w| w.ticket == ticket) {
                w.parked = Some(Instant::now());
            }
            let ahead = g.line.iter().take_while(|w| w.ticket != ticket).filter(|w| w.parked.is_none() && w.model == model).count();
            let since = g.line.iter().find(|w| w.ticket == ticket).map_or(started, |w| w.at).elapsed();
            let holders: Vec<(String, String, Duration)> = g.builds.iter().filter(|b| b.model == model).map(|b| (b.session.clone(), b.command.clone(), b.at.elapsed())).collect();
            drop(g);
            let holders: Vec<(String, String, Duration)> = {
                let core = d.core();
                let name = |sid: &str| core.state.session(sid).map(|s| s.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| sid.to_string());
                holders.into_iter().map(|(sid, command, held)| (name(&sid), command, held)).collect()
            };
            log(&format!("{} slot: {sid} still waits after {}s ({ahead} ahead)", if model { "model" } else { "build" }, since.as_secs()));
            return Some(line_report(model, slots, ahead, since, &holders));
        }
        std::thread::sleep(SLOT_POLL);
    }
}

/// What a command still waiting for a slot tells its agent: its place in line, how long it has
/// waited, who holds the slots (terminal name, command, for how long), and what to do next.
fn line_report(model: bool, slots: usize, ahead: usize, waited: Duration, holders: &[(String, String, Duration)]) -> String {
    let (what, setting) = if model { ("a model slot", "guard.model_slots") } else { ("a build slot", "guard.build_slots") };
    let held = holders
        .iter()
        .map(|(name, command, for_)| {
            let command: String = command.chars().take(80).collect();
            format!("`{name}` runs `{command}` ({})", secs_label(*for_))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let held = if held.is_empty() { "the slots are freeing up".to_string() } else { format!("holding them: {held}") };
    format!(
        "waiting for {what}: {} in line after {} ({setting} = {slots}; {held}). Nothing has run yet. Run the same command again now to keep waiting: it keeps its place and holds up to a minute at a time, then tells you where it stands again. Or do other work first and run it within {} to keep your place; after that it goes to the back of the line. Don't sleep or poll first.",
        ordinal(ahead + 1),
        secs_label(waited),
        secs_label(PARKED),
    )
}

/// `45s`, `4m 10s`, `1h 5m`.
fn secs_label(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s}s"),
        60..3600 if s.is_multiple_of(60) => format!("{}m", s / 60),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

/// `1st`, `2nd`, `11th`, `23rd`.
fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Whether the waiter holding `ticket` gets a slot: the ones ahead of it in line (not parked)
/// and the builds running leave one free.
fn has_turn<'a>(line: impl IntoIterator<Item = &'a Waiter>, ticket: u64, running: usize, slots: usize) -> bool {
    line.into_iter().filter(|w| w.parked.is_none()).position(|w| w.ticket == ticket).is_some_and(|ahead| running + ahead < slots)
}

/// A shell call returned: the build it ran gives its slot up once nothing it started runs.
pub fn after_tool(d: &Daemon, sid: &str, ev: &str, payload: &Value) {
    if !matches!(ev, "PostToolUse" | "PostToolUseFailure") || !payload.get("tool_name").and_then(Value::as_str).is_some_and(sys::is_shell_tool) {
        return;
    }
    let Some(command) = payload.pointer("/tool_input/command").and_then(Value::as_str) else { return };
    {
        let mut g = d.guard.inner();
        let Some(b) = g.builds.iter_mut().find(|b| !b.returned && b.session == sid && b.command == command) else { return };
        b.returned = true;
    }
    release_builds(d, &procs::table(), false);
}

/// The process names a build's program runs as: `flutter` is a dart program, npm and yarn run
/// node, gradle and maven run java.
fn build_processes(program: &str) -> Vec<&str> {
    match program {
        // sip, the Dart script runner, is a dart program too.
        "flutter" | "dart" | "sip" => vec!["dart", "dartvm", "dartaotruntime", "flutter_tester"],
        "npm" | "pnpm" | "yarn" => vec!["node"],
        "gradle" | "gradlew" | "mvn" => vec!["java"],
        "swift" => vec!["swift", "swift-build", "swift-test", "swift-package"],
        "make" | "gmake" => vec!["make", "gmake"],
        p => vec![p],
    }
}

/// The processes under `root` that a build started at `started` runs as: its program's, started
/// since (the clock has 1s steps), with everything under them.
fn build_pids(table: &HashMap<i32, procs::Row>, root: i32, b: &Build) -> Vec<i32> {
    let names = build_processes(&b.program);
    // A model tool is often a Python script (its process is the interpreter), or talks to ollama.
    // A listed command (a script, often) runs as its interpreter: what started with it is its.
    let ours = |r: &procs::Row| {
        let n = r.name.as_str();
        names.contains(&n) || b.model && (n.starts_with("python") || n.starts_with("Python") || n == "ollama") || b.listed && r.start <= b.started + LISTED_START
    };
    let mut pids = vec![];
    for pid in procs::descendants(table, root) {
        let r = &table[&pid];
        if pid != root && r.start >= b.started - 1 && ours(r) && !pids.contains(&pid) {
            pids.extend(procs::descendants(table, pid));
        }
    }
    pids.sort();
    pids.dedup();
    pids
}

/// Whether a build gives its slot up, from whether its processes run and how long it has held it.
fn released(b: &Build, running: bool) -> bool {
    let held = b.at.elapsed();
    // A model on the GPU uses next to no CPU: it isn't idle for that.
    (!running && (b.returned || held >= STARTING)) || !b.model && b.idle >= IDLE_TICKS || held >= SLOT_MAX
}

/// Free the slots of builds that are over; `tick` also counts the ticks they sat idle (against
/// the CPU times of the last sample).
fn release_builds(d: &Daemon, table: &HashMap<i32, procs::Row>, tick: bool) {
    let roots: HashMap<Id, i32> = d.terminal_pids().into_iter().collect();
    let mut g = d.guard.inner();
    if g.builds.is_empty() && g.line.is_empty() {
        return;
    }
    // Waiters whose terminal closed hang up on their own; drop those of closed terminals anyway.
    g.line.retain(|w| roots.contains_key(&w.session));
    let secs = g.last_at.map(|t| t.elapsed().as_secs_f64()).filter(|s| *s > 0.5);
    let mut builds = std::mem::take(&mut g.builds);
    builds.retain_mut(|b| {
        let Some(&root) = roots.get(&b.session) else { return false };
        let pids = build_pids(table, root, b);
        if tick && let Some(secs) = secs.filter(|_| !pids.is_empty()) {
            let ns: u64 = pids.iter().map(|p| (&table[p], g.last.get(p))).map(|(r, was)| r.cpu_ns.saturating_sub(was.filter(|(_, s)| *s == r.start).map_or(0, |(c, _)| *c))).sum();
            b.idle = if ns as f64 / 1e9 / secs * 100. < IDLE_CPU { b.idle + 1 } else { 0 };
        }
        let gone = released(b, !pids.is_empty());
        if gone {
            log(&format!("build slot: {} frees its slot after {}s ({})", b.session, b.at.elapsed().as_secs(), b.program));
        }
        !gone
    });
    g.builds = builds;
}

fn too_many_subagents(d: &Daemon, sid: &str) -> Option<String> {
    let max = d.setting("guard.max_subagents").as_i64().unwrap_or(4).max(0) as usize;
    let running = running_subagents(d, sid);
    (max > 0 && running >= max).then(|| format!("this terminal already runs {running} subagents (guard.max_subagents = {max}). Wait for one to finish, then start the next."))
}

/// Subagents running in `sid` or about to start: the Agent call being decided is already
/// among the pending ones (its PreToolUse came first), so it doesn't count.
fn running_subagents(d: &Daemon, sid: &str) -> usize {
    let core = d.core();
    let Some(info) = core.state.session(sid).and_then(|s| s.agent_info.as_ref()) else { return 0 };
    let mut ids: HashSet<&str> = info.subagents.iter().map(|a| a.id.as_str()).collect();
    ids.extend(info.background.iter().filter(|t| t.kind.contains("agent")).map(|t| t.id.as_str()));
    ids.len() + info.pending_agents.len().saturating_sub(1)
}

/// Live terminals: (id, name, cwd, root pid, is an agent).
fn terminals(d: &Daemon) -> Vec<(Id, String, String, i32, bool)> {
    let pids: HashMap<Id, i32> = d.terminal_pids().into_iter().collect();
    let core = d.core();
    core.state
        .sessions
        .iter()
        .filter_map(|s| pids.get(&s.id).map(|&pid| (s.id.clone(), s.name.clone(), s.cwd.clone(), pid, s.agent.is_some())))
        .collect()
}

/// CPU per terminal and per other app since the last sample, heaviest first, and the Mac's CPU
/// in use over the same stretch.
fn sample(d: &Daemon, table: &HashMap<i32, procs::Row>) {
    let now = Instant::now();
    let ticks = cpu_ticks();
    let (prev, prev_at, prev_ticks) = {
        let g = d.guard.inner();
        (g.last.clone(), g.last_at, g.ticks)
    };
    let secs = prev_at.map(|t| now.duration_since(t).as_secs_f64()).filter(|s| *s > 0.5);
    // A pid reused since the last sample (other start time) counts from zero.
    let used = |pid: &i32, r: &procs::Row| r.cpu_ns.saturating_sub(prev.get(pid).filter(|(_, start)| *start == r.start).map(|(c, _)| *c).unwrap_or(0));
    let share = |ns: u64| secs.map_or(0., |secs| ns as f64 / 1e9 / secs * 100. / cpus() as f64);
    let mut top = vec![];
    let mut memory_top = vec![];
    let mut owned: HashSet<i32> = HashSet::new();
    let mut midna_ns = 0;
    for (id, name, cwd, root, _) in terminals(d) {
        let pids = procs::descendants(table, root);
        let (mut ns, mut busiest): (u64, HashMap<String, (u32, u64)>) = (0, HashMap::new());
        let mut biggest: HashMap<String, (u32, u64)> = HashMap::new();
        for pid in &pids {
            let r = &table[pid];
            let used = used(pid, r);
            ns += used;
            let e = busiest.entry(r.name.clone()).or_default();
            e.0 += 1;
            e.1 += used;
            let m = biggest.entry(r.name.clone()).or_default();
            m.0 += 1;
            m.1 += r.memory;
        }
        owned.extend(&pids);
        midna_ns += ns;
        let memory_bytes: u64 = biggest.values().map(|(_, m)| m).sum();
        if memory_bytes > 0 {
            memory_top.push(MemoryTerminal { session_id: id.clone(), name: name.clone(), memory_bytes, processes: pids.len() as u32, biggest: biggest_by_memory(biggest) });
        }
        let Some(secs) = secs else { continue };
        let cpu_percent = (ns as f64 / 1e9 / secs * 100.).round() as u32;
        if cpu_percent == 0 {
            continue;
        }
        top.push(HeavyTerminal { session_id: id, name, cwd, cpu_percent, processes: pids.len() as u32, busiest: busiest_names(busiest), paused: false, backgrounded: false });
    }
    top.sort_by(|a, b| b.cpu_percent.cmp(&a.cpu_percent));
    top.truncate(TOP);
    // Everything else, by the app it runs from (else its own name). Only the processes that ran.
    let mut apps: HashMap<String, (u64, u32, HashMap<String, (u32, u64)>)> = HashMap::new();
    let mut others_ns = 0;
    for (pid, r) in table {
        let used = used(pid, r);
        if used == 0 || owned.contains(pid) {
            continue;
        }
        others_ns += used;
        let label = crate::peer::pid_path(*pid).as_deref().and_then(app_name).unwrap_or_else(|| r.name.clone());
        let e = apps.entry(label).or_default();
        e.0 += used;
        e.1 += 1;
        let p = e.2.entry(r.name.clone()).or_default();
        p.0 += 1;
        p.1 += used;
    }
    let mut others: Vec<OtherProcess> = match secs {
        Some(secs) => apps
            .into_iter()
            .map(|(name, (ns, n, procs))| {
                // A lone process named like its group says nothing more.
                let busiest = if procs.len() == 1 && procs.contains_key(&name) { vec![] } else { busiest_names(procs) };
                OtherProcess { name, cpu_percent: (ns as f64 / 1e9 / secs * 100.).round() as u32, processes: n, busiest }
            })
            .filter(|o| o.cpu_percent > 0)
            .collect(),
        None => vec![],
    };
    others.sort_by(|a, b| b.cpu_percent.cmp(&a.cpu_percent));
    others.truncate(TOP);
    let cpu = match (prev_ticks, ticks) {
        (Some(a), Some(b)) => Some(busy_share(a, b)),
        _ => None,
    };
    memory_top.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    memory_top.truncate(TOP);
    let memory = memory_now();
    let me = std::process::id() as i32;
    let daemon_cpu = secs.zip(table.get(&me)).map(|(secs, r)| used(&me, r) as f64 / 1e9 / secs * 100.);
    let mut g = d.guard.inner();
    g.memory = memory;
    g.memory_top = memory_top;
    g.daemon_memory = table.get(&me).map_or(0, |r| r.memory);
    if let Some(c) = daemon_cpu {
        g.daemon_cpu = c;
    }
    g.last = table.iter().map(|(&pid, r)| (pid, (r.cpu_ns, r.start))).collect();
    g.last_at = Some(now);
    g.ticks = ticks;
    if secs.is_some() {
        g.top = top;
        g.others = others;
        g.midna = share(midna_ns);
        if let Some(cpu) = cpu {
            g.cpu = cpu;
            // What the kernel counts as in use that no readable process accounts for.
            g.system = (cpu - share(midna_ns) - share(others_ns)).max(0.);
        }
    }
}

/// The busiest process names with counts, heaviest first: `rustc ×14`, `cargo ×4`, `ld`.
fn busiest_names(procs: HashMap<String, (u32, u64)>) -> Vec<String> {
    let mut names: Vec<(String, (u32, u64))> = procs.into_iter().filter(|(_, (_, used))| *used > 0).collect();
    names.sort_by(|a, b| b.1.1.cmp(&a.1.1));
    names.into_iter().take(3).map(|(n, (count, _))| if count > 1 { format!("{n} ×{count}") } else { n }).collect()
}

/// The biggest process names by memory with their total: `python3.12 27.1 GB`, `node ×4 1.2 GB`.
fn biggest_by_memory(procs: HashMap<String, (u32, u64)>) -> Vec<String> {
    let mut names: Vec<(String, (u32, u64))> = procs.into_iter().filter(|(_, (_, m))| *m >= 1 << 20).collect();
    names.sort_by(|a, b| b.1.1.cmp(&a.1.1));
    names.into_iter().take(3).map(|(n, (count, m))| if count > 1 { format!("{n} ×{count} {}", sys::bytes_label(m)) } else { format!("{n} {}", sys::bytes_label(m)) }).collect()
}

/// Memory pressure reached `system.busy_memory`: raise a needs-you naming the terminals using the
/// most (on the biggest one), once per spell; close it once the pressure has been under it for
/// CALM_TICKS. With `guard.memory_alert` off there's no needs-you (one already up is closed), but
/// the hold and the events stay.
fn memory_alert(d: &Daemon) {
    let l = load(d);
    let alert = d.setting("guard.memory_alert").as_bool().unwrap_or(true);
    if !alert {
        let open = d.guard.inner().memory_spell.as_mut().and_then(|item| item.take());
        if let Some(id) = open {
            d.close_needs_you(&id, json!({ "kind": "done" }), Actor::system());
        }
    }
    let raise = {
        let mut g = d.guard.inner();
        if l.memory_held {
            g.memory_calm = 0;
            g.memory_spell.is_none()
        } else {
            if g.memory_spell.is_some() {
                g.memory_calm += 1;
                if g.memory_calm >= CALM_TICKS {
                    let item = g.memory_spell.take().flatten();
                    g.memory_calm = 0;
                    drop(g);
                    if let Some(id) = item {
                        d.close_needs_you(&id, json!({ "kind": "done" }), Actor::system());
                    }
                    log(&format!("memory calm: pressure {}", l.memory_pressure.as_str()));
                    d.emit(kinds::SYSTEM_MEMORY_CALM, Actor::system(), None, None, json!({ "memory_pressure": l.memory_pressure }));
                }
            }
            false
        }
    };
    if !raise {
        return;
    }
    let biggest = l.memory_top.first();
    let item = alert.then(|| {
        let title = format!("The {} is short of memory (pressure {})", midna_proto::wording::MAC, l.memory_pressure.as_str());
        let mut item = d.new_needs_you(NeedsYouKind::Note, title, Actor::system(), biggest.map(|t| t.session_id.clone()));
        item.detail = memory_detail(&l);
        item.bulk_safe = true;
        d.raise_needs_you(item).id
    });
    d.guard.inner().memory_spell = Some(item.clone());
    log(&format!("memory pressure {}: {} compressed, {} swap", l.memory_pressure.as_str(), sys::bytes_label(l.compressed_bytes), sys::bytes_label(l.swap_used_bytes)));
    let mut data = json!(l);
    data["needs_you_id"] = json!(item);
    d.emit(kinds::SYSTEM_MEMORY_PRESSURE, Actor::system(), None, biggest.map(|t| t.session_id.clone()), data);
}

/// What the memory needs-you says: how short the Mac is, and who uses the most.
fn memory_detail(l: &SystemLoad) -> String {
    #[cfg(target_os = "macos")]
    let mut s = format!(
        "macOS's memory pressure is {} ({} available, {} compressed, {} of swap in use, {} in all). New builds, tests, model runs and subagents wait until it drops (system.busy_memory). Past critical the Mac can hang and kernel-panic.",
        l.memory_pressure.as_str(),
        sys::bytes_label(l.memory_available_bytes),
        sys::bytes_label(l.compressed_bytes),
        sys::bytes_label(l.swap_used_bytes),
        sys::bytes_label(l.memory_total_bytes)
    );
    #[cfg(target_os = "linux")]
    let mut s = format!(
        "The PC's memory pressure is {} ({} available, {} of swap in use, {} in all). New builds, tests, model runs and subagents wait until it drops (system.busy_memory). Past critical the PC can slow to a crawl, and Linux ends programs to free memory.",
        l.memory_pressure.as_str(),
        sys::bytes_label(l.memory_available_bytes),
        sys::bytes_label(l.swap_used_bytes),
        sys::bytes_label(l.memory_total_bytes)
    );
    #[cfg(windows)]
    let mut s = format!(
        "Windows' memory load is {} ({} available, {} of the page file in use beyond the {} of memory). New builds, tests, model runs and subagents wait until it drops (system.busy_memory). Past critical the PC can slow to a crawl as Windows pages memory out.",
        l.memory_pressure.as_str(),
        sys::bytes_label(l.memory_available_bytes),
        sys::bytes_label(l.swap_used_bytes),
        sys::bytes_label(l.memory_total_bytes)
    );
    if !l.memory_top.is_empty() {
        s.push_str("\n\nUsing the most:");
        for t in &l.memory_top {
            s.push_str(&format!("\n• {} ({}): {} ({})", t.name, t.session_id, sys::bytes_label(t.memory_bytes), t.biggest.join(", ")));
        }
        s.push_str(&format!("\n\nPause one with `midna system pause {}` (its memory stays taken until it ends), or end what it runs with `midna system stop {}`.", l.memory_top[0].session_id, l.memory_top[0].session_id));
    }
    s
}

fn overload(d: &Daemon) {
    let cpus = cpus();
    let (cpu, _) = cpu_now(d);
    let pct = cpu as f64;
    let busy_at = busy_cpu_at(d) as f64;
    let overload_secs = d.setting("guard.overload_secs").as_i64().unwrap_or(120).max(0) as u64;
    let fire = {
        let mut g = d.guard.inner();
        if pct >= busy_at {
            let since = *g.busy_since.get_or_insert_with(Instant::now);
            let fire = !g.alerted && since.elapsed().as_secs() >= overload_secs;
            g.alerted |= fire;
            fire
        } else if pct < busy_at * CALM_SHARE {
            let was = g.alerted;
            g.busy_since = None;
            g.alerted = false;
            if was {
                drop(g);
                d.emit(kinds::SYSTEM_CALM, Actor::system(), None, None, json!({ "cpu_percent": cpu, "cpus": cpus }));
            }
            false
        } else {
            false
        }
    };
    if fire {
        let l = load(d);
        log(&format!("system overloaded: CPU {}%, midna's terminals {}% (load {} on {} cores)", l.cpu_percent, l.midna_percent, l.load1, l.cpus));
        let mut data = json!(l);
        data["alert"] = json!(d.setting("guard.overload_alert").as_bool().unwrap_or(true));
        d.emit(kinds::SYSTEM_OVERLOADED, Actor::system(), None, None, data);
    }
}

/// Stop agents' background poll loops that have run past `guard.loop_max_hours`.
fn stop_old_loops(d: &Daemon, table: &HashMap<i32, procs::Row>) {
    let max_hours = d.setting("guard.loop_max_hours").as_i64().unwrap_or(3);
    if max_hours <= 0 {
        return;
    }
    let now = time::now_unix();
    for (id, _, _, root, agent) in terminals(d) {
        if !agent || is_paused(d, &id) {
            continue;
        }
        for pid in procs::descendants(table, root) {
            let r = &table[&pid];
            let hours = (now - r.start) as f64 / 3600.;
            if pid == root || r.start <= 0 || hours < max_hours as f64 {
                continue;
            }
            let Some(command) = procs::command_line(pid) else { continue };
            if !sys::is_poll_loop(&command) {
                continue;
            }
            // Its children (the sleep, the pgrep) go too; the parent (the agent) stays.
            let tree = procs::descendants(table, pid);
            terminate(&tree);
            let short: String = command.chars().take(300).collect();
            log(&format!("stopped a {hours:.1}h-old poll loop under {id} (pid {pid}): {short}"));
            d.emit(kinds::PROCS_LOOP_STOPPED, Actor::system(), None, Some(id.clone()), json!({ "pid": pid, "command": short, "hours": round2(hours) }));
        }
    }
}

/// SIGTERM now, SIGKILL whatever is still running (same start time) after KILL_GRACE.
fn terminate(pids: &[i32]) {
    let starts: Vec<(i32, Option<i64>)> = pids.iter().map(|&p| (p, procs::table_start(p))).collect();
    for &(pid, _) in &starts {
        crate::sys::signal(pid, crate::sys::Sig::Term);
        // A stopped process only acts on SIGTERM once continued.
        crate::sys::signal(pid, crate::sys::Sig::Cont);
    }
    let _ = std::thread::Builder::new().name("guard-kill".into()).spawn(move || {
        std::thread::sleep(KILL_GRACE);
        for (pid, start) in starts {
            if start.is_some() && procs::table_start(pid) == start {
                crate::sys::signal(pid, crate::sys::Sig::Kill);
            }
        }
    });
}

// ------------------------------------------------------------------ orphans

/// Only a tab someone other than the human opened has its orphans stopped. The human's (also
/// from a paired Mac) and a tab opened before midna recorded who did only report theirs.
fn stops_orphans(opened_by: Option<&Actor>) -> bool {
    opened_by.is_some_and(|a| a.kind != ActorKind::Human)
}

fn orphan_grace() -> i64 {
    std::env::var("MIDNA_ORPHAN_GRACE_SECS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(sys::ORPHAN_GRACE_SECS)
}

fn tabs(d: &Daemon) -> Vec<Tab> {
    let pids: HashMap<Id, i32> = d.terminal_pids().into_iter().collect();
    let core = d.core();
    core.state
        .sessions
        .iter()
        .filter_map(|s| pids.get(&s.id).map(|&root| Tab { id: s.id.clone(), name: s.name.clone(), root, opened_by: s.opened_by.clone() }))
        .collect()
}

/// One look at the process table: forget what ended, note what runs under each tab now, and mark
/// what is alive outside every tab. Returns the pids newly found outside their tab.
fn watch(seen: &mut HashMap<i32, Seen>, table: &HashMap<i32, procs::Row>, tabs: &[Tab], open: &dyn Fn(&str) -> bool, now: i64) -> Vec<i32> {
    seen.retain(|pid, s| table.get(pid).is_some_and(|r| r.start == s.start));
    let me = std::process::id() as i32;
    let roots: HashSet<i32> = tabs.iter().map(|t| t.root).collect();
    let mut under: HashSet<i32> = HashSet::new();
    for t in tabs {
        for pid in procs::descendants(table, t.root) {
            let r = &table[&pid];
            // midnad itself, and processes whose start time the OS won't say, are left alone.
            if roots.contains(&pid) || pid <= 1 || pid == me || r.start <= 0 {
                continue;
            }
            under.insert(pid);
            let s = seen.entry(pid).or_insert_with(|| Seen { start: r.start, name: r.name.clone(), session: t.id.clone(), tab: t.name.clone(), opened_by: t.opened_by.clone(), orphaned: None });
            s.name.clone_from(&r.name);
            s.tab.clone_from(&t.name);
            s.orphaned = None;
        }
    }
    let mut found = vec![];
    for (&pid, s) in seen.iter_mut() {
        if s.orphaned.is_some() || under.contains(&pid) || roots.contains(&pid) {
            continue;
        }
        let reason = if open(&s.session) { OrphanReason::LeftTab } else { OrphanReason::TabClosed };
        s.orphaned = Some((now, reason));
        found.push(pid);
    }
    found.sort_unstable();
    found
}

/// Orphans whose grace period has run out: the ones to stop now.
fn due(seen: &HashMap<i32, Seen>, now: i64, grace: i64) -> Vec<i32> {
    let mut due: Vec<i32> = seen
        .iter()
        .filter(|(_, s)| stops_orphans(s.opened_by.as_ref()) && s.orphaned.is_some_and(|(since, _)| now >= since + grace))
        .map(|(&pid, _)| pid)
        .collect();
    due.sort_unstable();
    due
}

fn orphan(pid: i32, s: &Seen, ports: &HashMap<i32, Vec<u16>>, grace: i64) -> OrphanProcess {
    let (since, reason) = s.orphaned.unwrap_or((0, OrphanReason::LeftTab));
    OrphanProcess {
        pid,
        name: s.name.clone(),
        command: procs::command_line(pid).unwrap_or_default().chars().take(300).collect(),
        session_id: s.session.clone(),
        tab: s.tab.clone(),
        opened_by: s.opened_by.clone(),
        reason,
        since: time::format_unix(since),
        stops_at: stops_orphans(s.opened_by.as_ref()).then(|| time::format_unix(since + grace)),
        ports: ports.get(&pid).cloned().unwrap_or_default(),
    }
}

/// Who opened a tab, for the log.
fn opener(a: Option<&Actor>) -> String {
    let Some(a) = a else { return "no one knows who".into() };
    let who = match a.kind {
        ActorKind::Human if a.via.as_deref() == Some("peer") => "the human, from a paired Mac".to_string(),
        ActorKind::Human => "the human".into(),
        ActorKind::Agent => match (&a.session, &a.client) {
            (Some(s), _) => format!("the agent in {s}"),
            (None, Some(c)) => format!("{c} (outside midna)"),
            (None, None) => "an agent outside midna".into(),
        },
        ActorKind::Trigger => format!("trigger {}", a.name.as_deref().or(a.trigger.as_deref()).unwrap_or("?")),
        ActorKind::System => "midnad".into(),
    };
    format!("{who} opened it")
}

fn ports_label(ports: &[u16]) -> String {
    if ports.is_empty() {
        return "no ports".into();
    }
    let list: Vec<String> = ports.iter().map(u16::to_string).collect();
    format!("port{} {}", if ports.len() > 1 { "s" } else { "" }, list.join(", "))
}

/// Note what runs under each tab, report what escaped, and stop the orphans of tabs no human
/// opened once their grace period is over. Public so tests can run it without waiting a TICK.
pub fn watch_orphans(d: &Daemon, table: &HashMap<i32, procs::Row>) {
    let tabs = tabs(d);
    let open: HashSet<Id> = d.core().state.sessions.iter().map(|s| s.id.clone()).collect();
    let (now, grace) = (time::now_unix(), orphan_grace());
    let (found, due) = {
        let mut g = d.guard.inner();
        let found = watch(&mut g.seen, table, &tabs, &|id| open.contains(id), now);
        let found: Vec<(i32, Seen)> = found.into_iter().map(|pid| (pid, g.seen[&pid].clone())).collect();
        let due: Vec<(i32, Seen)> = due(&g.seen, now, grace).into_iter().filter_map(|pid| g.seen.remove(&pid).map(|s| (pid, s))).collect();
        (found, due)
    };
    if found.is_empty() && due.is_empty() {
        return;
    }
    let pids: Vec<i32> = found.iter().chain(&due).map(|(pid, _)| *pid).collect();
    let ports = procs::listening_ports(&pids);
    for (pid, s) in &found {
        let o = orphan(*pid, s, &ports, grace);
        let then = if o.stops_at.is_some() { format!("stopping it in {}s", grace.max(0)) } else { "only reporting it".into() };
        log(&format!(
            "pid {pid} ({}) runs on after {}: tab {} “{}”, {}; {}; {then}",
            o.name, o.reason.label(), s.session, s.tab, opener(s.opened_by.as_ref()), ports_label(&o.ports)
        ));
        d.emit(kinds::PROCS_ORPHANED, Actor::system(), None, Some(s.session.clone()), json!(o));
    }
    for (pid, s) in &due {
        let o = orphan(*pid, s, &ports, grace);
        terminate(&[*pid]);
        let mins = (now - s.orphaned.map_or(now, |(since, _)| since)) as f64 / 60.;
        log(&format!(
            "stopped orphan pid {pid} ({}) {mins:.1} min after {}: tab {} “{}”, {}; {}: {}",
            o.name, o.reason.label(), s.session, s.tab, opener(s.opened_by.as_ref()), ports_label(&o.ports), o.command
        ));
        let data = json!({ "pid": pid, "name": o.name, "command": o.command, "session_id": o.session_id, "tab": o.tab, "reason": o.reason, "ports": o.ports });
        d.emit(kinds::PROCS_ORPHAN_STOPPED, Actor::system(), None, Some(s.session.clone()), data);
    }
}

/// `procs.orphans`: what escaped its tab and is still running, oldest first.
pub fn orphans(d: &Daemon) -> Result<Value, RpcError> {
    let table = procs::table();
    let grace = orphan_grace();
    let waiting: Vec<(i32, Seen)> = {
        let g = d.guard.inner();
        g.seen.iter().filter(|(pid, s)| s.orphaned.is_some() && table.get(pid).is_some_and(|r| r.start == s.start)).map(|(&pid, s)| (pid, s.clone())).collect()
    };
    let pids: Vec<i32> = waiting.iter().map(|(pid, _)| *pid).collect();
    let ports = procs::listening_ports(&pids);
    let mut out: Vec<OrphanProcess> = waiting.iter().map(|(pid, s)| orphan(*pid, s, &ports, grace)).collect();
    out.sort_by(|a, b| a.since.cmp(&b.since).then(a.pid.cmp(&b.pid)));
    Ok(json!(out))
}

// ------------------------------------------------------------------ rpc

fn root_of(d: &Daemon, sid: &str) -> Result<i32, RpcError> {
    if !d.core().state.sessions.iter().any(|s| s.id == sid) {
        return Err(RpcError::not_found(format!("no terminal {sid}")));
    }
    d.terminal_pids().into_iter().find(|(id, _)| id == sid).map(|(_, pid)| pid).ok_or_else(|| RpcError::conflict(format!("terminal {sid} has no running process")))
}

pub fn system_load(d: &Daemon) -> Result<Value, RpcError> {
    Ok(json!(load(d)))
}

/// The human told this terminal's agent to go ahead though the Mac is busy.
fn runs_anyway(d: &Daemon, sid: &str) -> bool {
    d.core().state.session(sid).and_then(|s| s.agent_info.as_ref()).is_some_and(|i| i.run_anyway)
}

/// `system.run_anyway`: the busy gate lets the terminal's agent start heavy work and subagents
/// until the human's next prompt (`AgentInfo.run_anyway`, cleared by UserPromptSubmit).
pub fn run_anyway(d: &Daemon, actor: Actor, caller: Option<Id>, p: RunAnywayParams) -> Result<Value, RpcError> {
    let sid = p.session_id.or(caller).ok_or_else(|| RpcError::bad_params("which terminal? Pass session_id, or run it from the agent's terminal"))?;
    {
        let mut core = d.core();
        let s = core.state.session_mut(&sid).ok_or_else(|| RpcError::not_found(format!("no terminal {sid}")))?;
        let info = s.agent_info.as_mut().ok_or_else(|| RpcError::conflict(format!("terminal {sid} has no agent")))?;
        info.run_anyway = true;
    }
    d.mark_dirty();
    log(&format!("run anyway: {sid}'s agent goes ahead while the Mac is busy"));
    d.emit(kinds::GUARD_RUN_ANYWAY, actor, None, Some(sid.clone()), json!({}));
    Ok(json!(RunAnywayResult { session_id: sid, run_anyway: true }))
}

/// `session.pause` / `session.resume`: SIGSTOP / SIGCONT the terminal's whole process tree.
pub fn pause(d: &Daemon, actor: Actor, p: SessionPauseParams, on: bool) -> Result<Value, RpcError> {
    let root = root_of(d, &p.session_id)?;
    let table = procs::table();
    let pids = procs::descendants(&table, root);
    let sig = if on { crate::sys::Sig::Stop } else { crate::sys::Sig::Cont };
    // Stop the parents first (so none starts a new child meanwhile); continue the leaves first.
    let order: Vec<i32> = if on { pids.clone() } else { pids.iter().rev().copied().collect() };
    for pid in &order {
        crate::sys::signal(*pid, sig);
    }
    let paused = on.then(|| {
        // What it was using at the last sample, for the app to show while it's paused.
        let was = d.guard.inner().top.iter().find(|t| t.session_id == p.session_id).cloned().unwrap_or_default();
        Paused { since: time::now_rfc3339(), processes: pids.len() as u32, cpu_percent: was.cpu_percent, busiest: was.busiest, pid: root }
    });
    if let Some(s) = d.core().state.session_mut(&p.session_id) {
        // Pausing an already paused terminal keeps what it was using before.
        if !(on && s.paused.is_some()) {
            s.paused = paused;
        }
    }
    d.mark_dirty();
    let kind = if on { kinds::SESSION_PAUSED } else { kinds::SESSION_RESUMED };
    d.emit(kind, actor, None, Some(p.session_id.clone()), json!({ "processes": pids.len() }));
    Ok(json!(SessionPauseResult { session_id: p.session_id, paused: on, processes: pids.len() as u32 }))
}

pub fn is_paused(d: &Daemon, sid: &str) -> bool {
    d.core().state.session(sid).is_some_and(|s| s.paused.is_some())
}

/// `session.stop_processes`: end what a terminal started; its own process stays.
pub fn stop_processes(d: &Daemon, actor: Actor, p: StopProcessesParams) -> Result<Value, RpcError> {
    let root = root_of(d, &p.session_id)?;
    let table = procs::table();
    let under: Vec<i32> = procs::descendants(&table, root).into_iter().filter(|&pid| pid != root).collect();
    let chosen: Vec<i32> = match &p.pids {
        None => under.clone(),
        Some(want) => {
            if let Some(bad) = want.iter().find(|pid| !under.contains(pid)) {
                return Err(RpcError::bad_params(format!("pid {bad} isn't a process under terminal {} (its own process can't be stopped this way)", p.session_id)));
            }
            // A chosen process takes its children with it.
            let mut all: Vec<i32> = vec![];
            for &pid in want {
                for c in procs::descendants(&table, pid) {
                    if !all.contains(&c) {
                        all.push(c);
                    }
                }
            }
            all
        }
    };
    let stopped: Vec<StoppedProcess> = chosen
        .iter()
        .map(|&pid| StoppedProcess { pid, name: table[&pid].name.clone(), command: procs::command_line(pid).unwrap_or_default().chars().take(300).collect() })
        .collect();
    terminate(&chosen);
    d.emit(kinds::PROCS_STOPPED, actor, None, Some(p.session_id.clone()), json!({ "stopped": stopped }));
    Ok(json!(StopProcessesResult { session_id: p.session_id, stopped }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use std::process::Command;

    #[cfg(target_os = "linux")]
    #[test]
    fn cpu_and_memory_come_from_proc() {
        let stat = "cpu  100 5 30 900 50 1 2 3 40 0\ncpu0 1 1 1 1\n";
        assert_eq!(cpu_ticks_of(stat), Some([100, 36, 950, 5]));
        assert_eq!(cpu_ticks_of("intr 1\n"), None);
        let at = |available: u64| memory_of(&format!("MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: {available} kB\nSwapTotal: 500 kB\nSwapFree: 200 kB\n"));
        assert_eq!((at(400).total, at(400).available, at(400).swap), (1000 << 10, 400 << 10, 300 << 10));
        let level = |available| at(available).pressure.as_str();
        assert_eq!([level(151), level(150), level(51), level(50)], ["normal", "warning", "warning", "critical"]);
        assert_eq!(memory_of("").pressure.as_str(), "normal");
        assert!(memory_now().total > 0 && cpu_ticks().is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn available_memory_leaves_out_app_wired_and_compressed() {
        let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        (vm.internal_page_count, vm.purgeable_count, vm.wire_count, vm.compressor_page_count) = (500, 100, 200, 300);
        vm.external_page_count = 1000;
        assert_eq!(available(10_000, &vm, 4), 10_000 - (400 + 200 + 300) * 4);
        assert_eq!(available(1_000, &vm, 4), 0);
    }

    /// A terminal running claude (20), whose Bash tool (30) runs a script (40) that starts
    /// another claude (50). Each claude runs its hooks through `sh` (21, 51) → `midna hook`
    /// (22, 52).
    fn nested_tree() -> HashMap<i32, (i32, &'static str)> {
        HashMap::from([
            (10, (1, "zsh")),
            (20, (10, "claude")),
            (21, (20, "sh")),
            (22, (21, "midna")),
            (30, (20, "zsh")),
            (40, (30, "python3")),
            (50, (40, "claude")),
            (51, (50, "sh")),
            (52, (51, "midna")),
        ])
    }

    #[test]
    fn a_claude_started_by_the_terminals_claude_is_nested() {
        let t = nested_tree();
        let info = |p: i32| t.get(&p).map(|&(up, n)| (up, n.to_string()));
        let parent = |p: i32| t.get(&p).map(|&(up, _)| up);
        assert_eq!(hook_agent(22, info), Some(20));
        assert_eq!(hook_agent(52, info), Some(50));
        assert_eq!(relate(None, 20, parent), Relation::Outer);
        assert_eq!(relate(Some(20), 20, parent), Relation::Same);
        assert_eq!(relate(Some(20), 50, parent), Relation::Nested);
        // The nested one hooked first (midnad restarted mid-turn): the outer one takes over.
        assert_eq!(relate(Some(50), 20, parent), Relation::Outer);
        assert_eq!(relate(Some(20), 99, parent), Relation::Unrelated);
    }

    #[test]
    fn cpu_from_ticks() {
        assert_eq!(busy_share([0, 0, 0, 0], [30, 10, 60, 0]), 40.);
        // The counters wrap.
        assert_eq!(busy_share([u32::MAX, 0, u32::MAX - 9, 0], [9, 0, 0, 0]), 50.);
        assert_eq!(busy_share([5; 4], [5; 4]), 0.);
        assert!(cpu_ticks().is_some());
    }

    #[test]
    fn apps_from_paths() {
        assert_eq!(app_name("/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clang").as_deref(), Some("Xcode"));
        assert_eq!(app_name("/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper").as_deref(), Some("Google Chrome"));
        assert_eq!(app_name("/System/Library/Frameworks/CoreServices.framework/Versions/A/Support/fseventsd"), None);
    }

    fn waiter(ticket: u64, parked: bool) -> Waiter {
        Waiter { ticket, session: "s".into(), command: "cargo build".into(), at: Instant::now(), parked: parked.then(Instant::now), model: false }
    }

    #[test]
    fn listed_heavy_commands() {
        let entries = ["scripts/test*.sh", "scripts/dev-app.sh", "just test*"];
        let listed = |c: &str| sys::listed_program(c, &|run| entries.iter().any(|e| listed_matches(e, run)));
        assert_eq!(listed("scripts/test.sh -p midnad --lib agent_work::").as_deref(), Some("scripts/test.sh"));
        assert_eq!(listed("source env.sh && ./scripts/test-rust.sh").as_deref(), Some("./scripts/test-rust.sh"));
        assert_eq!(listed("/Users/me/repo/.claude/worktrees/slot-6/scripts/test.sh").as_deref(), Some("/Users/me/repo/.claude/worktrees/slot-6/scripts/test.sh"));
        assert_eq!(listed("bash scripts/dev-app.sh --test=app").as_deref(), Some("scripts/dev-app.sh"));
        assert_eq!(listed("cd x && just test-all").as_deref(), Some("just"));
        assert_eq!(listed("just build"), None);
        assert_eq!(listed("just"), None);
        assert_eq!(listed("scripts/smoke.sh"), None);
        assert_eq!(listed("ls scripts/test.sh"), None);
        assert_eq!(listed("xscripts/test.sh"), None, "the end of a path starts after a /");
        assert!(!listed_matches("", &["x".to_string()]));
    }

    #[test]
    fn build_slots_go_in_line_order() {
        let line = vec![waiter(1, false), waiter(2, true), waiter(3, false), waiter(4, false)];
        // Two slots, one taken: only the first in line goes.
        assert!(has_turn(&line, 1, 1, 2));
        assert!(!has_turn(&line, 3, 1, 2));
        // Both free: the first two go together; a parked one keeps its place but holds no one up.
        assert!(has_turn(&line, 3, 0, 2));
        assert!(!has_turn(&line, 2, 0, 2));
        assert!(!has_turn(&line, 4, 0, 2));
        assert!(!has_turn(&line, 1, 2, 2));
        assert!(!has_turn(&line, 9, 0, 2), "not in line");
    }

    #[test]
    fn a_waiting_build_hears_its_place_and_who_holds_the_slots() {
        let holders = vec![("slot-5".to_string(), "scripts/test.sh -p midnad".to_string(), Duration::from_secs(250)), ("app".to_string(), "flutter test".to_string(), Duration::from_secs(45))];
        let r = line_report(false, 2, 2, Duration::from_secs(60), &holders);
        assert!(r.starts_with("waiting for a build slot: 3rd in line after 1m (guard.build_slots = 2; holding them: `slot-5` runs `scripts/test.sh -p midnad` (4m 10s), `app` runs `flutter test` (45s))"), "{r}");
        assert!(r.contains("Run the same command again now"), "{r}");
        assert!(r.contains("within 2m to keep your place"), "{r}");
        let r = line_report(true, 1, 0, Duration::from_secs(3720), &[]);
        assert!(r.starts_with("waiting for a model slot: 1st in line after 1h 2m (guard.model_slots = 1; the slots are freeing up)"), "{r}");
        assert_eq!([1, 2, 3, 4, 11, 12, 13, 21, 22, 103].map(ordinal), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "103rd"]);
    }

    #[test]
    fn a_build_frees_its_slot_once_it_returned_and_stopped() {
        let ago = |s: u64| Instant::now() - Duration::from_secs(s);
        let b = |returned: bool, at: Instant, idle: u8| Build { session: "s".into(), command: "cargo build".into(), program: "cargo".into(), started: 0, at, returned, idle, model: false, listed: false };
        assert!(released(&b(true, ago(0), 0), false));
        // Sent to the background: holds it while cargo runs.
        assert!(!released(&b(true, ago(600), 0), true));
        // Granted, not started yet.
        assert!(!released(&b(false, ago(1), 0), false));
        // Its PostToolUse never came.
        assert!(released(&b(false, ago(STARTING.as_secs() + 1), 0), false));
        // A server from `cargo run`.
        assert!(released(&b(true, ago(60), IDLE_TICKS), true));
        assert!(released(&b(false, ago(SLOT_MAX.as_secs() + 1), 0), true));
        assert_eq!(build_processes("flutter")[0], "dart");
        assert_eq!(build_processes("cargo"), vec!["cargo"]);
    }

    fn row(pid: i32, ppid: i32, start: i64) -> (i32, procs::Row) {
        (pid, procs::Row { pid, ppid, name: format!("p{pid}"), start, cpu_ns: 0, memory: 0 })
    }

    fn tab(id: &str, root: i32, opened_by: Option<Actor>) -> Tab {
        Tab { id: id.into(), name: format!("tab {id}"), root, opened_by }
    }

    #[test]
    fn processes_that_escape_a_tab_are_orphans_and_only_a_non_human_tabs_are_stopped() {
        let agent = Actor { kind: ActorKind::Agent, ..Actor::human() };
        // Tab a (an agent's): shell 10 -> server 11 -> worker 12. Tab h (the human's): shell 20
        // -> 21. Tab u (opened before midna recorded who): shell 30 -> 31. 40 escaped to
        // launchd before midnad ever looked.
        let mut table: HashMap<i32, procs::Row> = [row(10, 1, 5), row(11, 10, 5), row(12, 11, 5), row(20, 1, 5), row(21, 20, 5), row(30, 1, 5), row(31, 30, 5), row(40, 1, 5)].into();
        let mut tabs = vec![tab("a", 10, Some(agent)), tab("h", 20, Some(Actor::human())), tab("u", 30, None)];
        let mut seen = HashMap::new();
        let open = |tabs: &[Tab]| -> HashSet<String> { tabs.iter().map(|t| t.id.clone()).collect() };
        let o = open(&tabs);
        assert!(watch(&mut seen, &table, &tabs, &|id| o.contains(id), 100).is_empty());
        let mut tracked: Vec<i32> = seen.keys().copied().collect();
        tracked.sort();
        assert_eq!(tracked, vec![11, 12, 21, 31], "tabs' own processes and what was never under a tab aren't tracked");
        // The server leaves tab a for launchd (its worker goes with it); every tab closes but a.
        table.insert(11, row(11, 1, 5).1);
        table.remove(&10);
        table.remove(&20);
        table.remove(&30);
        tabs.truncate(1);
        tabs[0].root = 13;
        table.insert(13, row(13, 1, 50).1);
        let o = open(&tabs);
        assert_eq!(watch(&mut seen, &table, &tabs, &|id| o.contains(id), 200), vec![11, 12, 21, 31]);
        assert_eq!(seen[&11].orphaned, Some((200, OrphanReason::LeftTab)));
        assert_eq!(seen[&21].orphaned, Some((200, OrphanReason::TabClosed)));
        // Found once; the next look finds nothing new.
        assert!(watch(&mut seen, &table, &tabs, &|id| o.contains(id), 210).is_empty());
        // Only the agent's tab's orphans are stopped, and only after the grace period.
        assert!(due(&seen, 200 + 119, 120).is_empty());
        assert_eq!(due(&seen, 200 + 120, 120), vec![11, 12]);
        // One that ended, or whose pid a new process took, is forgotten.
        table.remove(&12);
        table.insert(31, row(31, 1, 999).1);
        watch(&mut seen, &table, &tabs, &|id| o.contains(id), 220);
        assert!(!seen.contains_key(&12) && !seen.contains_key(&31));
        // An orphan back under a tab isn't one anymore.
        table.insert(21, row(21, 13, 5).1);
        watch(&mut seen, &table, &tabs, &|id| o.contains(id), 230);
        assert_eq!(seen[&21].orphaned, None);
    }

    #[test]
    fn who_opened_an_orphans_tab() {
        assert!(!stops_orphans(None));
        assert!(!stops_orphans(Some(&Actor::human())));
        assert!(!stops_orphans(Some(&Actor { via: Some("peer".into()), ..Actor::human() })));
        assert!(stops_orphans(Some(&Actor { kind: ActorKind::Agent, ..Actor::human() })));
        assert!(stops_orphans(Some(&Actor { kind: ActorKind::Trigger, ..Actor::human() })));
        assert!(stops_orphans(Some(&Actor::system())));
        assert_eq!(opener(Some(&Actor { kind: ActorKind::Agent, client: Some("tb".into()), ..Actor::human() })), "tb (outside midna) opened it");
        assert_eq!(ports_label(&[5173, 8080]), "ports 5173, 8080");
    }

    /// Scheduling priority `ps` reports (background mode drops it to 4).
    #[cfg(target_os = "macos")]
    fn pri(pid: i32) -> i32 {
        let o = Command::new("ps").args(["-o", "pri=", "-p", &pid.to_string()]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().parse().unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn background_mode_skips_the_agent_and_comes_back_out() {
        // Started outside this test's process tree: the midna these tests run in puts a busy
        // Mac's agent terminals into background mode, and this test's own processes with them.
        let out = Command::new("/bin/sh").args(["-c", "/bin/sh -c 'sleep 30 & wait' >/dev/null 2>&1 & echo $!"]).output().unwrap();
        let root: i32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let child = loop {
            let t = procs::table();
            if let Some(p) = procs::descendants(&t, root).into_iter().find(|&p| p != root) {
                break p;
            }
            std::thread::yield_now();
        };
        // Either may have started in background mode, inherited from this test.
        procs::set_background(root, false);
        procs::set_background(child, false);
        let table = procs::table();
        let chain = agent_chain(&table, root, (root, table[&root].start)).unwrap();
        assert_eq!(chain, vec![root]);
        assert_eq!(set_tree_background(&table, root, &chain, true), 1);
        assert!(pri(child) <= 4 && pri(root) > 4, "child {} root {}", pri(child), pri(root));
        set_tree_background(&table, root, &[], false);
        assert!(pri(child) > 4, "{}", pri(child));
        // An agent outside the terminal's tree, or a reused pid, isn't one of its processes.
        assert!(agent_chain(&table, root, (std::process::id() as i32, 0)).is_none());
        assert!(agent_chain(&table, root, (root, table[&root].start + 1)).is_none());
        // launchd reaps the shell once its sleep is gone.
        terminate(&[child, root]);
    }
}
