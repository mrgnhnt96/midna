//! needs_you.* handlers. Resolution side effects: approvals wake policy.request waiters and
//! may create rules; rule_removal approval removes the rule; deferred human-only calls run.
use super::{Ctx, R, ok};
use crate::agent_state::{prompt_keys, screen_prompt};
use crate::daemon::Daemon;
use midna_proto::*;
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn list(d: &Daemon, p: NeedsYouListParams) -> R {
    let items: Vec<NeedsYou> = d.core().state.needs_you.iter().filter(|n| p.session_id.is_none() || n.session_id == p.session_id).cloned().collect();
    ok(items.into_iter().map(|n| marked(d, n)).collect::<Vec<_>>())
}

/// `item` as `list` and `get` give it: `local_only` when approving it can only be done here.
fn marked(d: &Daemon, mut item: NeedsYou) -> NeedsYou {
    item.local_only = crate::nearby::local_only::approval(d, &item);
    item
}

/// Most closed items `needs_you.get` remembers.
const ANSWERED_MAX: usize = 500;

struct Entry {
    r: NeedsYouGetResult,
    /// A `caller.no_wait` call is still finishing after the answer.
    call_running: bool,
}

/// How recently closed needs-you items ended, oldest first (`needs_you.get`). In memory only.
#[derive(Default)]
pub struct Answered {
    recent: VecDeque<Entry>,
    /// Open approvals a `caller.no_wait` call is blocked on.
    no_wait: HashSet<Id>,
}

impl Answered {
    /// Called by `close_needs_you` for every item that closes.
    pub fn record(&mut self, id: &str, resolution: &Value, by: &Actor) {
        let state = match resolution.get("kind").and_then(Value::as_str) {
            Some("withdrawn") => NeedsYouState::Withdrawn,
            Some("timeout") => NeedsYouState::Timeout,
            _ => NeedsYouState::Resolved,
        };
        if self.recent.len() >= ANSWERED_MAX {
            self.recent.pop_front();
        }
        let r = NeedsYouGetResult {
            id: id.into(),
            state,
            item: None,
            resolution: Some(resolution.clone()),
            resolved_by: Some(by.clone()),
            resolved_at: Some(time::now_rfc3339()),
            result: None,
            error: None,
        };
        self.recent.push_back(Entry { r, call_running: self.no_wait.remove(id) });
    }

    /// A `caller.no_wait` call is blocked on approval `id`.
    pub fn expect_call(&mut self, id: &str) {
        self.no_wait.insert(id.to_string());
    }

    /// What the `caller.no_wait` call behind `id` ended with.
    pub fn finish(&mut self, id: &str, res: &Result<Value, RpcError>) {
        self.no_wait.remove(id);
        if let Some(e) = self.recent.iter_mut().rev().find(|e| e.r.id == id) {
            match res {
                Ok(v) => e.r.result = Some(v.clone()),
                Err(err) => e.r.error = serde_json::to_value(err).ok(),
            }
            e.call_running = false;
        }
    }

    fn get(&self, id: &str) -> Option<(NeedsYouGetResult, bool)> {
        self.recent.iter().rev().find(|e| e.r.id == id).map(|e| (e.r.clone(), e.call_running))
    }
}

