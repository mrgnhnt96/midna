//! Stale tabs the human didn't open close by themselves (`terminal.auto_close_after`).
//!
//! Agents, triggers and scripts open tabs and often leave them behind once their work is done.
//! A tab whose `opened_by` isn't the human, that has sat finished for the setting's span of awake
//! time (an agent idle, done, exited or failed; a shell back at its prompt or exited), is stale.
//! Never stale: a tab the human typed into, one a monitor or anyone kept (`session.close {keep}`,
//! until it works again), a monitor itself, a paused tab, one with messages waiting in its queue
//! or a needs-you item other than its failure, an agent with a scheduled wakeup, Taskboard's own
//! task tabs (named `T<n> `/`TB `, or opened by the `tb` client: the board closes those after a
//! checkpoint), and one still running a background process (an agent's background task, a
//! process left under a shell, such as a dev server) unless the tab that opened it is gone and
//! its output has been quiet for [`QUIET_TIMES`] the span. A tab opened before midna recorded
//! who opened it counts as the human's.
//!
//! Who decides: with a live monitor grant watching the tab's project, its monitor is told
//! (`monitor.rs` lists the tab with its opener, again each span it stays unanswered) and closes
//! it (`midna close`) or keeps it (`midna close --keep`). With none, midnad closes it on its own
//! through `close_hold.rs`, so a human looking at it still gets the app's countdown. Each close
//! is logged (`session.auto_close`: reason, who decided, opener) before its `session.closed`.
use crate::daemon::Daemon;
use crate::rpc::Ctx;
use midna_proto::*;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The setting: seconds a stale tab waits before it closes (0 = off).
pub const SETTING: &str = "terminal.auto_close_after";
/// A tab still running a background process needs its opener gone and this many spans of quiet.
pub const QUIET_TIMES: i64 = 4;
/// How often midnad looks for stale tabs to close by itself.
const SWEEP: Duration = Duration::from_secs(30);
/// `close_hold`'s `how` for an auto close.
pub const HOW: &str = "auto_close";

#[derive(Default)]
pub struct Runtime {
    /// Tab -> the status `since` it was logged as closing for, so a close the app holds isn't
    /// logged again on every sweep.
    asked: Mutex<HashMap<Id, String>>,
}

/// What's known about a tab besides its `Session`, gathered by [`facts`].
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Awake seconds since its status changed.
    pub idle: i64,
    /// The human typed into it in this run of its process (`RtHandle::human`).
    pub human: bool,
    /// A background process still runs: an agent's background task or subagent, or a process
    /// under a shell.
    pub background: bool,
    /// Awake seconds since its last output.
    pub quiet: i64,
    /// The tab that opened it is closed, exited or done (or nothing to wait for: a trigger, a
    /// script, midnad).
    pub opener_gone: bool,
    /// It has a needs-you item other than its failure (a question, a prompt, an approval…).
    pub needs_you: bool,
}

/// A stale tab: why, and since when (its status' `since`).
#[derive(Clone, Debug, PartialEq)]
pub struct Stale {
    pub reason: String,
    pub since: String,
}

/// Whether an actor counts as the human for auto close: unknown (None) does, a paired Mac's
/// person does.
fn by_human(opened_by: Option<&Actor>) -> bool {
    opened_by.is_none_or(Actor::is_human)
}

/// Taskboard's own task tabs: the board closes them itself.
pub fn is_taskboard(s: &Session) -> bool {
    let named = s.name.strip_prefix("TB ").is_some()
        || s.name.strip_prefix('T').is_some_and(|r| {
            let digits = r.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && r[digits..].starts_with(' ')
        });
    let client = s.opened_by.as_ref().and_then(|a| a.client.as_deref()).is_some_and(|c| c.eq_ignore_ascii_case("tb") || c.to_ascii_lowercase().contains("taskboard"));
    named || client
}

