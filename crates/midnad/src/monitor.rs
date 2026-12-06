//! Monitor grants drive the monitoring agent by themselves.
//!
//! A grant (`session.monitor_grant`, from the row's "Monitor other tabs" menu or ⌘K) lets a
//! terminal's agent answer other terminals' prompts and approvals. On its own that agent would
//! never know: the human would have to tell it, and it would build its own polling loop. So
//! midnad does the rest, typing into the terminal through its queue (`queue.rs`) once the
//! agent is ready:
//!
//! - granted: a briefing (keep the other tabs working, what it may answer, until when, how).
//! - every `monitor.check_secs` (and at once on a needs-you item or a status change): what the
//!   other tabs need. A permission prompt or approval in the grant's scope, or an agent tab
//!   that has sat idle, done, exited or failed for `IDLE_FOR` (finished, to close; or stopped
//!   short, to nudge). Each thing goes in one note at most once: an idle tab again only after
//!   it worked in between. Lines gather in a single note waiting in the queue, so a burst wakes
//!   the agent once, and a line goes again when its item is answered or its agent starts
//!   working before the note is typed.
//! - a stale tab the human didn't open (`auto_close.rs`): who opened it and how that tab is
//!   doing, to check it did what it needed and close or keep it. midnad leaves such a tab to
//!   the monitor watching its project, so the line goes again each `terminal.auto_close_after`
//!   it stays unanswered.
//! - revoked or expired: a note that it ended, and the waiting note is dropped.
//!
//! A usage limit stops every agent at once, the monitor's own too: a note typed into it would
//! only fail its turn at once, and the failed tabs each make a line, so the notes would pile
//! in. While Claude's usage says the account is limited (`usage.rs`), or the monitor's own last
//! turn died on a limit (until it resets, or `LIMIT_HOLD` when nothing says when), no note
//! is written and a waiting one is taken back; its lines go in the first note after. A tab whose
//! turn died on a limit is no line either until that limit resets, nor while it waits for
//! `resume.rs` to bring it back.
//!
//! The human's own limits (`monitor-rules.md` in midna's home, a markdown file the human or any
//! agent edits, `midna monitor rules add|remove`) go in the briefing, numbered (`v1`, `v2`…, one
//! more each time the file changes). A note after it only points to them ("Rules unchanged (v3)")
//! and ends in a few words, so a long watch doesn't fill the agent's context with the same block;
//! the rules go in full again, marked as changed, when the file changes, and with the closing
//! line in full after the agent's session compacts, clears or starts over (its `SessionStart`),
//! when the briefing may be gone from its context. With `monitor.approve_human_only` on, the
//! grant also covers approvals that confirm another agent's human-only call (see
//! [`deferred_refusal`]).
//!
//! Only agent terminals get these; a shell with a grant gets nothing typed into it.
use crate::daemon::Daemon;
use midna_proto::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// First line of the note that gathers what other terminals need.
pub const NOTE_HEAD: &str = "[midna monitor] Other tabs need a look:";
const NOTE_FOOT: &str = "Handle each the way your monitor briefing says, then end your turn: midna sends the next note.";
/// The closing line of a note to a monitor that has its briefing in context.
const NOTE_FOOT_SHORT: &str = "Handle each per your briefing, then end your turn.";
/// The file in midna's home that holds the human's rules for monitors (markdown, usually a list).
pub const RULES_FILE: &str = "monitor-rules.md";

/// The human's say over what a monitor does, read when a briefing or note is written.
#[derive(Clone, Debug, Default)]
pub struct Limits {
    /// `monitor-rules.md`: what the monitor may and may not do, in the human's words.
    pub rules: String,
    /// `monitor.approve_human_only`: it may approve approvals that confirm a human-only call.
    pub human_only: bool,
    /// The rules' number: one more each time this daemon reads them changed.
    pub version: u32,
}

impl Limits {
    pub fn read(d: &Daemon) -> Limits {
        let rules = std::fs::read_to_string(d.cfg.home.join(RULES_FILE)).unwrap_or_default().trim().to_string();
        let version = {
            let mut seen = d.monitor.rules.lock().unwrap_or_else(|e| e.into_inner());
            if seen.1 == 0 || seen.0 != rules {
                *seen = (rules.clone(), seen.1 + 1);
            }
            seen.1
        };
        Limits { rules, human_only: d.core().state.setting_bool("monitor.approve_human_only"), version }
    }
}