/// `needs_you.get`: an open item, or how a closed one ended. `wait_secs` waits for the answer
/// (and for a no-wait call behind it to finish).
pub fn get(d: &Daemon, p: NeedsYouGetParams) -> R {
    let deadline = Instant::now() + Duration::from_secs(p.wait_secs.unwrap_or(0).min(600));
    loop {
        let waiting = Instant::now() < deadline;
        let open = d.core().state.needs_you.iter().find(|n| n.id == p.id).cloned();
        if let Some(item) = open {
            if waiting {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            let r = NeedsYouGetResult { id: p.id, state: NeedsYouState::Open, item: Some(marked(d, item)), resolution: None, resolved_by: None, resolved_at: None, result: None, error: None };
            return ok(r);
        }
        let answered = d.answered.lock().unwrap_or_else(|e| e.into_inner()).get(&p.id);
        match answered {
            Some((_, true)) if waiting => std::thread::sleep(Duration::from_millis(100)),
            Some((r, _)) => return ok(r),
            None => return Err(RpcError::not_found(format!("no needs-you item {} (unknown, or closed before midnad last restarted)", p.id))),
        }
    }
}

pub fn raise(d: &Daemon, ctx: &Ctx, p: NeedsYouRaiseParams) -> R {
    if !matches!(p.kind, NeedsYouKind::Blocked | NeedsYouKind::Note | NeedsYouKind::RunCommand) {
        return Err(RpcError::bad_params("needs_you.raise accepts kind blocked, note or run_command"));
    }
    if p.message.trim().is_empty() {
        return Err(RpcError::bad_params("message must not be empty"));
    }
    if p.kind == NeedsYouKind::RunCommand {
        return raise_run(d, ctx, p);
    }
    if !p.commands.is_empty() || p.session_id.is_some() {
        return Err(RpcError::bad_params("commands and session_id only go with kind run_command"));
    }
    let mut item = d.new_needs_you(p.kind, p.message, ctx.actor(), ctx.session.clone());
    item.detail = p.detail.unwrap_or_default();
    item.bulk_safe = p.kind == NeedsYouKind::Note;
    if let Some(sid) = &ctx.session {
        item.screen_excerpt = d.rt(sid).and_then(|rt| rt.read(true)).map(|(l, _, _)| super::session::tail_nonempty(l, 8));
        // `needs_you.replace`: its latest says where it stands; the ones before it are stale.
        if d.core().state.setting_bool("needs_you.replace") {
            d.clear_raised(sid);
        }
    }
    ok(d.raise_needs_you(item))
}

/// Most command lines one `run_command` item asks for.
const RUN_MAX_COMMANDS: usize = 20;
/// Longest command line it takes.
const RUN_MAX_LEN: usize = 2000;

/// An agent asks the human to run exact command lines in a terminal (`run_command`). The item is
/// about the terminal they would run in; the asker is `asked_by`.
fn raise_run(d: &Daemon, ctx: &Ctx, p: NeedsYouRaiseParams) -> R {
    let commands: Vec<String> = p.commands.iter().map(|c| c.trim().to_string()).collect();
    run_commands_ok(&commands).map_err(RpcError::bad_params)?;
    let sid = p.session_id.clone().or_else(|| ctx.session.clone()).ok_or_else(|| RpcError::bad_params("session_id is required outside a midna terminal"))?;
    run_prefix(d, &sid)?;
    let reason = p.message.trim().to_string();
    if reason.contains('\n') {
        return Err(RpcError::bad_params("keep the reason (message) to one line; put more in detail"));
    }
    let more = if commands.len() > 1 { format!(" (+{} more)", commands.len() - 1) } else { String::new() };
    let mut item = d.new_needs_you(NeedsYouKind::RunCommand, format!("Run `{}`{more}?", commands[0]), ctx.actor(), Some(sid.clone()));
    item.detail = match p.detail.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
        Some(more) => format!("{reason}\n\n{more}"),
        None => reason,
    };
    item.commands = commands;
    item.screen_excerpt = d.rt(&sid).and_then(|rt| rt.read(true)).map(|(l, _, _)| super::session::tail_nonempty(l, 8));
    ok(d.raise_needs_you(item))
}

/// Command lines a `run_command` item may carry: at least one, each a single non-empty line.
fn run_commands_ok(commands: &[String]) -> Result<(), String> {
    if commands.is_empty() {
        return Err("give at least one command to run".into());
    }
    if commands.len() > RUN_MAX_COMMANDS {
        return Err(format!("at most {RUN_MAX_COMMANDS} commands per request"));
    }
    for c in commands {
        if c.is_empty() {
            return Err("a command is empty".into());
        }
        if c.contains(['\n', '\r']) {
            return Err(format!("each command must be one line (give several commands instead): {c:?}"));
        }
        if c.chars().count() > RUN_MAX_LEN {
            return Err(format!("a command is longer than {RUN_MAX_LEN} characters"));
        }
        if c.chars().any(|ch| ch.is_control() && ch != '\t') {
            return Err(format!("a command holds a control character: {c:?}"));
        }
    }
    Ok(())
}