/// Whether tab `s` is stale after `after` seconds, given `f` (None when it isn't, or `after` is 0).
pub fn judge(s: &Session, f: &Facts, after: i64) -> Option<Stale> {
    if after <= 0 || by_human(s.opened_by.as_ref()) || s.human_typed || f.human || s.auto_close_kept {
        return None;
    }
    if s.monitor_grant.is_some() || s.paused.is_some() || !s.queue.is_empty() || f.needs_you || is_taskboard(s) {
        return None;
    }
    if s.agent_info.as_ref().is_some_and(|i| !i.crons.is_empty()) {
        return None;
    }
    let what = match (s.agent.is_some(), s.status.state) {
        (_, StatusState::Working | StatusState::NeedsYou) => return None,
        (true, StatusState::Idle) => "agent tab idle",
        (true, StatusState::Done) => "agent tab done with its turn",
        (true, StatusState::Exited) => "agent tab exited",
        (true, StatusState::Failed) => "agent tab failed",
        (false, StatusState::Idle | StatusState::Done) => "shell tab whose command ended",
        (false, StatusState::Exited) => "shell tab exited",
        (false, StatusState::Failed) => "shell tab failed",
    };
    if f.idle < after {
        return None;
    }
    let mut reason = format!("{what} for {}", span(f.idle));
    if f.background {
        if !f.opener_gone || f.quiet < after * QUIET_TIMES {
            return None;
        }
        reason += &format!("; its background process quiet for {} and its opener gone", span(f.quiet));
    }
    Some(Stale { reason, since: s.status.since.clone() })
}

/// "40s", "45m", "2h 5m".
fn span(secs: i64) -> String {
    let m = secs / 60;
    match (secs, m % 60) {
        (..60, _) => format!("{secs}s"),
        (..3600, _) => format!("{m}m"),
        (_, 0) => format!("{}h", m / 60),
        (_, r) => format!("{}h {r}m", m / 60),
    }
}

/// What [`judge`] needs to know about `s`, besides itself.
pub fn facts(d: &Daemon, s: &Session) -> Facts {
    let since = time::parse_rfc3339(&s.status.since).unwrap_or_else(time::now_unix);
    let rt = d.rt(&s.id);
    let out = rt.as_ref().map(|rt| rt.activity.load(Ordering::Relaxed)).unwrap_or(since);
    let human = rt.as_ref().is_some_and(|rt| rt.human.load(Ordering::Relaxed));
    let background = match (&s.agent_info, s.agent.is_some()) {
        (Some(i), true) => !i.background.is_empty() || !i.subagents.is_empty(),
        (_, true) => false,
        // A shell: anything left running under it once its command ended.
        (_, false) => !s.status.state.is_terminal() && s.pid.or(rt.as_ref().map(|rt| rt.pid)).is_some_and(|pid| crate::procs::tree(pid).len() > 1),
    };
    let core = d.core();
    let opener_gone = match s.opened_by.as_ref().and_then(|a| a.session.as_deref()) {
        Some(o) => core.state.session(o).is_none_or(|o| matches!(o.status.state, StatusState::Done | StatusState::Exited | StatusState::Failed)),
        None => true,
    };
    let needs_you = core.state.needs_you.iter().any(|n| n.session_id.as_deref() == Some(s.id.as_str()) && n.kind != NeedsYouKind::Failed);
    Facts { idle: d.clock.awake_secs_since(since), human, background, quiet: d.clock.awake_secs_since(out), opener_gone, needs_you }
}

/// Whether `s` is stale now, by the setting.
pub fn stale(d: &Daemon, s: &Session) -> Option<Stale> {
    let after = d.core().state.setting_i64(SETTING);
    // Cheap checks first: most tabs are the human's, and facts() reads the process table.
    if after <= 0 || by_human(s.opened_by.as_ref()) || s.human_typed || s.auto_close_kept {
        return None;
    }
    judge(s, &facts(d, s), after)
}

/// "opened by 6b64… (T2919 Fix the thing, done)", "opened by tb", "opened by trigger nightly".
pub fn opener_text(state: &crate::state::State, by: Option<&Actor>) -> String {
    let Some(a) = by else { return "opener unknown".into() };
    if let Some(o) = a.session.as_deref() {
        let short: String = o.chars().take(4).collect();
        return match state.session(o) {
            Some(t) => {
                let name: String = t.name.chars().take(32).collect();
                format!("opened by {short}… ({name}, {})", t.status.state.as_str())
            }
            None => format!("opened by {short}… (closed)"),
        };
    }
    match a.kind {
        ActorKind::Trigger => format!("opened by trigger {}", a.name.as_deref().or(a.trigger.as_deref()).unwrap_or("?")),
        ActorKind::System => "opened by midnad".into(),
        _ => match a.client.as_deref() {
            Some(c) => format!("opened by {c}"),
            None => "opened by an outside script".into(),
        },
    }
}