/// How long an agent tab sits idle before it is a line (not the pause between two turns).
const IDLE_FOR: i64 = 30;
/// How long a terminal whose turn died on a usage limit counts as limited when nothing says when
/// that limit resets (or until a turn of it ends well).
const LIMIT_HOLD: i64 = 15 * 60;

/// What midnad remembers per monitoring terminal (in memory: a restart notes things once more).
#[derive(Default)]
struct Watch {
    /// Keys already put in a note that went out (typed, or removed by the human).
    told: HashSet<String>,
    /// The waiting note, as last written.
    note: Option<Waiting>,
    /// The rules version the agent has in context, from its briefing or a note that went out;
    /// None before the briefing and once its session compacts, clears or starts over.
    rules: Option<u32>,
    /// The briefing's queue id: a session that starts before it is typed still gets it.
    briefing: Option<Id>,
    /// The waiting "you now watch" line, replaced while untyped as the human ticks on.
    rewatch: Option<Id>,
}

/// A note waiting in a monitor's queue.
struct Waiting {
    id: Id,
    keys: Vec<String>,
    /// Its text, to tell whether it needs rewriting.
    text: String,
    /// The rules version it carries in full (or with the full closing line), if it does.
    rules: Option<u32>,
}

impl Watch {
    /// Note `n` went out (typed, or removed by the human): its lines and rules were told.
    fn went_out(&mut self, n: Waiting) {
        self.told.extend(n.keys);
        if n.rules.is_some() {
            self.rules = n.rules;
        }
    }
}

#[derive(Default)]
pub struct Runtime {
    watch: Mutex<HashMap<Id, Watch>>,
    /// The rules as last read and their version (see [`Limits::version`]).
    rules: Mutex<(String, u32)>,
    last_check: Mutex<Option<Instant>>,
    /// Terminals whose last turn died on a usage limit -> until when (unix) they count as limited.
    limited: Mutex<HashMap<Id, i64>>,
}

/// An agent's turn ended (`Stop`, or `StopFailure` with `limit` set when it died on a usage limit,
/// to its reset when known): remember a limited terminal, forget one that ends a turn well.
pub fn on_turn_ended(d: &Daemon, sid: &str, failed: bool, limit: Option<Option<i64>>) {
    let mut limited = d.monitor.limited.lock().unwrap_or_else(|e| e.into_inner());
    match limit {
        Some(reset) => {
            let now = time::now_unix();
            limited.insert(sid.to_string(), reset.filter(|&r| r > now).unwrap_or(now + LIMIT_HOLD));
        }
        None if !failed => {
            limited.remove(sid);
        }
        None => {}
    }
}

/// Whether terminal `sid`'s last turn died on a usage limit that hasn't reset yet.
fn limited(d: &Daemon, sid: &str, now: i64) -> bool {
    d.monitor.limited.lock().unwrap_or_else(|e| e.into_inner()).get(sid).is_some_and(|&until| now < until)
}

/// Whether notes to monitor `m` wait: the account is at its usage limit, or `m` itself is.
fn held(d: &Daemon, m: &str, now: i64) -> bool {
    crate::usage::get(d).claude.is_some_and(|u| u.limited) || limited(d, m, now)
}

/// Terminal `sid`'s agent started a session (`SessionStart`: a compaction, a /clear, a start or
/// resume): its briefing and rules may be gone from its context, so its next note carries them.
pub fn on_session_start(d: &Daemon, sid: &str) {
    {
        let mut watches = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner());
        let Some(w) = watches.get_mut(sid) else { return };
        // The briefing is still to come: it brings the rules.
        if w.briefing.as_deref().is_some_and(|b| waiting(d, sid, b)) {
            return;
        }
        w.briefing = None;
        w.rules = None;
    }
    check(d);
}

pub fn start(d: &Arc<Daemon>) {
    let rx = d.log.listen();
    let w = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("monitor-events".into()).spawn(move || {
        for e in rx {
            let Some(d) = w.upgrade() else { return };
            if !d.shutting_down.load(std::sync::atomic::Ordering::Relaxed) {
                on_event(&d, &e);
            }
        }
    });
    let w = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("monitor-check".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(d) = w.upgrade() else { return };
            if d.shutting_down.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let every = d.core().state.setting_i64("monitor.check_secs");
            let due = {
                let mut last = d.monitor.last_check.lock().unwrap_or_else(|e| e.into_inner());
                let due = every > 0 && last.is_none_or(|t| t.elapsed() >= Duration::from_secs(every as u64));
                if due {
                    *last = Some(Instant::now());
                }
                due
            };
            if due {
                check(&d);
            }
        }
    });
}

