//! Linked git worktrees agents leave behind (Claude's `isolation: worktree` subagents make one
//! per task, each with its own multi-GB `target/` or `node_modules/`).
//!
//! midnad watches the repos its terminals and projects are in. Every TICK it lists their
//! worktrees and notes the ones in use (a terminal's folder or any process's working folder
//! inside). A worktree is removed (`git worktree remove`, never forced; the branch stays) once
//! - it has been idle `worktrees.auto_clean_hours`: no use seen, and its HEAD, index and reflog
//!   untouched for that long;
//! - no terminal and no process is in it;
//! - it has no uncommitted changes to tracked files (git itself refuses untracked files);
//! - it isn't locked, or its lock names a pid that is gone (Claude Code locks an agent's
//!   worktree as `claude agent <name> (pid N …)` and leaves the lock when it dies).
//!
//! Book-keeping lives in `MIDNA_HOME/worktrees.json` (repos, last time each was seen in use).
use crate::daemon::Daemon;
use crate::git::run_cmd;
use crate::procs;
use midna_proto::system::{self as sys, WorktreeFailure, WorktreeInfo};
use midna_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const TICK: Duration = Duration::from_secs(10 * 60);
const FIRST_TICK: Duration = Duration::from_secs(90);
const GIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Runtime {
    book: Mutex<Book>,
    /// Main checkout -> when [`freshen_main_checkout`] last fetched it. Its lock also runs one
    /// freshen at a time.
    fetched: Mutex<BTreeMap<String, std::time::Instant>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    repos: BTreeSet<String>,
    /// Worktree path -> unix time it was last seen in use.
    #[serde(default)]
    seen: BTreeMap<String, i64>,
    /// Removals git refused, so the log says so once.
    #[serde(default)]
    refused: BTreeMap<String, String>,
    #[serde(skip)]
    loaded: bool,
}

impl Runtime {
    fn book(&self, home: &Path) -> MutexGuard<'_, Book> {
        let mut b = self.book.lock().unwrap_or_else(|e| e.into_inner());
        if !b.loaded {
            *b = std::fs::read(file(home)).ok().and_then(|v| serde_json::from_slice(&v).ok()).unwrap_or_default();
            b.loaded = true;
        }
        b
    }
}

fn file(home: &Path) -> PathBuf {
    home.join("worktrees.json")
}

fn save(home: &Path, b: &Book) {
    if let Ok(v) = serde_json::to_vec_pretty(b) {
        let tmp = file(home).with_extension("json.tmp");
        if std::fs::write(&tmp, v).is_ok() {
            let _ = std::fs::rename(tmp, file(home));
        }
    }
}

fn log(msg: &str) {
    eprintln!("midnad[{}]: {msg}", std::process::id());
}

pub fn start(d: &Arc<Daemon>) {
    let w = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("worktrees".into()).spawn(move || {
        std::thread::sleep(FIRST_TICK);
        loop {
            let Some(d) = w.upgrade() else { return };
            if d.shutting_down.load(Ordering::Relaxed) {
                return;
            }
            let hours = auto_clean_hours(&d);
            let r = scan(&d, None);
            if hours > 0 {
                remove(&d, &r, |w| w.removable, "auto_clean");
            }
            drop(d);
            std::thread::sleep(TICK);
        }
    });
}

fn auto_clean_hours(d: &Daemon) -> u32 {
    d.setting("worktrees.auto_clean_hours").as_i64().unwrap_or(24).max(0) as u32
}

// ------------------------------------------------------------------ git

fn git(cwd: &str, args: &[&str]) -> Option<String> {
    let mut argv = vec!["git"];
    argv.extend_from_slice(args);
    run_cmd(&argv, cwd, GIT, None, &[])
}

/// A `git worktree list --porcelain` entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub path: String,
    pub branch: String,
    pub locked: Option<String>,
    pub bare: bool,
}