/// `session.close {keep}`: keep stale tab `sid` until it works again.
pub fn keep(d: &Daemon, sid: &str, by: Actor) {
    let project = {
        let mut core = d.core();
        let Some(s) = core.state.session_mut(sid) else { return };
        if s.auto_close_kept {
            return;
        }
        s.auto_close_kept = true;
        s.project_id.clone()
    };
    d.mark_dirty();
    d.emit(kinds::SESSION_AUTO_CLOSE_KEPT, by.clone(), Some(project), Some(sid.into()), json!({ "by": by }));
}

/// `ctx` is about to close `s`: when it's the monitor watching that stale tab, log its verdict.
pub fn closing(d: &Daemon, ctx: &Ctx, s: &Session) {
    let Some(m) = ctx.session.as_deref() else { return };
    if crate::monitor::watcher(d, &s.project_id, &s.id).as_deref() != Some(m) {
        return;
    }
    if let Some(st) = stale(d, s) {
        log(d, s, &st, "monitor", ctx.actor());
    }
}

fn log(d: &Daemon, s: &Session, st: &Stale, decided_by: &str, actor: Actor) {
    d.emit(
        kinds::SESSION_AUTO_CLOSE,
        actor,
        Some(s.project_id.clone()),
        Some(s.id.clone()),
        json!({ "reason": st.reason, "decided_by": decided_by, "opened_by": s.opened_by, "idle_since": st.since }),
    );
}

pub fn start(d: &Arc<Daemon>) {
    let w = Arc::downgrade(d);
    let _ = std::thread::Builder::new().name("auto-close".into()).spawn(move || {
        loop {
            std::thread::sleep(SWEEP);
            let Some(d) = w.upgrade() else { return };
            if d.shutting_down.load(Ordering::Relaxed) {
                return;
            }
            sweep(&d);
        }
    });
}

/// Close every stale tab no monitor watches.
pub fn sweep(d: &Arc<Daemon>) {
    if d.core().state.setting_i64(SETTING) <= 0 {
        return;
    }
    let tabs: Vec<Session> = d.core().state.sessions.iter().filter(|s| !by_human(s.opened_by.as_ref()) && !s.human_typed && !s.auto_close_kept).cloned().collect();
    {
        let alive: std::collections::HashSet<&Id> = tabs.iter().map(|s| &s.id).collect();
        d.auto_close.asked.lock().unwrap_or_else(|e| e.into_inner()).retain(|sid, _| alive.contains(sid));
    }
    for s in tabs {
        let Some(st) = stale(d, &s) else { continue };
        if crate::monitor::watcher(d, &s.project_id, &s.id).is_some() {
            continue;
        }
        let first = d.auto_close.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(s.id.clone(), st.since.clone()).is_none_or(|old| old != st.since);
        if first {
            log(d, &s, &st, "midnad", Actor::system());
        }
        crate::close_hold::close(d, &s.id, false, None, HOW, Actor::system());
    }
}