pub fn on_event(d: &Daemon, e: &Event) {
    match e.kind.as_str() {
        kinds::SESSION_MONITOR_GRANTED => {
            if let Some(m) = e.session_id.as_deref() {
                if e.data["rewatch"] == true {
                    rewatched(d, m);
                } else {
                    granted(d, m);
                }
            }
        }
        kinds::SESSION_MONITOR_REVOKED => ended(d, e.session_id.as_deref(), "the human revoked it"),
        kinds::SESSION_MONITOR_EXPIRED => ended(d, e.session_id.as_deref(), "its time ran out"),
        kinds::NEEDS_YOU_RAISED | kinds::NEEDS_YOU_RESOLVED | kinds::SESSION_STATUS | kinds::SESSION_CLOSED => check(d),
        kinds::SESSION_CLOSE_KEPT => crate::auto_close::on_event(d, e),
        _ => {}
    }
}

/// The terminal whose live monitor grant watches `project` (not `except` itself), if any: it
/// decides about that project's stale tabs instead of midnad.
pub fn watcher(d: &Daemon, project: &str, except: &str) -> Option<Id> {
    let now = time::now_unix();
    let core = d.core();
    core.state
        .sessions
        .iter()
        .filter(|s| s.id != except && s.agent.is_some() && s.status.state != StatusState::Exited)
        .find(|s| s.monitor_grant.as_ref().is_some_and(|g| g.live_at(now) && g.projects.watches(project)))
        .map(|s| s.id.clone())
}

/// Bring every monitoring terminal's waiting note up to date.
pub fn check(d: &Daemon) {
    let now = time::now_unix();
    let monitors: Vec<(Id, MonitorGrant)> = {
        let core = d.core();
        core.state
            .sessions
            .iter()
            // A failed turn leaves its agent running (and still the monitor): only an exit ends it.
            .filter(|s| s.agent.is_some() && s.status.state != StatusState::Exited)
            .filter_map(|s| s.monitor_grant.as_ref().filter(|g| g.live_at(now)).map(|g| (s.id.clone(), g.clone())))
            .collect()
    };
    {
        let live: HashSet<&Id> = monitors.iter().map(|(m, _)| m).collect();
        d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner()).retain(|m, _| live.contains(m));
        let alive: HashSet<Id> = d.core().state.sessions.iter().map(|s| s.id.clone()).collect();
        d.monitor.limited.lock().unwrap_or_else(|e| e.into_inner()).retain(|s, until| alive.contains(s) && now < *until);
    }
    for (m, grant) in monitors {
        if held(d, &m, now) {
            hold_note(d, &m);
        } else {
            let want = wanted(d, &m, &grant, now);
            sync_note(d, &m, want);
        }
    }
}