pub fn parse_list(out: &str) -> Vec<Entry> {
    let mut v: Vec<Entry> = vec![];
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            v.push(Entry { path: paths::native(p), ..Default::default() });
        } else if let Some(e) = v.last_mut() {
            if let Some(b) = line.strip_prefix("branch ") {
                e.branch = b.trim_start_matches("refs/heads/").to_string();
            } else if line == "locked" {
                e.locked = Some(String::new());
            } else if let Some(r) = line.strip_prefix("locked ") {
                e.locked = Some(r.to_string());
            } else if line == "bare" {
                e.bare = true;
            }
        }
    }
    v
}

/// The main checkout of the repo `cwd` is in (None outside git or in a bare repo).
pub fn main_checkout(cwd: &str) -> Option<String> {
    let out = git(cwd, &["worktree", "list", "--porcelain"])?;
    parse_list(&out).into_iter().next().filter(|e| !e.bare).map(|e| e.path)
}

/// The repo `path` is in's main checkout, never a linked worktree (those belong to agents and
/// tasks), whatever branch each has out. Nothing is checked out. `path`'s folder inside its
/// checkout carries over when the main checkout has it too. None outside git or in a bare repo.
pub fn main_checkout_folder(path: &str) -> Option<String> {
    let main = main_checkout(path)?;
    let top = git(path, &["rev-parse", "--show-toplevel"]);
    // git prints real paths (/private/tmp for /tmp).
    let real = midna_proto::paths::canonical(path).ok()?;
    let sub = top.and_then(|t| real.strip_prefix(t.trim()).ok().map(Path::to_path_buf)).filter(|r| !r.as_os_str().is_empty());
    let nested = sub.map(|r| Path::new(&main).join(r)).filter(|p| p.is_dir());
    Some(nested.map(|p| p.to_string_lossy().into_owned()).unwrap_or(main))
}

/// How long a fetch of origin's default branch may take before the tab opens without it.
const FETCH: Duration = Duration::from_secs(4);
/// A repo fetched this recently isn't fetched again for the next tab.
const REFETCH: Duration = Duration::from_secs(30);

/// `projects.switch_to_main`: a new tab is about to open in `cwd`. When that is the repo's main
/// checkout (never a linked worktree, those are agents'), fetch origin's default branch (short
/// timeout; a failure just goes on) and bring the checkout onto a current default branch:
/// - no checkout has it out: move the branch ref forward (fast-forward only);
/// - a linked worktree has it out: leave everything as it is;
/// - nothing works in the main checkout (no agent Working or NeedsYou or with background work
///   in flight, no command running in a shell there): `git switch` it to the default branch when its tree is clean, then
///   `git merge --ff-only` when its tracked files are clean and no merge, rebase or cherry-pick
///   is under way.
///
/// Quiet: whatever it skips, the tab opens as it is. Some(branch) when it switched.
pub fn freshen_main_checkout(d: &Daemon, cwd: &str) -> Option<String> {
    // One at a time: two quick ⌘T's would race on the index and fetch twice.
    let mut fetched = d.worktrees.fetched.lock().unwrap_or_else(|e| e.into_inner());
    let list = parse_list(&git(cwd, &["worktree", "list", "--porcelain"])?);
    let real = |p: &str| std::fs::canonicalize(p).ok();
    let main = list.first().filter(|e| !e.bare)?.clone();
    let main_real = real(&main.path)?;
    let others: Vec<PathBuf> = list[1..].iter().filter_map(|e| real(&e.path)).collect();
    let in_main = |p: &Path| p.starts_with(&main_real) && !others.iter().any(|o| p.starts_with(o));
    if !in_main(&real(cwd)?) {
        return None;
    }
    let origin = git(&main.path, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]);
    let has = |r: &str| git(&main.path, &["rev-parse", "--verify", "--quiet", r]).is_some();
    let branch = default_branch(origin.as_deref().map(str::trim), |b| has(&format!("refs/heads/{b}")))?;
    let due = fetched.get(&main.path).is_none_or(|t| t.elapsed() >= REFETCH);
    if due {
        let env = [("GIT_TERMINAL_PROMPT".to_string(), "0".to_string())];
        let _ = run_cmd(&["git", "fetch", "--quiet", "--no-tags", "origin", &branch], &main.path, FETCH, None, &env);
        fetched.insert(main.path.clone(), std::time::Instant::now());
    }
    let upstream = format!("refs/remotes/origin/{branch}");
    let upstream = has(&upstream).then_some(upstream);
    match list.iter().position(|e| e.branch == branch) {
        None => {
            if let Some(up) = &upstream {
                fast_forward_ref(&main.path, &branch, up);
            }
        }
        Some(0) => {}
        Some(_) => return None,
    }
    let busy = {
        let core = d.core();
        core.state
            .sessions
            .iter()
            .filter_map(|s| core.rt.get(&s.id).map(|r| (s, r)))
            .filter(|(s, r)| real(&crate::git::work_cwd(s, Some(r.pid))).is_some_and(|c| in_main(&c)))
            .any(|(s, r)| {
                let fg = foreground(r);
                // An agent typed at a shell's prompt (the hooks report it) is that shell's foreground.
                let fg_agent = s.agent_info.is_some() && fg > 0 && crate::procs::command_line(fg).is_some_and(|c| is_agent_command(&c));
                let in_flight = s.agent_info.as_ref().is_some_and(|i| !i.in_flight().is_empty());
                holds_checkout(s.status.state, in_flight, runs_a_command(s.kind, s.agent.is_some() || fg_agent, fg, r.pid))
            })
    };
    if busy {
        return None;
    }
    let mut switched = None;
    if main.branch != branch {
        let clean = git(&main.path, &["status", "--porcelain"]).is_some_and(|s| s.trim().is_empty());
        if main.branch.is_empty() || !clean || git(&main.path, &["switch", "--quiet", &branch]).is_none() {
            return None;
        }
        switched = Some(branch.clone());
    }
    if let Some(up) = &upstream {
        fast_forward_checkout(&main.path, up);
    }
    switched
}