/// The human stopped an auto close in the app's countdown: that tab is kept like `--keep`.
pub fn on_event(d: &Daemon, e: &Event) {
    if e.kind == kinds::SESSION_CLOSE_KEPT
        && e.data["how"] == HOW
        && let Some(sid) = e.session_id.as_deref()
    {
        keep(d, sid, Actor::human());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(name: &str, opened_by: Option<Actor>, agent: bool, state: StatusState) -> Session {
        let mut s: Session = serde_json::from_value(json!({
            "id": "abcd1234", "project_id": "root", "name": name, "kind": if agent { "agent" } else { "shell" }, "cwd": "/tmp", "command": ["/bin/sh"],
            "status": { "state": state, "since": "2026-12-03T10:00:00Z" },
            "created_at": "2026-12-03T10:00:00Z", "last_activity_at": "2026-12-03T10:00:00Z"
        }))
        .unwrap();
        s.opened_by = opened_by;
        s.agent = agent.then_some(AgentKind::Claude);
        s
    }

    fn idle(secs: i64) -> Facts {
        Facts { idle: secs, quiet: secs, opener_gone: false, ..Facts::default() }
    }

    const AFTER: i64 = 1800;

    #[test]
    fn a_finished_tab_an_agent_opened_is_stale_after_the_span() {
        let by = Some(Actor::agent(Some("6b64aaaa".into())));
        for (agent, state) in [(true, StatusState::Idle), (true, StatusState::Done), (true, StatusState::Exited), (true, StatusState::Failed), (false, StatusState::Idle), (false, StatusState::Exited)] {
            let s = tab("claude", by.clone(), agent, state);
            assert!(judge(&s, &idle(AFTER - 1), AFTER).is_none(), "{state:?} too soon");
            let st = judge(&s, &idle(AFTER), AFTER).unwrap_or_else(|| panic!("{state:?} agent={agent}"));
            assert!(st.reason.ends_with("for 30m"), "{}", st.reason);
        }
        // working or asking: never
        for state in [StatusState::Working, StatusState::NeedsYou] {
            assert!(judge(&tab("claude", by.clone(), true, state), &idle(AFTER * 10), AFTER).is_none());
        }
        // a trigger's and a script's tabs too; off at 0
        assert!(judge(&tab("x", Some(Actor::trigger("t_a", "nightly")), true, StatusState::Done), &idle(AFTER), AFTER).is_some());
        assert!(judge(&tab("x", Some(Actor::agent(None)), false, StatusState::Idle), &idle(AFTER), AFTER).is_some());
        assert!(judge(&tab("x", by, true, StatusState::Done), &idle(AFTER), 0).is_none());
    }

    #[test]
    fn the_humans_and_unknown_tabs_stay() {
        for by in [None, Some(Actor::human()), Some(Actor::peer("fp"))] {
            assert!(judge(&tab("zsh", by, false, StatusState::Idle), &idle(AFTER * 10), AFTER).is_none());
        }
        let by = Some(Actor::agent(Some("6b64aaaa".into())));
        // typed into, now or in an earlier run of its process
        assert!(judge(&tab("zsh", by.clone(), false, StatusState::Idle), &Facts { human: true, ..idle(AFTER) }, AFTER).is_none());
        let mut s = tab("zsh", by.clone(), false, StatusState::Idle);
        s.human_typed = true;
        assert!(judge(&s, &idle(AFTER), AFTER).is_none());
        // kept, a monitor, paused, waiting messages, a question for the human
        let mut s = tab("claude", by.clone(), true, StatusState::Done);
        s.auto_close_kept = true;
        assert!(judge(&s, &idle(AFTER), AFTER).is_none());
        assert!(judge(&tab("claude", by, true, StatusState::Done), &Facts { needs_you: true, ..idle(AFTER) }, AFTER).is_none());
    }

    #[test]
    fn taskboard_tabs_are_the_boards_to_close() {
        let by = Some(Actor::agent(None));
        for name in ["T3688 Close stale tabs", "TB desk"] {
            assert!(is_taskboard(&tab(name, by.clone(), true, StatusState::Done)), "{name}");
        }
        for name in ["Tidy up", "T42", "TBD notes", "claude"] {
            assert!(!is_taskboard(&tab(name, by.clone(), true, StatusState::Done)), "{name}");
        }
        let tb = Some(Actor { client: Some("tb".into()), ..Actor::agent(None) });
        assert!(is_taskboard(&tab("claude", tb.clone(), true, StatusState::Done)));
        assert!(judge(&tab("claude", tb, true, StatusState::Done), &idle(AFTER), AFTER).is_none());
    }

    #[test]
    fn a_background_process_holds_it_until_its_opener_is_gone_and_it_is_quiet() {
        let s = tab("npm", Some(Actor::agent(Some("6b64aaaa".into()))), false, StatusState::Idle);
        let bg = Facts { background: true, ..idle(AFTER) };
        assert!(judge(&s, &bg, AFTER).is_none(), "opener still there");
        assert!(judge(&s, &Facts { opener_gone: true, quiet: AFTER, ..bg.clone() }, AFTER).is_none(), "not quiet long");
        let st = judge(&s, &Facts { opener_gone: true, quiet: AFTER * QUIET_TIMES, ..bg }, AFTER).unwrap();
        assert!(st.reason.contains("background process quiet for 2h and its opener gone"), "{}", st.reason);
    }

    #[test]
    fn the_opener_reads_as_its_tab_or_its_kind() {
        let state = crate::state::State::default();
        assert_eq!(opener_text(&state, Some(&Actor::agent(Some("6b64aaaa".into())))), "opened by 6b64… (closed)");
        assert_eq!(opener_text(&state, Some(&Actor { client: Some("tb".into()), ..Actor::agent(None) })), "opened by tb");
        assert_eq!(opener_text(&state, Some(&Actor::agent(None))), "opened by an outside script");
        assert_eq!(opener_text(&state, Some(&Actor::trigger("t_a", "nightly"))), "opened by trigger nightly");
            assert_eq!(span(40), "40s");
        assert_eq!(span(45 * 60), "45m");
        assert_eq!(span(125 * 60), "2h 5m");
    }
}