/// What terminal `m` should hear about now, as (key, line): only from the projects its grant watches.
fn wanted(d: &Daemon, m: &str, grant: &MonitorGrant, now: i64) -> Vec<(String, String)> {
    // Tabs a usage limit stopped: nothing to nudge until it resets, and resume.rs may bring them back.
    let on_limit: HashSet<Id> = {
        let core = d.core();
        core.state.sessions.iter().filter(|s| limited(d, &s.id, now) || crate::resume::waiting_on_limit(d, &s.id)).map(|s| s.id.clone()).collect()
    };
    let core = d.core();
    let name = |sid: &str| core.state.session(sid).map(|s| format!("{} ({sid})", s.name)).unwrap_or_else(|| sid.to_string());
    // An item with no terminal (or a closed one) belongs to no project: only an all-projects grant sees it.
    let watched = |sid: Option<&str>| match sid.and_then(|sid| core.state.session(sid)) {
        Some(s) => grant.projects.watches(&s.project_id),
        None => grant.projects.is_all(),
    };
    let mut out: Vec<(String, String)> = core
        .state
        .needs_you
        .iter()
        .filter(|n| n.session_id.as_deref() != Some(m) && covers(&core.state, grant.scope, n) && watched(n.session_id.as_deref()))
        .map(|n| {
            let tab = n.session_id.as_deref().and_then(|sid| core.state.session(sid));
            let task = tab.is_some_and(crate::auto_close::is_taskboard);
            (n.id.clone(), item_line(n, &n.session_id.as_deref().map(name).unwrap_or_else(|| "no terminal".into()), task))
        })
        .collect();
    for s in core.state.sessions.iter().filter(|s| s.id != m && s.agent.is_some() && s.queue.is_empty() && !on_limit.contains(&s.id) && grant.projects.watches(&s.project_id)) {
        let stopped = match s.status.state {
            StatusState::Idle => "went idle",
            StatusState::Done => "finished its turn",
            StatusState::Exited => "exited",
            StatusState::Failed => "failed",
            StatusState::Working | StatusState::NeedsYou => continue,
        };
        let Some(since) = time::parse_rfc3339(&s.status.since) else { continue };
        if now - since < IDLE_FOR {
            continue;
        }
        let line = format!("- {} {stopped} at {}: done with its task (close it with `midna close {}`), or stopped short (nudge it)?", name(&s.id), clock(since), s.id);
        out.push((format!("{}@{since}", s.id), line));
    }
    // Stale tabs the human didn't open: midnad leaves them to this monitor (the first one
    // watching their project). Again each span they stay unanswered.
    let after = core.state.setting_i64(crate::auto_close::SETTING);
    let tabs: Vec<Session> = core.state.sessions.iter().filter(|s| s.id != m && grant.projects.watches(&s.project_id)).cloned().collect();
    drop(core);
    for s in tabs {
        let Some(st) = crate::auto_close::stale(d, &s) else { continue };
        if crate::monitor::watcher(d, &s.project_id, &s.id).as_deref() != Some(m) {
            continue;
        }
        let Some(since) = time::parse_rfc3339(&st.since) else { continue };
        let round = (d.clock.awake_secs_since(since) - after).max(0) / after.max(1);
        let core = d.core();
        let line = format!(
            "- {} ({}), {}, is stale: {}. Check it did what it needed, then close it (`midna close {}`) or keep it (`midna close --keep {}`).",
            s.name,
            s.id,
            crate::auto_close::opener_text(&core.state, s.opened_by.as_ref()),
            st.reason,
            s.id,
            s.id
        );
        out.push((format!("stale:{}@{since}#{round}", s.id), line));
    }
    out
}

/// Whether a grant of `scope` may answer `item` (never a question or a folder-trust prompt).
fn covers(state: &crate::state::State, scope: MonitorScope, item: &NeedsYou) -> bool {
    match item.kind {
        NeedsYouKind::PermissionPrompt => scope.covers_prompts() && item.question.is_none() && !crate::trust::is_trust_item(item),
        NeedsYouKind::Approval => scope.covers_approvals() && deferred_refusal(state, &item.id).is_none(),
        _ => false,
    }
}

/// Why a monitor grant may not approve or deny approval `id`, which confirms a human-only call
/// another agent asked for (None when it may, or when `id` is no such approval). Only with
/// `monitor.approve_human_only` on, and never a call about monitor grants or a `monitor.*`
/// setting: a monitor can't lengthen, widen or rewrite its own grant.
pub fn deferred_refusal(state: &crate::state::State, id: &str) -> Option<String> {
    let def = state.deferred.get(id)?;
    if !state.setting_bool("monitor.approve_human_only") {
        return Some("this approval confirms a human-only action; only the human can approve or deny it (unless they turn on monitor.approve_human_only)".into());
    }
    let key = def.params.get("key").and_then(serde_json::Value::as_str).unwrap_or("");
    let about_monitor = def.method.starts_with("session.monitor_") || (def.method.starts_with("settings.") && key.starts_with("monitor."));
    about_monitor.then(|| "an approval about monitor grants or monitor.* settings stays with the human".into())
}

/// A prompt or approval's note line; on a task board tab (`task`), a reminder that the board
/// leaving it for the owner leaves it to the monitor, and that the monitor never denies it.
fn item_line(item: &NeedsYou, tab: &str, task: bool) -> String {
    let what = if item.kind == NeedsYouKind::Approval { "approval" } else { "permission prompt" };
    let first = item.title.lines().next().unwrap_or("");
    let task = if task { TASK_TAB_LINE } else { "" };
    format!("- `{}` {what} in {tab}: {first}{task}", item.id)
}

/// What a note adds to a prompt or approval on a task board tab.
const TASK_TAB_LINE: &str = " (a task tab: when the board leaves it for the owner, answer it in their place once, approving when it's safe, else `midna attention`; never deny it)";