/// The repo's default branch, when it is a local branch (`has`): origin's HEAD branch when known
/// (`origin_head` is `origin/<branch>`), else main, else master.
fn default_branch(origin_head: Option<&str>, has: impl Fn(&str) -> bool) -> Option<String> {
    match origin_head.and_then(|o| o.strip_prefix("origin/")) {
        Some(b) => has(b).then(|| b.to_string()),
        None => ["main", "master"].into_iter().find(|b| has(b)).map(str::to_string),
    }
}

/// Whether a live terminal in the main checkout keeps midna from switching or fast-forwarding
/// it: an agent mid-turn (Working, or NeedsYou: a pending approval or question is still part of
/// the turn), an agent's background work still running after its turn (`in_flight`: shells,
/// subagents), or a command running in it ([`runs_a_command`]). Idle shells and idle, done or
/// failed agents with nothing in flight don't.
fn holds_checkout(state: StatusState, in_flight: bool, runs_a_command: bool) -> bool {
    matches!(state, StatusState::Working | StatusState::NeedsYou) || in_flight || runs_a_command
}

/// Whether a command line runs Claude Code or Codex: their own binary, or node running their package.
fn is_agent_command(cmd: &str) -> bool {
    #[cfg(windows)]
    let cmd = &windows_command(cmd);
    let mut words = cmd.split_whitespace();
    let Some(bin) = words.next() else { return false };
    let base = bin.rsplit('/').next().unwrap_or(bin);
    if matches!(base, "claude" | "codex") {
        return true;
    }
    matches!(base, "node" | "bun") && words.next().is_some_and(|w| w.contains("/@anthropic-ai/claude-code/") || w.contains("/@openai/codex/"))
}

/// A Windows command line as [`is_agent_command`] reads one: `/` for `\`, and the program without
/// its quotes, folder or `.exe`.
#[cfg(any(windows, test))]
fn windows_command(cmd: &str) -> String {
    let cmd = cmd.trim().replace('\\', "/");
    let (bin, rest) = match cmd.strip_prefix('"').and_then(|c| c.split_once('"')) {
        Some(quoted) => quoted,
        None => cmd.split_once(' ').unwrap_or((&cmd, "")),
    };
    let base = bin.rsplit('/').next().unwrap_or(bin).to_ascii_lowercase();
    format!("{} {}", base.strip_suffix(".exe").unwrap_or(&base), rest.trim())
}