/// What goes before the command line in terminal `sid`: `!` for an agent (its shell escape, so
/// the output lands in its conversation), nothing for a plain shell.
fn run_prefix(d: &Daemon, sid: &str) -> Result<&'static str, RpcError> {
    let core = d.core();
    let s = core.state.session(sid).ok_or_else(|| RpcError::not_found(format!("no terminal {sid}")))?;
    if s.status.state.is_terminal() {
        return Err(RpcError::conflict(format!("terminal {sid} has ended")));
    }
    Ok(if s.agent.is_some() { "!" } else { "" })
}

/// The one line typed for a `run_command` item: its commands in order, each only after the
/// one before it succeeded.
pub(crate) fn run_line(prefix: &str, commands: &[String]) -> String {
    format!("{prefix}{}", commands.join(" && "))
}

/// Run: queue the line first in the terminal's queue, typed as the human once the agent is ready.
fn run_approved(d: &Daemon, item: &NeedsYou) -> Result<Id, RpcError> {
    let sid = item.session_id.clone().ok_or_else(|| RpcError::bad_params("the item has no terminal to run in"))?;
    run_commands_ok(&item.commands).map_err(RpcError::bad_params)?;
    let line = run_line(run_prefix(d, &sid)?, &item.commands);
    let m = crate::queue::add(d, &sid, line, true, vec![], SendWhen::Idle, Some(0), Actor::human(), None)?;
    Ok(m.id)
}

/// Kinds that never expire: requests the human acts on in their own time.
fn lasts(k: NeedsYouKind) -> bool {
    // A failing stream's item resolves itself once the stream is healthy (or paused).
    matches!(k, NeedsYouKind::RuleRemoval | NeedsYouKind::SecretNeeded | NeedsYouKind::TriggerWaiting | NeedsYouKind::StreamFailing)
}

/// The open items that may expire and have been open more than `hours` of awake time
/// (`awake_since(unix)`): a night asleep is no chance to answer.
fn stale(items: &[NeedsYou], hours: i64, awake_since: impl Fn(i64) -> i64) -> Vec<Id> {
    if hours <= 0 {
        return vec![];
    }
    items.iter().filter(|n| !lasts(n.kind) && time::parse_rfc3339(&n.created_at).is_some_and(|t| awake_since(t) > hours * 3600)).map(|n| n.id.clone()).collect()
}

/// Every minute or so: take back items nobody answered in time (`needs_you.expire_hours`) and
/// approvals nobody can act on (`needs_you.withdraw_orphans`), and end monitor grants past
/// their `until`.
pub fn sweep(d: &Daemon) {
    let (hours, ids) = {
        let core = d.core();
        let hours = core.state.setting_i64("needs_you.expire_hours");
        (hours, stale(&core.state.needs_you, hours, |t| d.clock.awake_secs_since(t)))
    };
    for id in ids {
        d.withdraw_needs_you(&id, &format!("nobody answered it in {hours}h"));
    }
    for (id, why) in orphans(d) {
        d.withdraw_needs_you(&id, why);
    }
    super::session::expire_monitor_grants(d);
}

/// Approvals nobody can act on any more: a policy request with no caller waiting on it (midnad
/// restarted under it), an agent's human-only call whose target changed since it asked, or a
/// monitor grant asked for until a time that has passed (either approval would be turned down).
fn orphans(d: &Daemon) -> Vec<(Id, &'static str)> {
    let (approvals, deferred) = {
        let core = d.core();
        if !core.state.setting_bool("needs_you.withdraw_orphans") {
            return vec![];
        }
        let approvals: Vec<Id> = core.state.needs_you.iter().filter(|n| n.kind == NeedsYouKind::Approval).map(|n| n.id.clone()).collect();
        let deferred: Vec<(Id, crate::state::Deferred)> = approvals.iter().filter_map(|id| core.state.deferred.get(id).map(|def| (id.clone(), def.clone()))).collect();
        (approvals, deferred)
    };
    let waiting: HashSet<Id> = d.waiters.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
    let now = time::now_unix();
    let mut out = vec![];
    for id in approvals {
        match deferred.iter().find(|(d, _)| *d == id) {
            // A policy request raises its item after it starts waiting, so one with no waiter
            // has lost its caller.
            None if !waiting.contains(&id) => out.push((id, "nobody is waiting on the answer any more")),
            None => {}
            Some((_, def)) => {
                if lapsed_grant_ask(def, now) {
                    out.push((id, "the time it would grant until has already passed"));
                } else if def.guard.is_some() && super::deferred_guard(d, &def.method, &def.params).0 != def.guard {
                    out.push((id, "what it would act on changed since it was asked"));
                }
            }
        }
    }
    out
}

