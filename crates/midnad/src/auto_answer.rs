//! Claude permission prompts a midna rule already allows.
//!
//! midna answers a PreToolUse with "allow" when a rule allows the call, which skips Claude's
//! prompt for most tools. Claude still asks about some tools on every use (2.1.334: an MCP tool
//! that deletes). For those the `PermissionRequest` hook answers "allow" as well (`midna hook`),
//! and if the dialog shows anyway, this presses "Yes" in it. One "approve always" in midna then
//! covers a whole batch of the same call, instead of a prompt per call.
//!
//! The dialog doesn't name the call the way rules match it, so a key is only pressed while every
//! prompt the terminal has open (`AgentRt::asking`) is one a rule allows: then so is the one on
//! screen. While any other is open, the human answers, as before. Only rules the human made
//! count (approving with a scope, or `rules add` from their own CLI): an agent's never does.
use crate::agent_state::{Prompt, prompt_keys, screen_prompt, tool_value};
use crate::daemon::Daemon;
use midna_proto::*;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(100);
const KEY_GAP: Duration = Duration::from_millis(80);
/// The answerer stops after this long without pressing anything.
const IDLE: Duration = Duration::from_secs(15);
/// The same dialog still on screen this long after its keys: they were lost; press again.
const SAME: Duration = Duration::from_secs(3);

/// One open permission prompt: the call as rules match it, and the subagent that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub value: String,
    pub agent_id: Option<String>,
}

/// Fold a Claude hook into the terminal's open prompts. True when it is a `PermissionRequest`
/// a rule allows: midna answers it, so it raises no needs-you item.
pub fn on_hook(d: &Arc<Daemon>, sid: &str, ev: &str, p: &Value) -> bool {
    let agent_id = p.get("agent_id").and_then(Value::as_str).map(str::to_string);
    let tool = p.get("tool_name").and_then(Value::as_str);
    match ev {
        "PermissionRequest" if tool.is_some_and(|t| t != "AskUserQuestion") => {
            let value = tool_value(p);
            let allowed = allows(d, sid, &value).is_some();
            d.core().agents.entry(sid.to_string()).or_default().asking.push(Ask { value, agent_id });
            if allowed {
                start(d, sid);
            }
            allowed
        }
        "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" if tool.is_some() => {
            let value = tool_value(p);
            let left = {
                let mut core = d.core();
                let Some(a) = core.agents.get_mut(sid) else { return false };
                let exact = a.asking.iter().position(|x| x.value == value && x.agent_id == agent_id);
                if let Some(i) = exact.or_else(|| a.asking.iter().position(|x| x.value == value)) {
                    a.asking.remove(i);
                }
                !a.asking.is_empty()
            };
            // The human answered one that needed them: the rest may be midna's to answer.
            if left {
                start(d, sid);
            }
            false
        }
        // A turn's end closes its prompts: the main thread's on Stop, a subagent's on its own.
        "Stop" | "StopFailure" => {
            retain(d, sid, |x| x.agent_id.is_some());
            false
        }
        "SubagentStop" => {
            retain(d, sid, |x| x.agent_id != agent_id);
            false
        }
        "SessionStart" | "SessionEnd" => {
            retain(d, sid, |_| false);
            false
        }
        _ => false,
    }
}

fn retain(d: &Daemon, sid: &str, keep: impl Fn(&Ask) -> bool) {
    if let Some(a) = d.core().agents.get_mut(sid) {
        a.asking.retain(|x| keep(x));
    }
}

/// The rule that allows this call in this terminal, if one does and the human made it.
/// Agents may add allow rules themselves; one of those must never click through a prompt
/// Claude puts in front of the human.
fn allows(d: &Daemon, sid: &str, value: &str) -> Option<Rule> {
    let a = action(d, sid, value);
    let r = crate::rpc::policy::check_now(d, &a);
    if r.decision != Effect::Allow || r.source != DecisionSource::Rule {
        return None;
    }
    r.rule.filter(|rule| rule.added_by.kind == ActorKind::Human)
}

fn action(d: &Daemon, sid: &str, value: &str) -> PolicyAction {
    PolicyAction { kind: ActionKind::Tool, value: value.to_string(), session: Some(sid.to_string()), project: crate::rpc::session_project(d, Some(sid)) }
}

/// The oldest open prompt no rule allows: the one a needs-you item is about.
pub fn first_unallowed(d: &Daemon, sid: &str) -> Option<PolicyAction> {
    let asking = d.core().agents.get(sid).map(|a| a.asking.clone()).unwrap_or_default();
    asking.iter().find(|x| allows(d, sid, &x.value).is_none()).map(|x| action(d, sid, &x.value))
}

/// Every open prompt is one a rule allows (and there is one).
pub fn all_allowed(d: &Daemon, sid: &str) -> bool {
    let asking = d.core().agents.get(sid).map(|a| a.asking.clone()).unwrap_or_default();
    !asking.is_empty() && asking.iter().all(|x| allows(d, sid, &x.value).is_some())
}

/// Start the answerer for this terminal, unless it runs already.
pub fn start(d: &Arc<Daemon>, sid: &str) {
    {
        let mut core = d.core();
        let a = core.agents.entry(sid.to_string()).or_default();
        if a.answering || a.asking.is_empty() {
            return;
        }
        a.answering = true;
    }
    let d = d.clone();
    let sid = sid.to_string();
    std::thread::spawn(move || run(&d, &sid));
}

fn run(d: &Daemon, sid: &str) {
    // The screen tail last answered, and when: its keys may not have landed yet. A dialog
    // already up as this starts may be one the human's approval is answering right now.
    let mut last: Option<(Vec<String>, Instant)> = d.rt(sid).and_then(|rt| rt.read(true)).map(|(s, _, _)| (tail(&s), Instant::now()));
    let mut busy_at = Instant::now();
    loop {
        std::thread::sleep(TICK);
        let asking = {
            let mut core = d.core();
            let gone = !core.rt.contains_key(sid);
            let a = core.agents.entry(sid.to_string()).or_default();
            if a.asking.is_empty() || busy_at.elapsed() > IDLE || gone {
                // Decided under the lock `start` checks, so a new prompt can't slip between.
                a.answering = false;
                return;
            }
            a.asking.clone()
        };
        let rules: Option<Vec<Rule>> = asking.iter().map(|x| allows(d, sid, &x.value)).collect();
        // One the human must answer is open: wait (it may be the one on screen).
        let Some(rules) = rules else { continue };
        let Some(rt) = d.rt(sid) else { continue };
        let Some((screen, _, _)) = rt.read(true) else { continue };
        let Some(prompt @ Prompt::Claude(_)) = screen_prompt(&screen) else {
            last = None;
            continue;
        };
        let tail = tail(&screen);
        if last.as_ref().is_some_and(|(t, at)| *t == tail && at.elapsed() < SAME) {
            continue;
        }
        for (i, k) in prompt_keys(&prompt, true).into_iter().enumerate() {
            if i > 0 {
                std::thread::sleep(KEY_GAP);
            }
            rt.key(k);
        }
        last = Some((tail, Instant::now()));
        busy_at = Instant::now();
        // Claude shows its prompts oldest first.
        let a = action(d, sid, &asking[0].value);
        let res = CheckResult { decision: Effect::Allow, rule: rules.into_iter().next(), trace: vec![], source: DecisionSource::Rule };
        crate::rpc::policy::fire(d, &a, &Actor::system(), &res);
    }
}

fn tail(screen: &[String]) -> Vec<String> {
    let lines: Vec<String> = screen.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(25)..].to_vec()
}