/// The process group in a terminal's foreground; its shell's at a prompt, 0 when not known.
#[cfg(unix)]
fn foreground(rt: &crate::term::RtHandle) -> i32 {
    rt.fd.foreground_group().unwrap_or(0)
}

/// Windows has no foreground group: a shell waits for what it runs, so it's the newest process
/// the shell started, else the shell.
#[cfg(windows)]
fn foreground(rt: &crate::term::RtHandle) -> i32 {
    // A process keeps its parent's pid after the parent is gone, and the pid may be reused.
    let since = crate::procs::start_time(rt.pid).unwrap_or(i64::MAX);
    crate::procs::snapshot()
        .into_iter()
        .filter(|(_, (ppid, name))| *ppid == rt.pid && !name.eq_ignore_ascii_case("conhost"))
        .filter_map(|(pid, _)| crate::procs::start_time(pid).filter(|&s| s >= since).map(|s| (s, pid)))
        .max()
        .map_or(rt.pid, |(_, pid)| pid)
}

/// Whether a terminal runs something other than a shell at its prompt: a command in a shell's
/// foreground (`fg`, the tty's foreground process group, isn't the shell `pid`), or a monitor's
/// own command. An agent's status says whether it works, so its process doesn't count.
fn runs_a_command(kind: SessionKind, agent: bool, fg: i32, pid: i32) -> bool {
    match kind {
        _ if agent => false,
        SessionKind::Agent => false,
        SessionKind::Monitor => true,
        SessionKind::Shell => fg > 0 && fg != pid,
    }
}

/// Move `refs/heads/<branch>` (out in no checkout) up to `upstream` when that is a fast-forward.
fn fast_forward_ref(repo: &str, branch: &str, upstream: &str) -> bool {
    let local = format!("refs/heads/{branch}");
    let (Some(old), Some(new)) = (git(repo, &["rev-parse", "--verify", "--quiet", &local]), git(repo, &["rev-parse", "--verify", "--quiet", upstream])) else { return false };
    let (old, new) = (old.trim(), new.trim());
    if old == new || git(repo, &["merge-base", "--is-ancestor", old, new]).is_none() {
        return false;
    }
    git(repo, &["update-ref", "-m", &format!("midna: fast-forward to {upstream}"), &local, new, old]).is_some()
}