/// An asked-for `session.monitor_grant` whose `until` has passed: approving it is refused
/// (`until … has already passed`), so it only keeps the human waiting on a dead ask.
fn lapsed_grant_ask(def: &crate::state::Deferred, now: i64) -> bool {
    def.method == "session.monitor_grant" && def.params.get("until").and_then(Value::as_str).and_then(time::parse_rfc3339).is_some_and(|t| t <= now)
}

/// May this caller apply this resolution to this item? `Some` is the monitor grant it does so
/// through (see [`by_monitor_grant`]), recorded with the answer.
fn authorize(d: &Daemon, ctx: &Ctx, item: &NeedsYou, res: &Resolution) -> Result<Option<Value>, RpcError> {
    if ctx.is_human() {
        return Ok(None);
    }
    if let Some(record) = by_monitor_grant(d, ctx, item, res)? {
        return Ok(Some(record));
    }
    authorize_agent(d, ctx, item, res).map(|()| None)
}

/// A terminal the human gave a monitor grant may approve or deny other terminals' items in its
/// scope: permission prompts (`prompts`), approval items (`approvals`), or both (`all`). Never a
/// deferred human-only call unless the human turned on `monitor.approve_human_only` (and even then
/// none about grants, see [`crate::monitor::deferred_refusal`]), a rule removal, a folder-trust
/// prompt or a question, and an approval only once: one that lasts adds a rule. `Ok(None)` when
/// the caller has no live grant or the item is its own (the ordinary rules decide).
fn by_monitor_grant(d: &Daemon, ctx: &Ctx, item: &NeedsYou, res: &Resolution) -> Result<Option<Value>, RpcError> {
    let Some((me, grant)) = super::session::caller_monitor_grant(d, ctx) else { return Ok(None) };
    let others = item.session_id.as_ref().is_some_and(|s| *s != me) && item.asked_by.session.as_ref() != Some(&me);
    if !others {
        return Ok(None);
    }
    let scope = grant.scope.as_str();
    if !matches!(res, Resolution::Approve { .. } | Resolution::Deny) {
        return Err(RpcError::human_only(format!("your monitor grant ({scope}) only approves or denies other terminals' items; only the human can resolve this item this way")));
    }
    let deferred = d.core().state.deferred.contains_key(&item.id);
    let project = item.session_id.as_deref().and_then(|s| d.core().state.session(s).map(|s| s.project_id.clone()));
    let refused = match item.kind {
        _ if !grant.projects.is_all() && !project.as_deref().is_some_and(|p| grant.projects.watches(p)) => {
            Some("your monitor grant doesn't watch this terminal's project".to_string())
        }
        NeedsYouKind::PermissionPrompt if crate::trust::is_trust_item(item) => Some("trusting a folder stays with the human".to_string()),
        NeedsYouKind::PermissionPrompt if item.question.is_some() => Some("an agent's question is for the human to answer".to_string()),
        NeedsYouKind::PermissionPrompt if !grant.scope.covers_prompts() => Some(format!("your monitor grant ({scope}) doesn't cover permission prompts")),
        NeedsYouKind::PermissionPrompt => None,
        NeedsYouKind::Approval if !grant.scope.covers_approvals() => Some(format!("your monitor grant ({scope}) doesn't cover approval items")),
        NeedsYouKind::Approval if deferred => crate::monitor::deferred_refusal(&d.core().state, &item.id),
        NeedsYouKind::Approval if matches!(res, Resolution::Approve { scope } if *scope != ApprovalScope::Once) => {
            Some("a monitor grant approves once; approving for longer adds a rule, which only the human can".to_string())
        }
        NeedsYouKind::Approval => None,
        NeedsYouKind::RunCommand => Some("running a command an agent asked for stays with the human".to_string()),
        k => Some(format!("a monitor grant doesn't cover {} items", serde_json::to_value(k).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default())),
    };
    match refused {
        Some(why) => Err(RpcError::human_only(why)),
        None => Ok(Some(super::session::grant_record(&me, &grant))),
    }
}