/// A note with `lines` for a monitor that holds rules version `held` (None: nothing it can count
/// on): a pointer when it holds these rules, the rules in full when it doesn't. Also returns the
/// version the note carries in full, if it does.
pub fn note(lines: &[&str], limits: &Limits, held: Option<u32>) -> (String, Option<u32>) {
    let v = limits.version;
    let (rules, foot) = match held {
        Some(h) if h == v && limits.rules.is_empty() => (String::new(), NOTE_FOOT_SHORT),
        Some(h) if h == v => (format!("Rules unchanged (v{v}): `midna monitor rules`\n"), NOTE_FOOT_SHORT),
        Some(_) if limits.rules.is_empty() => (format!("The human's rules for you changed (v{v}): there are none now.\n"), NOTE_FOOT_SHORT),
        Some(_) => (format!("{}\n", rules_line(limits, " changed").unwrap_or_default()), NOTE_FOOT_SHORT),
        None => (rules_line(limits, "").map(|r| format!("{r}\n")).unwrap_or_default(), NOTE_FOOT),
    };
    let full = (held != Some(v)).then_some(v);
    (format!("{NOTE_HEAD}\n{}\n{rules}{foot}", lines.join("\n")), full)
}

/// The human's rules for a note or the briefing (None without any): the file as it is, between a
/// line that says what it is (and its version, after `changed`) and one that says what to do with
/// what it rules out.
fn rules_line(limits: &Limits, changed: &str) -> Option<String> {
    let (r, v) = (limits.rules.as_str(), limits.version);
    (!r.is_empty()).then(|| format!("The human's rules for you{changed} (v{v}), ahead of everything else here (`midna monitor rules`):\n{r}\nWhat they rule out, leave for the human: don't answer or deny it."))
}

/// Rewrite `m`'s waiting note to hold what it wants and wasn't told yet.
fn sync_note(d: &Daemon, m: &str, want: Vec<(String, String)>) {
    let limits = Limits::read(d);
    let mut watches = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner());
    let w = watches.entry(m.to_string()).or_default();
    // The last note went out (or the human removed it): its keys (and rules) were told.
    if let Some(n) = w.note.take() {
        if waiting(d, m, &n.id) {
            w.note = Some(n);
        } else {
            w.went_out(n);
        }
    }
    // Forget what no longer applies, so it can come back (an idle tab after it worked again).
    let current: HashSet<&String> = want.iter().map(|(k, _)| k).collect();
    w.told.retain(|k| current.contains(k));
    let fresh: Vec<&(String, String)> = want.iter().filter(|(k, _)| !w.told.contains(k)).collect();
    let keys: Vec<String> = fresh.iter().map(|(k, _)| k.clone()).collect();
    let lines: Vec<&str> = fresh.iter().map(|(_, l)| l.as_str()).collect();
    let (text, rules) = note(&lines, &limits, w.rules);
    match w.note.take() {
        Some(n) if n.keys == keys && n.text == text => w.note = Some(n),
        Some(n) if keys.is_empty() => {
            let _ = crate::queue::remove(d, m, &n.id, Actor::system());
        }
        Some(n) => {
            let p = QueueUpdateParams { session: Some(m.into()), id: n.id.clone(), text: Some(text.clone()), enter: None, when: None, retry: false };
            match crate::queue::update(d, m, p, Actor::system()) {
                Ok(_) => w.note = Some(Waiting { id: n.id, keys, text, rules }),
                // It started typing meanwhile: those were told; the rest go in a new note.
                Err(_) => {
                    let rest: Vec<usize> = (0..keys.len()).filter(|&i| !n.keys.contains(&keys[i])).collect();
                    w.went_out(n);
                    if !rest.is_empty() {
                        let lines: Vec<&str> = rest.iter().map(|&i| lines[i]).collect();
                        let (text, rules) = note(&lines, &limits, w.rules);
                        if let Ok(q) = queue(d, m, text.clone()) {
                            w.note = Some(Waiting { id: q.id, keys: rest.iter().map(|&i| keys[i].clone()).collect(), text, rules });
                        }
                    }
                }
            }
        }
        None if keys.is_empty() => {}
        None => {
            if let Ok(q) = queue(d, m, text.clone()) {
                w.note = Some(Waiting { id: q.id, keys, text, rules });
            }
        }
    }
}

/// At a usage limit a note only fails `m`'s turn: take the waiting one back, so its lines go in
/// the first note after the limit (what already went out stays told).
fn hold_note(d: &Daemon, m: &str) {
    let mut watches = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = watches.get_mut(m) else { return };
    let Some(n) = w.note.take() else { return };
    if !waiting(d, m, &n.id) || crate::queue::remove(d, m, &n.id, Actor::system()).is_err() {
        w.went_out(n);
    }
}

