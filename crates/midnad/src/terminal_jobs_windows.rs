//! Which processes came from one of this home's terminals, by a mark they can't take off.
//!
//! A process's parent says little on Windows: a parent that exits leaves its children with a pid
//! that names nobody, and a process may start another outside the terminal's own job (the
//! keeper's allows it, so that `Start-Process` outlives the terminal). So each keeper is put in a
//! second job before it starts its shell, one that doesn't allow leaving: everything the terminal
//! ever starts is in it for good, whoever its parent was and however it was started.
//! `peer_windows.rs` refuses the owner's role to whatever is in one. The jobs end nothing and
//! limit nothing else. One cost: a process that is already out of the terminal's own job (Git Bash
//! starts its programs that way) and asks for CREATE_BREAKAWAY_FROM_JOB gets "access denied", as
//! in any job that doesn't allow it, and has to start its child without.
//!
//! They have names, so that the next midnad of the home finds them, and each keeper holds a
//! handle to its own, because a job's name goes with its last handle, even while processes are
//! still in it.
//!
//! There are a few per home: Windows refuses to put a keeper that is in a job of midnad's own
//! (one started by a program that puts its children in one) in the same job as keepers that
//! aren't in that one.
use midna_pty::client::Launched;
use std::collections::HashMap;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};
use windows_sys::Win32::Foundation::{DuplicateHandle, ERROR_FILE_NOT_FOUND, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, OpenJobObjectW,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const PER_HOME: usize = 4;
/// `JOB_OBJECT_QUERY` and `JOB_OBJECT_ALL_ACCESS` (winnt.h), which windows-sys doesn't have.
const JOB_OBJECT_QUERY: u32 = 0x0004;
const JOB_OBJECT_ALL_ACCESS: u32 = 0x001F_003F;

type Jobs = [Option<OwnedHandle>; PER_HOME];

/// This process's handles to each home's jobs, by the home's hash. (One home, except in tests.)
fn held() -> MutexGuard<'static, HashMap<String, Jobs>> {
    static HELD: OnceLock<Mutex<HashMap<String, Jobs>>> = OnceLock::new();
    HELD.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Open the jobs that `home`'s running terminals are in. midnad does it as it starts, so the
/// names outlive terminals that end before anything asks about them.
pub fn hold(home: &Path) -> io::Result<()> {
    let hash = midna_pty::names::home_hash(home);
    open_all(held().entry(hash.clone()).or_default(), &hash)
}

/// Put a keeper that hasn't started its shell yet in one of `home`'s jobs.
pub(crate) fn admit(home: &Path, keeper: &Launched) -> io::Result<()> {
    let hash = midna_pty::names::home_hash(home);
    let mut held = held();
    let jobs = held.entry(hash.clone()).or_default();
    let process = keeper.process.as_raw_handle();
    open_all(jobs, &hash)?;
    // In one already: midnad itself runs in one of its home's terminals.
    if let Some(job) = which(jobs, process)? {
        return leave_handle(job, process);
    }
    let mut refused = None;
    for (n, slot) in jobs.iter_mut().enumerate() {
        let job = match slot {
            Some(j) => j,
            None => slot.insert(create(&hash, n)?),
        };
        match check(unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) }) {
            Ok(()) => return leave_handle(job, process),
            Err(e) => refused = Some(e),
        }
    }
    Err(io::Error::other(format!("can't put the terminal in its job: {}", refused.unwrap_or_else(|| io::ErrorKind::Other.into()))))
}

/// Did `process` come from one of `home`'s terminals? An error means it can't be told.
pub(crate) fn holds(home: &Path, process: HANDLE) -> io::Result<bool> {
    let hash = midna_pty::names::home_hash(home);
    let mut held = held();
    let jobs = held.entry(hash.clone()).or_default();
    open_all(jobs, &hash)?;
    which(jobs, process).map(|j| j.is_some())
}

fn which(jobs: &Jobs, process: HANDLE) -> io::Result<Option<&OwnedHandle>> {
    for job in jobs.iter().flatten() {
        let mut inside = 0;
        check(unsafe { IsProcessInJob(process, job.as_raw_handle(), &mut inside) })?;
        if inside != 0 {
            return Ok(Some(job));
        }
    }
    Ok(None)
}

fn name(hash: &str, n: usize) -> Vec<u16> {
    format!(r"Local\midna-terminals-{hash}-{n}").encode_utf16().chain([0]).collect()
}

fn open_all(jobs: &mut Jobs, hash: &str) -> io::Result<()> {
    for (n, slot) in jobs.iter_mut().enumerate().filter(|(_, s)| s.is_none()) {
        let h = unsafe { OpenJobObjectW(JOB_OBJECT_ALL_ACCESS, 0, name(hash, n).as_ptr()) };
        if h.is_null() {
            match io::Error::last_os_error() {
                e if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => continue,
                e => return Err(e),
            }
        }
        // SAFETY: just opened, and ours.
        *slot = Some(unlimited(unsafe { OwnedHandle::from_raw_handle(h) })?);
    }
    Ok(())
}

fn create(hash: &str, n: usize) -> io::Result<OwnedHandle> {
    let h = unsafe { CreateJobObjectW(std::ptr::null(), name(hash, n).as_ptr()) };
    if h.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just made, and ours.
    unlimited(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// No limits: above all no JOB_OBJECT_LIMIT_BREAKAWAY_OK, and no ending what's in it when the last
/// handle closes. Set on a job that existed too, in case something else made it first.
fn unlimited(job: OwnedHandle) -> io::Result<OwnedHandle> {
    let info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    check(unsafe { SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of_val(&info) as u32) })?;
    Ok(job)
}

/// Give the keeper a handle of its own to its job, which keeps the name while midnad is away.
fn leave_handle(job: &OwnedHandle, keeper: HANDLE) -> io::Result<()> {
    let mut theirs: HANDLE = std::ptr::null_mut();
    check(unsafe { DuplicateHandle(GetCurrentProcess(), job.as_raw_handle(), keeper, &mut theirs, JOB_OBJECT_QUERY, 0, 0) })
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