/// The ordinary rules for an agent: its own session's approvals (with approve.from_cli on), and
/// clearing what it raised.
fn authorize_agent(d: &Daemon, ctx: &Ctx, item: &NeedsYou, res: &Resolution) -> Result<(), RpcError> {
    let own_session = ctx.session.is_some() && item.session_id == ctx.session;
    let raised_by_me = ctx.session.is_some() && item.asked_by.session == ctx.session;
    match res {
        Resolution::Approve { .. } if item.kind == NeedsYouKind::Approval => {
            let deferred = d.core().state.deferred.contains_key(&item.id);
            if deferred {
                return Err(RpcError::human_only("this approval confirms a human-only action; only the human can approve it"));
            }
            if !d.core().state.setting_bool("approve.from_cli") {
                return Err(RpcError::human_only("agents may not approve unless setting approve.from_cli is on (human only)"));
            }
            if !own_session {
                return Err(RpcError::human_only("agents may only approve requests from their own session"));
            }
            Ok(())
        }
        Resolution::Approve { .. } if item.kind == NeedsYouKind::RunCommand => Err(RpcError::human_only("only the human can run the commands an agent asked for")),
        Resolution::Done | Resolution::Deny if raised_by_me && matches!(item.kind, NeedsYouKind::Note | NeedsYouKind::Blocked | NeedsYouKind::Approval | NeedsYouKind::RunCommand) => Ok(()),
        // Dismiss records the human waving it off; the agent that raised it clears it as done.
        Resolution::Dismiss if raised_by_me && matches!(item.kind, NeedsYouKind::Note | NeedsYouKind::Blocked | NeedsYouKind::Approval | NeedsYouKind::RunCommand) => {
            Err(RpcError::bad_params("you raised this item: clear it with resolution done (`midna approve <id> --done`), not dismiss"))
        }
        _ => Err(RpcError::human_only("only the human can resolve this item this way")),
    }
}