/// Message `id` is still waiting in `m`'s queue (not typed, not removed).
fn waiting(d: &Daemon, m: &str, id: &str) -> bool {
    d.core().state.session(m).is_some_and(|s| s.queue.iter().any(|q| q.id == id && q.state != QueueState::Sending))
}

fn queue(d: &Daemon, m: &str, text: String) -> Result<QueuedMessage, RpcError> {
    crate::queue::add(d, m, text, true, vec![], SendWhen::Idle, None, Actor::system(), None)
}

fn drop_note(d: &Daemon, m: &str) {
    let note = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner()).remove(m).and_then(|w| w.note);
    if let Some(n) = note {
        let _ = crate::queue::remove(d, m, &n.id, Actor::system());
    }
}

fn granted(d: &Daemon, m: &str) {
    let Some((grant, is_agent)) = d.core().state.session(m).and_then(|s| Some((s.monitor_grant.clone()?, s.agent.is_some()))) else { return };
    if !is_agent {
        return;
    }
    // A new or changed grant starts over: the briefing goes first, then a fresh note.
    drop_note(d, m);
    let every = d.core().state.setting_i64("monitor.check_secs");
    let limits = Limits::read(d);
    let watched = watched_text(&d.core().state, &grant.projects);
    if let Ok(q) = queue(d, m, briefing(&grant, &watched, every, &limits)) {
        // The notes after it come behind it in the queue, so they can count on its rules.
        let mut watches = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner());
        let w = watches.entry(m.to_string()).or_default();
        (w.rules, w.briefing) = (Some(limits.version), Some(q.id));
    }
    check(d);
}

/// The human changed only which projects a live grant watches: one short line says so (replacing
/// one still waiting), and the note starts over with what the grant now covers.
fn rewatched(d: &Daemon, m: &str) {
    let Some((grant, is_agent)) = d.core().state.session(m).and_then(|s| Some((s.monitor_grant.clone()?, s.agent.is_some()))) else { return };
    if !is_agent {
        return;
    }
    // A briefing still waiting is typed with the old projects: send the whole briefing again.
    let (briefing, old) = {
        let watches = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner());
        let w = watches.get(m);
        (w.and_then(|w| w.briefing.clone()), w.and_then(|w| w.rewatch.clone()))
    };
    if let Some(b) = briefing.filter(|b| waiting(d, m, b)) {
        let _ = crate::queue::remove(d, m, &b, Actor::system());
        return granted(d, m);
    }
    if let Some(o) = old.filter(|o| waiting(d, m, o)) {
        let _ = crate::queue::remove(d, m, &o, Actor::system());
    }
    // The waiting note goes (it may list tabs no longer watched); its rules and what was told stay.
    let note = d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner()).get_mut(m).and_then(|w| w.note.take());
    if let Some(n) = note {
        let _ = crate::queue::remove(d, m, &n.id, Actor::system());
    }
    let watched = watched_text(&d.core().state, &grant.projects);
    let text = format!("[midna monitor] The human changed what you watch: you're now the monitor for {watched}. Leave other tabs to the human; the rest of your briefing stands.");
    if let Ok(q) = queue(d, m, text) {
        d.monitor.watch.lock().unwrap_or_else(|e| e.into_inner()).entry(m.to_string()).or_default().rewatch = Some(q.id);
    }
    check(d);
}

/// Which tabs a grant watches, for the briefing: "the other tabs in every project and the root" or
/// "the other tabs in midna and api (only those projects)".
pub fn watched_text(state: &crate::state::State, projects: &MonitorProjects) -> String {
    let ids = match projects {
        MonitorProjects::All => return "the other tabs in every project and the root".into(),
        MonitorProjects::Only(ids) if ids.is_empty() => return "no tabs yet (the human hasn't picked a project)".into(),
        MonitorProjects::Only(ids) => ids,
    };
    let names: Vec<String> = ids.iter().map(|id| state.project(id).map(|p| p.name.clone()).unwrap_or_else(|| id.clone())).collect();
    let list = match names.as_slice() {
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        [] => String::new(),
    };
    let only = if names.len() == 1 { "only that project" } else { "only those projects" };
    format!("the other tabs in {list} ({only})")
}