/// `git merge --ff-only upstream` in `checkout` when its tracked files are clean and no merge,
/// rebase, cherry-pick or revert is under way. Untracked files it would overwrite make git refuse.
fn fast_forward_checkout(checkout: &str, upstream: &str) -> bool {
    let clean = git(checkout, &["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| s.trim().is_empty());
    let Some(dir) = git(checkout, &["rev-parse", "--absolute-git-dir"]) else { return false };
    let dir = Path::new(dir.trim());
    let under_way = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"].iter().any(|f| dir.join(f).exists());
    clean && !under_way && git(checkout, &["merge", "--ff-only", "--quiet", upstream]).is_some()
}

/// Newest mtime (unix) of the worktree's own git files: HEAD moves on checkout/commit, the index
/// on add/status, the reflog on every ref change.
fn git_activity(path: &str) -> Option<i64> {
    let dotgit = std::fs::read_to_string(Path::new(path).join(".git")).ok()?;
    let gitdir = dotgit.trim().strip_prefix("gitdir: ")?;
    let gitdir = if Path::new(gitdir).is_absolute() { PathBuf::from(gitdir) } else { Path::new(path).join(gitdir) };
    ["HEAD", "index", "logs/HEAD"]
        .iter()
        .chain(std::iter::once(&"."))
        .filter_map(|f| std::fs::metadata(gitdir.join(f)).ok()?.modified().ok())
        .chain(std::fs::metadata(path).ok().and_then(|m| m.modified().ok()))
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .max()
}

fn pid_alive(pid: i32) -> bool {
    crate::sys::alive(pid)
}

// ------------------------------------------------------------------ scan

/// Every tracked worktree with what keeps it (or not). `only_repo` (a folder in the repo or one
/// of its worktrees) limits it to that repo.
fn scan(d: &Daemon, only_repo: Option<&str>) -> Vec<WorktreeInfo> {
    let only_repo = only_repo.map(|f| main_checkout(f).unwrap_or_else(|| f.to_string()));
    let hours = auto_clean_hours(d);
    let (folders, terminals): (Vec<String>, Vec<(Id, String)>) = {
        let core = d.core();
        let live: BTreeSet<Id> = core.rt.keys().cloned().collect();
        let terminals: Vec<(Id, String)> = core.state.sessions.iter().filter(|s| live.contains(&s.id)).map(|s| (s.id.clone(), s.cwd.clone())).collect();
        let mut folders: Vec<String> = terminals.iter().map(|(_, c)| c.clone()).collect();
        folders.extend(core.state.projects.iter().map(|p| p.path.clone()));
        (folders, terminals)
    };
    // Terminal folders and projects name the repos to watch.
    let known: BTreeSet<String> = d.worktrees.book(&d.cfg.home).repos.clone();
    let mut found = BTreeSet::new();
    for f in folders.iter().filter(|f| !f.is_empty() && Path::new(f).is_dir()) {
        if !known.iter().any(|r| sys::path_within(f, r)) && let Some(main) = main_checkout(f) {
            found.insert(main);
        }
    }
    let process_cwds: Vec<String> = procs::all_pids().into_iter().filter(|&p| p > 0).filter_map(procs::cwd).collect();
    let now = time::now_unix();
    let mut out = vec![];
    let mut book = d.worktrees.book(&d.cfg.home);
    book.repos.extend(found);
    let repos: Vec<String> = book.repos.iter().filter(|r| only_repo.as_ref().is_none_or(|o| o == *r)).cloned().collect();
    drop(book);
    for repo in repos {
        let Some(list) = git(&repo, &["worktree", "list", "--porcelain"]) else {
            if !Path::new(&repo).is_dir() {
                d.worktrees.book(&d.cfg.home).repos.remove(&repo);
            }
            continue;
        };
        for e in parse_list(&list).into_iter().skip(1) {
            let mut w = WorktreeInfo { path: e.path.clone(), repo: repo.clone(), branch: e.branch.clone(), ..Default::default() };
            w.terminals = terminals.iter().filter(|(_, c)| sys::path_within(c, &e.path)).map(|(id, _)| id.clone()).collect();
            w.processes = process_cwds.iter().filter(|c| sys::path_within(c, &e.path)).count() as u32;
            let in_use = !w.terminals.is_empty() || w.processes > 0;
            let seen = {
                let mut book = d.worktrees.book(&d.cfg.home);
                if in_use {
                    book.seen.insert(e.path.clone(), now);
                }
                book.seen.get(&e.path).copied()
            };
            let exists = Path::new(&e.path).is_dir();
            let last = seen.into_iter().chain(git_activity(&e.path)).max();
            w.last_active_at = last.map(time::format_unix);
            w.idle_hours = last.map(|t| ((now - t).max(0) as f64 / 3600. * 10.).round() / 10.).unwrap_or(0.);
            w.lock_reason = e.locked.clone().filter(|r| !r.is_empty());
            let live_lock = e.locked.as_deref().is_some_and(|r| sys::lock_pid(r).is_none_or(pid_alive));
            w.locked = e.locked.is_some();
            w.dirty = exists && git(&e.path, &["status", "--porcelain", "--untracked-files=no"]).is_none_or(|s| !s.trim().is_empty());
            w.keep_because = if !exists {
                Some("its folder is gone (git worktree prune clears it)".into())
            } else if !w.terminals.is_empty() {
                Some(format!("{} terminal(s) are in it", w.terminals.len()))
            } else if w.processes > 0 {
                Some(format!("{} process(es) are working in it", w.processes))
            } else if live_lock {
                Some(format!("it is locked ({})", w.lock_reason.as_deref().unwrap_or("no reason given")))
            } else if w.dirty {
                Some("it has uncommitted changes".into())
            } else if hours == 0 {
                Some("worktrees.auto_clean_hours is 0".into())
            } else if last.is_none() || w.idle_hours < hours as f64 {
                Some(format!("it was used {:.1}h ago (removed after {hours}h idle)", w.idle_hours))
            } else {
                None
            };
            w.removable = w.keep_because.is_none();
            out.push(w);
        }
    }
    let book = d.worktrees.book(&d.cfg.home);
    save(&d.cfg.home, &book);
    out
}

/// Remove the worktrees `pick` chooses (dry_run: none); report what went and what git refused.
fn remove(d: &Daemon, list: &[WorktreeInfo], pick: impl Fn(&WorktreeInfo) -> bool, by: &str) -> (Vec<WorktreeInfo>, Vec<WorktreeFailure>) {
    let (mut removed, mut failed) = (vec![], vec![]);
    for w in list.iter().filter(|w| pick(w)) {
        if w.locked {
            // Only stale locks get here (a live one keeps the worktree).
            let _ = git(&w.repo, &["worktree", "unlock", &w.path]);
        }
        let out = std::process::Command::new("git")
            .args(["worktree", "remove", &w.path])
            .current_dir(&w.repo)
            .stdin(std::process::Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                log(&format!("removed worktree {} ({}, idle {:.1}h)", w.path, w.branch, w.idle_hours));
                d.emit(kinds::WORKTREE_REMOVED, Actor::system(), None, None, json!({ "path": w.path, "repo": w.repo, "branch": w.branch, "idle_hours": w.idle_hours, "by": by }));
                let mut book = d.worktrees.book(&d.cfg.home);
                book.seen.remove(&w.path);
                book.refused.remove(&w.path);
                removed.push(w.clone());
            }
            other => {
                let error = match other {
                    Ok(o) => String::from_utf8_lossy(&o.stderr).trim().to_string(),
                    Err(e) => e.to_string(),
                };
                if w.locked {
                    let _ = git(&w.repo, &["worktree", "lock", "--reason", w.lock_reason.as_deref().unwrap_or(""), &w.path]);
                }
                let mut book = d.worktrees.book(&d.cfg.home);
                if book.refused.get(&w.path) != Some(&error) {
                    log(&format!("kept worktree {}: git worktree remove said: {error}", w.path));
                    book.refused.insert(w.path.clone(), error.clone());
                }
                failed.push(WorktreeFailure { path: w.path.clone(), error });
            }
        }
    }
    let book = d.worktrees.book(&d.cfg.home);
    save(&d.cfg.home, &book);
    (removed, failed)
}

// ------------------------------------------------------------------ rpc

pub fn list(d: &Daemon, p: WorktreesListParams) -> Result<Value, RpcError> {
    let worktrees = scan(d, p.repo.as_deref());
    let repos = d.worktrees.book(&d.cfg.home).repos.iter().cloned().collect();
    Ok(json!(WorktreesList { worktrees, auto_clean_hours: auto_clean_hours(d), repos }))
}

pub fn clean(d: &Daemon, p: WorktreesCleanParams) -> Result<Value, RpcError> {
    let path = p.path.as_deref().map(|s| paths::trim_end_sep(s).to_string());
    let list = scan(d, None);
    if let Some(path) = &path
        && !list.iter().any(|w| paths::same_path(&w.path, path))
    {
        return Err(RpcError::not_found(format!("{path} isn't a linked worktree of a repo midna watches (`midna worktrees` lists them)")));
    }
    // ignore_idle waives only the idle rule (and auto-clean being off); terminals, processes,
    // live locks and uncommitted work still keep a worktree.
    let pick = |w: &WorktreeInfo| {
        let chosen = path.as_ref().is_none_or(|p| paths::same_path(&w.path, p));
        let idle_only = w.keep_because.as_deref().is_some_and(|k| k.starts_with("it was used") || k.starts_with("worktrees.auto_clean_hours"));
        chosen && (w.removable || (p.ignore_idle && idle_only))
    };
    if p.dry_run {
        let removed = list.iter().filter(|w| pick(w)).cloned().collect();
        return Ok(json!(WorktreesCleanResult { dry_run: true, removed, failed: vec![] }));
    }
    let (removed, failed) = remove(d, &list, pick, "worktrees.clean");
    Ok(json!(WorktreesCleanResult { dry_run: false, removed, failed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain() {
        let out = "worktree /r\nHEAD abc\nbranch refs/heads/main\n\nworktree /r/.claude/worktrees/agent-a\nHEAD def\nbranch refs/heads/worktree-agent-a\nlocked claude agent agent-a (pid 79735 start Fri Oct  9 02:01:00 2026)\n\nworktree /r2\nHEAD 123\ndetached\nlocked\n";
        let v = parse_list(out);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].path.as_str(), v[0].branch.as_str(), v[0].locked.is_none()), ("/r", "main", true));
        assert_eq!(v[1].branch, "worktree-agent-a");
        assert_eq!(sys::lock_pid(v[1].locked.as_deref().unwrap()), Some(79735));
        assert_eq!(v[2].locked.as_deref(), Some(""));
    }

    #[test]
    fn default_branch_prefers_origins_head() {
        let all = |_: &str| true;
        assert_eq!(default_branch(None, all).as_deref(), Some("main"));
        assert_eq!(default_branch(None, |b| b == "master").as_deref(), Some("master"));
        assert_eq!(default_branch(Some("origin/develop"), all).as_deref(), Some("develop"));
        // origin's HEAD isn't a local branch: none, even with main there.
        assert_eq!(default_branch(Some("origin/develop"), |b| b == "main"), None);
        assert_eq!(default_branch(None, |_| false), None);
    }

    #[test]
    fn only_a_mid_turn_agent_or_a_running_command_holds_the_checkout() {
        use StatusState::*;
        assert!(holds_checkout(Working, false, false));
        assert!(holds_checkout(NeedsYou, false, false));
        for s in [Idle, Done, Failed, Exited] {
            assert!(!holds_checkout(s, false, false), "{s:?}");
            assert!(holds_checkout(s, true, false), "{s:?} with background work in flight");
            assert!(holds_checkout(s, false, true), "{s:?} with a command running");
        }
        // A shell at its prompt is its tty's foreground; vim or a dev server in it isn't.
        assert!(!runs_a_command(SessionKind::Shell, false, 100, 100));
        assert!(runs_a_command(SessionKind::Shell, false, 200, 100));
        assert!(!runs_a_command(SessionKind::Shell, false, -1, 100));
        assert!(runs_a_command(SessionKind::Monitor, false, 100, 100));
        // An agent's process (or one adopted in a shell) answers through its status instead.
        assert!(!runs_a_command(SessionKind::Agent, true, 200, 100));
        assert!(!runs_a_command(SessionKind::Shell, true, 200, 100));
    }

    #[test]
    fn agent_commands() {
        for c in ["claude", "/Users/me/.local/bin/claude --resume abc", "codex resume x", "node /opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/cli.js", "node /usr/lib/node_modules/@openai/codex/bin/codex.js"] {
            assert!(is_agent_command(c), "{c}");
        }
        for c in [r#""C:\Users\Me Too\.local\bin\claude.exe" --resume abc"#, r"C:\bin\Codex.EXE", r#""C:\Program Files\nodejs\node.exe" "C:\npm\node_modules\@anthropic-ai\claude-code\cli.js""#] {
            assert!(is_agent_command(&windows_command(c)), "{c}");
        }
        assert!(!is_agent_command(&windows_command(r"C:\claude\vim.exe claude.md")));
        for c in ["vim claude.md", "npm run dev", "cargo test -p claude", "less /tmp/codex"] {
            assert!(!is_agent_command(c), "{c}");
        }
    }

    /// A repo with a commit on main, cloned; `ahead` puts `n` new commits on the origin's main.
    struct Repos {
        dir: PathBuf,
    }

    impl Repos {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("midna-ff-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("origin")).unwrap();
            let r = Repos { dir };
            r.git("origin", &["init", "-q", "-b", "main"]);
            r.commit("origin", "a");
            r.git(".", &["clone", "-q", "origin", "clone"]);
            r
        }
        fn path(&self, sub: &str) -> String {
            self.dir.join(sub).to_string_lossy().into_owned()
        }
        fn git(&self, sub: &str, args: &[&str]) -> String {
            let out = std::process::Command::new("git").args(args).current_dir(self.dir.join(sub)).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        }
        fn commit(&self, sub: &str, file: &str) {
            std::fs::write(self.dir.join(sub).join(file), file).unwrap();
            self.git(sub, &["add", "."]);
            self.git(sub, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", file]);
        }
        fn ahead(&self) {
            self.commit("origin", "b");
            self.git("clone", &["fetch", "-q", "origin"]);
        }
        fn rev(&self, r: &str) -> String {
            self.git("clone", &["rev-parse", r])
        }
    }

    impl Drop for Repos {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn fast_forward_ref_moves_a_branch_no_checkout_has_out() {
        let r = Repos::new("ref");
        r.git("clone", &["switch", "-q", "-c", "feat"]);
        r.ahead();
        assert!(fast_forward_ref(&r.path("clone"), "main", "refs/remotes/origin/main"));
        assert_eq!(r.rev("main"), r.rev("origin/main"));
        assert_eq!(r.git("clone", &["branch", "--show-current"]), "feat");
        // Up to date: nothing to do.
        assert!(!fast_forward_ref(&r.path("clone"), "main", "refs/remotes/origin/main"));
    }

    #[test]
    fn fast_forward_ref_never_moves_a_diverged_branch() {
        let r = Repos::new("ref-diverged");
        r.git("clone", &["switch", "-q", "-c", "feat"]);
        r.git("clone", &["switch", "-q", "main"]);
        r.commit("clone", "local");
        r.git("clone", &["switch", "-q", "feat"]);
        r.ahead();
        let before = r.rev("main");
        assert!(!fast_forward_ref(&r.path("clone"), "main", "refs/remotes/origin/main"));
        assert_eq!(r.rev("main"), before);
    }

    #[test]
    fn fast_forward_checkout_merges_in_place_when_clean() {
        let r = Repos::new("in-place");
        r.ahead();
        std::fs::write(r.dir.join("clone/untracked"), "x").unwrap();
        assert!(fast_forward_checkout(&r.path("clone"), "refs/remotes/origin/main"));
        assert_eq!(r.rev("HEAD"), r.rev("origin/main"));
        assert!(r.dir.join("clone/b").exists());
    }

    #[test]
    fn fast_forward_checkout_skips_dirty_diverged_and_mid_merge() {
        // Uncommitted changes to a tracked file.
        let r = Repos::new("dirty");
        r.ahead();
        let before = r.rev("HEAD");
        std::fs::write(r.dir.join("clone/a"), "changed").unwrap();
        assert!(!fast_forward_checkout(&r.path("clone"), "refs/remotes/origin/main"));
        assert_eq!(r.rev("HEAD"), before);
        assert_eq!(std::fs::read_to_string(r.dir.join("clone/a")).unwrap(), "changed");
        // A local commit origin doesn't have: not a fast-forward.
        let r = Repos::new("diverged");
        r.commit("clone", "local");
        r.ahead();
        let before = r.rev("HEAD");
        assert!(!fast_forward_checkout(&r.path("clone"), "refs/remotes/origin/main"));
        assert_eq!(r.rev("HEAD"), before);
        // A merge under way.
        let r = Repos::new("merging");
        r.ahead();
        let head = r.rev("HEAD");
        std::fs::write(r.dir.join("clone/.git/MERGE_HEAD"), format!("{head}\n")).unwrap();
        assert!(!fast_forward_checkout(&r.path("clone"), "refs/remotes/origin/main"));
        assert_eq!(r.rev("HEAD"), head);
    }
}