pub fn resolve(d: &Arc<Daemon>, ctx: &Ctx, p: NeedsYouResolveParams) -> R {
    let item = d.core().state.needs_you.iter().find(|n| n.id == p.id).cloned().ok_or_else(|| RpcError::not_found(format!("no needs-you item {}", p.id)))?;
    let by_grant = authorize(d, ctx, &item, &p.resolution)?;
    // Deny and dismiss grant nothing, so they work from another Mac; approving what is local-only doesn't.
    let driving = ctx.as_actor.as_ref().and_then(|a| a.drive_peer()).is_some();
    if driving && matches!(p.resolution, Resolution::Approve { .. }) && crate::nearby::local_only::approval(d, &item) {
        return Err(crate::nearby::local_only::refuse(d, "approving this can't be done from another Mac"));
    }
    if p.value.is_some() && !(matches!(p.resolution, Resolution::Approve { .. }) && item.setting.is_some()) {
        return Err(RpcError::bad_params("value only applies to approving a setting change"));
    }
    if matches!(p.resolution, Resolution::Approve { .. }) && !matches!(item.kind, NeedsYouKind::Approval | NeedsYouKind::RuleRemoval | NeedsYouKind::PermissionPrompt | NeedsYouKind::RunCommand) {
        return Err(RpcError::bad_params(format!("{:?} items can't be approved", item.kind).to_lowercase()));
    }
    if matches!(p.resolution, Resolution::Approve { ref scope } if *scope != ApprovalScope::Once) && item.kind == NeedsYouKind::RunCommand {
        return Err(RpcError::bad_params("a run_command item runs once: approve it with scope once"));
    }
    let deferred = d.core().state.deferred.get(&item.id).cloned();
    let mut rule = None;
    let mut queued = None;
    match (&p.resolution, item.kind) {
        (Resolution::Approve { scope }, NeedsYouKind::Approval) => {
            if let Some(def) = &deferred {
                // Run the human-only call the agent asked for, now as the human (a setting
                // with the value the human settled on, if they changed it).
                match p.value.clone() {
                    Some(v) => drop(super::run_deferred(d, &super::edited_setting(d, &item, def, v)?)?),
                    None => drop(super::run_deferred(d, def)?),
                }
            } else {
                rule = super::policy::rule_from_approval(d, &item, scope, ctx.actor());
            }
        }
        (Resolution::Approve { .. }, NeedsYouKind::RuleRemoval) => {
            let rid = d.core().state.rules.iter().find(|r| r.removal_request.as_ref().is_some_and(|rr| rr.needs_you_id == item.id)).map(|r| r.id.clone());
            if let Some(rid) = rid {
                // remove_rule closes this item itself.
                super::policy::remove_rule(d, &rid, ctx.actor())?;
                return ok(ResolveResult { ok: true, rule: None });
            }
        }
        // Keep (deny) or dismiss: either way the request is over and the rule stays.
        (Resolution::Deny | Resolution::Dismiss | Resolution::Done, NeedsYouKind::RuleRemoval) => {
            for r in d.core().state.rules.iter_mut() {
                if r.removal_request.as_ref().is_some_and(|rr| rr.needs_you_id == item.id) {
                    r.removal_request = None;
                }
            }
            d.mark_dirty();
        }
        (Resolution::Approve { .. } | Resolution::Deny, NeedsYouKind::PermissionPrompt) if crate::trust::is_trust_item(&item) => {
            crate::trust::answer(d, &item, matches!(p.resolution, Resolution::Approve { .. }))
        }
        (Resolution::Approve { scope }, NeedsYouKind::PermissionPrompt) => {
            // A scope beyond once adds a rule for the call it asks about; the prompts like it
            // still open are then midna's to answer (`auto_answer`).
            rule = super::policy::rule_from_approval(d, &item, scope, ctx.actor());
            answer_prompt(d, &item, &p.resolution);
            if rule.is_some()
                && let Some(sid) = &item.session_id
            {
                crate::auto_answer::start(d, sid);
            }
        }
        (Resolution::Deny, NeedsYouKind::PermissionPrompt) => answer_prompt(d, &item, &p.resolution),
        (Resolution::Approve { .. }, NeedsYouKind::RunCommand) => queued = Some(run_approved(d, &item)?),
        (Resolution::Restart, _) => {
            let sid = item.session_id.clone().ok_or_else(|| RpcError::bad_params("item has no session to restart"))?;
            // An update notice restarts when the agent is idle; a failed terminal right away.
            let when = if item.kind == NeedsYouKind::Note { "idle" } else { "now" };
            let reason = if item.kind == NeedsYouKind::Note { item.title.clone() } else { "failed".into() };
            super::session::restart(d, ctx, SessionRestartParams { id: sid, resume: None, when: Some(when.into()), force: false, reason: Some(reason) })?;
        }
        _ => {}
    }
    let mut recorded = serde_json::to_value(&p.resolution).unwrap_or_default();
    // the agent reads this back (needs_you.get): say what was saved when it isn't what it asked
    if let (Some(v), Some(o)) = (p.value.as_ref().filter(|_| matches!(p.resolution, Resolution::Approve { .. })), recorded.as_object_mut()) {
        o.insert("value".into(), v.clone());
    }
    // the queued message that types the commands, for the asker to follow
    if let (Some(q), Some(o)) = (queued, recorded.as_object_mut()) {
        o.insert("queued".into(), Value::String(q));
    }
    // which terminal answered through its monitor grant: history and the inbox show it
    if let (Some(g), Some(o)) = (by_grant, recorded.as_object_mut()) {
        o.insert("monitor_grant".into(), g);
    }
    d.close_needs_you(&item.id, recorded, ctx.actor());
    if let Some(tx) = d.waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&item.id) {
        let _ = tx.send(crate::daemon::Answer::Resolved(p.resolution.clone()));
    }
    ok(ResolveResult { ok: true, rule })
}