/// What the agent is told when the human gives its terminal a grant; `watched` from [`watched_text`].
pub fn briefing(g: &MonitorGrant, watched: &str, check_secs: i64, limits: &Limits) -> String {
    let until = match g.until.as_deref().and_then(time::parse_rfc3339) {
        Some(t) => format!("until {}", clock(t)),
        None => "until the human revokes it".into(),
    };
    let what = match g.scope {
        MonitorScope::All => "permission prompts and approval requests",
        MonitorScope::Prompts => "permission prompts",
        MonitorScope::Approvals => "approval requests",
    };
    let never = if limits.human_only && g.scope.covers_approvals() {
        "- The human also lets you approve (once) or deny approvals that confirm another agent's human-only action; read exactly what it runs (`midna needs get <n_id>`) first.\n\
         - Never yours, grant or not: questions an agent asks the human, folder-trust prompts, anything about monitor grants or monitor.* settings, approving for longer than once, and closing a tab that is working."
    } else {
        "- Never yours, grant or not: questions an agent asks the human, folder-trust prompts, human-only actions, approving for longer than once, and closing a tab that is working."
    };
    let rules = rules_line(limits, "").map(|r| format!("- {r}\n- Later notes only point to these rules (`Rules unchanged (v{})`) and carry them again when they change.\n", limits.version)).unwrap_or_default();
    let when = if check_secs > 0 { format!("checks the other tabs every {check_secs}s and ") } else { String::new() };
    format!(
        "[midna monitor] The human made this terminal the monitor for {watched}, {until}. Your one job: keep the other agents working, and tidy up the tabs that are finished.\n\
         midna {when}types a note here whenever another tab needs you, so don't start a watch loop, Monitor or timer of your own; handle the note, then end your turn.\n\
         - A prompt or approval: you answer it in the human's place. Read all of it (`midna needs get <n_id>`, `midna read <id> --screen`, or `--lines 200` when a command runs past the screen). You may answer their {what}: approve once with `midna approve <n_id>` when it is safe and within what that agent was asked to do, or deny with `--deny`. When it isn't safe or you can't read all of it, raise `midna attention \"<one line>\"` for the human: a prompt left sitting may be denied on its own after a while.\n\
         - Advice that leaves one for the owner or the human because the tab asked them something or waits on them (the task board's `tb monitor advise`: \"the owner answers it\", \"it asked the owner\", status question) means you: answer it once as above. A reason it names that is never yours (below, or a secret) keeps it the human's. Never deny a task tab's prompt (a tab named `T<n> ` or `TB `): approve it once or raise attention.\n\
         - An idle, done, exited or failed agent: read its screen. Stopped short of its task: tell it how to go on with `midna queue add --session <id> \"<text>\"`. Finished (its task submitted, its PR merged, nothing left to do): close it with `midna close <id>`. Asking the human something, or waiting on a time or another tab: leave it.\n\
         {never} More: `midna skill monitor`.\n\
         {rules}- When the grant ends you'll get a note; stop then."
    )
}

fn ended(d: &Daemon, m: Option<&str>, why: &str) {
    let Some(m) = m else { return };
    drop_note(d, m);
    if d.core().state.session(m).is_some_and(|s| s.agent.is_some() && !s.status.state.is_terminal()) {
        let _ = queue(d, m, format!("[midna monitor] Your monitor grant ended ({why}). Stop answering and closing other tabs, and stop any watch you started; what is still waiting goes to the human."));
    }
}