/// Answer an agent's on-screen permission prompt, only if the screen check confirms one.
fn answer_prompt(d: &Daemon, item: &NeedsYou, res: &Resolution) {
    let Some(sid) = &item.session_id else { return };
    let Some(rt) = d.rt(sid) else { return };
    let Some((screen, _, _)) = rt.read(true) else { return };
    let Some(prompt) = screen_prompt(&screen) else { return };
    // Approve moves to "Yes" first: some of Claude's prompts open on "No". Esc cancels. Keys are
    // encoded for the app's keyboard mode (Claude runs with the kitty protocol on).
    for (i, k) in prompt_keys(&prompt, matches!(res, Resolution::Approve { .. })).into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(80));
        }
        rt.key(k);
    }
}

#[cfg(test)]
mod expire_tests {
    use super::*;

    fn item(id: &str, kind: NeedsYouKind, created_at: &str) -> NeedsYou {
        NeedsYou {
            id: id.into(),
            session_id: None,
            project_id: None,
            kind,
            title: String::new(),
            detail: String::new(),
            screen_excerpt: None,
            asked_by: Actor::system(),
            created_at: created_at.into(),
            bulk_safe: false,
            approval: None,
            trigger_id: None,
            stream: None,
            question: None,
            setting: None,
            commands: vec![],
            local_only: false,
        }
    }

    #[test]
    fn stale_takes_old_items_but_not_lasting_kinds() {
        let now = time::parse_rfc3339("2026-10-07T12:00:00Z").unwrap();
        let items = [
            item("old", NeedsYouKind::Blocked, "2026-10-06T11:00:00Z"),
            item("fresh", NeedsYouKind::Approval, "2026-10-07T11:00:00Z"),
            item("rule", NeedsYouKind::RuleRemoval, "2026-10-01T00:00:00Z"),
            item("secret", NeedsYouKind::SecretNeeded, "2026-10-01T00:00:00Z"),
        ];
        let awake = |t| crate::clock::awake_between(&[], t, now);
        assert_eq!(stale(&items, 24, awake), vec!["old".to_string()]);
        assert_eq!(stale(&items, 0, awake), Vec::<Id>::new());
    }

    #[test]
    fn a_night_asleep_doesnt_expire_anything() {
        let now = time::parse_rfc3339("2026-10-07T12:00:00Z").unwrap();
        let items = [item("approval", NeedsYouKind::Approval, "2026-10-06T11:00:00Z")];
        // Asked at 11:00 yesterday, then the Mac slept 18:00 to 08:00: 11h awake, not 25h.
        let night = [crate::clock::Sleep { from: time::parse_rfc3339("2026-10-06T18:00:00Z").unwrap(), to: time::parse_rfc3339("2026-10-07T08:00:00Z").unwrap() }];
        assert_eq!(stale(&items, 24, |t| crate::clock::awake_between(&night, t, now)), Vec::<Id>::new());
        assert_eq!(stale(&items, 10, |t| crate::clock::awake_between(&night, t, now)), vec!["approval".to_string()]);
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;

    fn v(c: &[&str]) -> Vec<String> {
        c.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn commands_are_whole_single_lines() {
        assert!(run_commands_ok(&v(&["gh pr merge 12 --squash", "git pull"])).is_ok());
        assert!(run_commands_ok(&[]).unwrap_err().contains("at least one"));
        assert!(run_commands_ok(&v(&["ls", ""])).unwrap_err().contains("empty"));
        assert!(run_commands_ok(&v(&["ls\nrm -rf x"])).unwrap_err().contains("one line"));
        assert!(run_commands_ok(&v(&["ls\r"])).unwrap_err().contains("one line"));
        assert!(run_commands_ok(&v(&["ls \x1b[A"])).unwrap_err().contains("control"));
        assert!(run_commands_ok(&vec!["ls".to_string(); RUN_MAX_COMMANDS + 1]).is_err());
    }

    #[test]
    fn the_line_runs_each_after_the_last_succeeds() {
        assert_eq!(run_line("!", &v(&["gh pr merge 12", "git pull"])), "!gh pr merge 12 && git pull");
        assert_eq!(run_line("", &v(&["make"])), "make");
    }
}