/// "2:00 AM" local, with the weekday when it isn't today.
fn clock(t: i64) -> String {
    let (_, _, day, h, mi, wd) = time::local_parts(t);
    let today = time::local_parts(time::now_unix()).2;
    let (h12, half) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    let wd = if day != today { format!("{} ", ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][wd as usize]) } else { String::new() };
    format!("{wd}{h12}:{mi:02} {half}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(scope: MonitorScope, until: Option<String>) -> MonitorGrant {
        MonitorGrant { scope, projects: MonitorProjects::All, granted_at: time::now_rfc3339(), until }
    }

    #[test]
    fn the_briefing_says_the_job_until_when_and_how_often() {
        let b = briefing(&grant(MonitorScope::Prompts, None), "the other tabs", 30, &Limits::default());
        assert!(b.contains("until the human revokes it") && b.contains("their permission prompts"), "{b}");
        assert!(b.contains("every 30s") && b.contains("don't start a watch loop") && b.contains("midna close <id>"), "{b}");
        let until = time::format_unix(time::now_unix() + 3600);
        let b = briefing(&grant(MonitorScope::All, Some(until)), "the other tabs", 0, &Limits::default());
        assert!(b.contains("prompts and approval requests") && !b.contains("every"), "{b}");
        assert!(b.contains(" AM. ") || b.contains(" PM. "), "{b}");
        assert!(b.contains("human-only actions, approving") && !b.contains("rules"), "{b}");
    }

    #[test]
    fn the_briefing_carries_the_humans_rules_and_human_only_approvals() {
        let limits = Limits { rules: "everything except Slack DMs".into(), human_only: true, version: 2 };
        let b = briefing(&grant(MonitorScope::All, None), "the other tabs", 30, &limits);
        assert!(b.contains("- The human's rules for you (v2), ahead of everything else here (`midna monitor rules`):\neverything except Slack DMs\nWhat they rule out"), "{b}");
        assert!(b.contains("Later notes only point to these rules (`Rules unchanged (v2)`)"), "{b}");
        assert!(b.contains("confirm another agent's human-only action") && b.contains("anything about monitor grants"), "{b}");
        // a prompts-only grant answers no approvals, human-only or not
        let b = briefing(&grant(MonitorScope::Prompts, None), "the other tabs", 30, &limits);
        assert!(!b.contains("confirm another agent's human-only action") && b.contains("human-only actions, approving"), "{b}");
    }

    #[test]
    fn the_briefing_makes_prompts_left_for_the_owner_the_monitors() {
        let b = briefing(&grant(MonitorScope::All, None), "the other tabs", 30, &Limits::default());
        assert!(b.contains("you answer it in the human's place") && b.contains("`--lines 200`"), "{b}");
        assert!(b.contains("\"it asked the owner\", status question) means you: answer it once"), "{b}");
        assert!(b.contains("Never deny a task tab's prompt") && b.contains("a prompt left sitting may be denied"), "{b}");
    }

    #[test]
    fn a_prompt_on_a_task_tab_says_it_is_the_monitors_to_answer_never_to_deny() {
        let json = serde_json::json!({"id": "n_1", "kind": "permission_prompt", "title": "Bash: ls\nmore", "asked_by": Actor::system(), "created_at": ""});
        let item: NeedsYou = serde_json::from_value(json).unwrap();
        assert_eq!(item_line(&item, "x (s1)", false), "- `n_1` permission prompt in x (s1): Bash: ls");
        let line = item_line(&item, "T3855 y (s2)", true);
        assert!(line.starts_with("- `n_1` permission prompt in T3855 y (s2): Bash: ls (a task tab:") && line.ends_with("never deny it)"), "{line}");
    }

    #[test]
    fn a_note_has_its_head_lines_and_foot() {
        let none = Limits { version: 1, ..Limits::default() };
        // Nothing the monitor can count on: the full closing line.
        assert_eq!(note(&["- `n_1` a", "- b"], &none, None), (format!("{NOTE_HEAD}\n- `n_1` a\n- b\n{NOTE_FOOT}"), Some(1)));
        // Briefed, and no rules: the short one, nothing else.
        assert_eq!(note(&["- b"], &none, Some(1)), (format!("{NOTE_HEAD}\n- b\n{NOTE_FOOT_SHORT}"), None));
    }

    #[test]
    fn a_note_carries_the_rules_only_when_the_monitor_lacks_them() {
        let limits = Limits { rules: "- no Slack DMs\n- no force pushes".into(), human_only: false, version: 3 };
        // It has these rules: a one-line pointer and a short foot.
        let (n, full) = note(&["- b"], &limits, Some(3));
        assert_eq!(n, format!("{NOTE_HEAD}\n- b\nRules unchanged (v3): `midna monitor rules`\n{NOTE_FOOT_SHORT}"));
        assert_eq!(full, None);
        // It has older ones: in full, marked as changed.
        let (n, full) = note(&["- b"], &limits, Some(2));
        assert!(n.starts_with(&format!("{NOTE_HEAD}\n- b\nThe human's rules for you changed (v3), ahead of everything else here (`midna monitor rules`):\n- no Slack DMs\n- no force pushes\nWhat they")) && n.ends_with(NOTE_FOOT_SHORT), "{n}");
        assert_eq!(full, Some(3));
        // Its context compacted: in full, with the full foot.
        let (n, full) = note(&["- b"], &limits, None);
        assert!(n.contains("The human's rules for you (v3), ahead") && n.ends_with(NOTE_FOOT), "{n}");
        assert_eq!(full, Some(3));
        // The rules were emptied since it was told them.
        let (n, _) = note(&["- b"], &Limits { version: 4, ..Limits::default() }, Some(3));
        assert!(n.contains("The human's rules for you changed (v4): there are none now.") && n.ends_with(NOTE_FOOT_SHORT), "{n}");
    }
}
