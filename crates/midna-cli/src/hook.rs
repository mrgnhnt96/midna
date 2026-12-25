//! `midna hook <claude|codex> [event]`: the agent hook bridge.
//!
//!   claude: hook JSON on stdin -> agent.hook. For PreToolUse also policy.request, printing
//!           Claude's decision JSON (allow/deny/ask) only when midna has an opinion. For Stop,
//!           prints a block when midnad says the turn mustn't end yet (`stop_block`).
//!   claude statusline: reports cost, prints a short status line.
//!   codex notify '<json>': Codex's legacy notify (payload is the last argv).
//!   codex notify -- PREV… '<json>': the same, then runs the notify command that was there
//!           before with the payload (Windows, where no sh wrapper does that).
//!
//! Never breaks the agent: every failure exits 0 without output. `--global` marks the entries
//! `midna hooks install` writes into the agents' global config.
use crate::args::Args;
use crate::{Fail, Res};
use midna_proto::Client;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;

pub fn run(a: &Args) -> Res {
    let agent = a.need(1, "agent (claude|codex)")?.to_string();
    if !matches!(agent.as_str(), "claude" | "codex") {
        return Err(Fail::Usage(format!("unknown agent `{agent}`")));
    }
    let notify = a.pos.get(2).map(String::as_str) == Some("notify");
    let r = report(a, &agent);
    if notify && let Some((payload, previous)) = a.rest.split_last()
        && !previous.is_empty()
    {
        // The payload is JSON, whose `"` and `&` a batch file's cmd would misread.
        #[cfg(windows)]
        let previous = crate::shim::unbatch(previous.to_vec(), None);
        let (prog, args) = previous.split_first().unwrap();
        let code = std::process::Command::new(prog).args(args).arg(payload).status().map_or(127, |s| s.code().unwrap_or(1));
        std::process::exit(code);
    }
    r
}

fn report(a: &Args, agent: &str) -> Res {
    let arg_event = a.pos.get(2).cloned();
    let raw = if arg_event.as_deref() == Some("notify") {
        a.rest.last().or(a.pos.last()).cloned().unwrap_or_default()
    } else {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        s
    };
    let payload: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw.clone()));
    let event = match arg_event.as_deref() {
        Some("statusline") => "statusline".to_string(),
        other => payload
            .get("hook_event_name")
            .or(payload.get("type"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or(other.map(str::to_string))
            .unwrap_or_else(|| "unknown".into()),
    };
    // Outside a midna terminal there is nothing to report to. `--global` = the entry
    // `hooks.install` put in the agent's global config: it stands down when midna already
    // added its own hooks to this agent (they would report everything twice).
    let in_midna = std::env::var("MIDNA_SESSION").is_ok_and(|s| !s.is_empty());
    let injected = std::env::var("MIDNA_HOOKS_INJECTED").is_ok_and(|s| !s.is_empty());
    if a.has("global") && injected {
        return Ok(());
    }
    let client = if in_midna { Client::connect_default().ok() } else { None };
    if event == "statusline" {
        if let Some(mut c) = client {
            let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = c.call_value("agent.hook", json!({ "agent": agent, "event": event, "payload": payload }));
        }
        println!("{}", status_line(&payload));
        return Ok(());
    }
    let Some(mut c) = client else { return Ok(()) };
    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
    // agent.hook fails when midnad doesn't place this process in a midna terminal (e.g. an app
    // started from one inherited MIDNA_SESSION): then midna's policy must not touch it either.
    let result = c.call_value("agent.hook", json!({ "agent": agent, "event": event, "payload": payload }));
    let reported = result.is_ok();
    if agent == "claude" && event == "Stop"
        && let Some(out) = result.as_ref().ok().and_then(stop_block) {
            println!("{out}");
        }
    if reported && agent == "claude" && event == "PreToolUse" {
        // policy.request may block while the human decides.
        let _ = c.set_read_timeout(None);
        let action = json!({ "kind": "tool", "value": tool_value(&payload) });
        if let Ok(r) = c.call_value("policy.request", json!({ "action": action }))
            && let Some(out) = claude_decision(&r) {
                println!("{out}");
            }
    }
    // Claude still asks about some tools a PreToolUse "allow" covered (an MCP tool that
    // deletes): a rule that allows the call answers that prompt too.
    if reported && agent == "claude" && event == "PermissionRequest" {
        let action = json!({ "kind": "tool", "value": tool_value(&payload) });
        if let Ok(r) = c.call_value("policy.check", json!({ "action": action }))
            && let Some(out) = permission_allow(&r) {
                println!("{out}");
            }
    }
    Ok(())
}

/// Claude PermissionRequest output: allow when a rule the human made allows the call, else None
/// (the human answers, in Claude or in midna). An agent's own allow rule never answers for them.
pub fn permission_allow(r: &Value) -> Option<Value> {
    let ruled = r.get("decision").and_then(Value::as_str) == Some("allow")
        && r.get("source").and_then(Value::as_str) == Some("rule")
        && r.pointer("/rule/added_by/kind").and_then(Value::as_str) == Some("human");
    ruled.then(|| json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": { "behavior": "allow" } } }))
}

/// `Bash(git push)`, `Edit(/path/file.rs)`, `WebFetch(https://…)`, or just the tool name.
pub fn tool_value(p: &Value) -> String {
    let name = p.get("tool_name").and_then(Value::as_str).unwrap_or("unknown");
    let input = p.get("tool_input").cloned().unwrap_or(Value::Null);
    let arg = ["command", "file_path", "notebook_path", "path", "url", "pattern", "query"]
        .iter()
        .find_map(|k| input.get(k).and_then(Value::as_str));
    match arg {
        Some(a) => format!("{name}({a})"),
        None => name.to_string(),
    }
}

/// Claude PreToolUse output, or None when midna has no opinion (Claude's own flow decides).
pub fn claude_decision(r: &Value) -> Option<Value> {
    let decision = r.get("decision")?.as_str()?;
    let source = r.get("source").and_then(Value::as_str).unwrap_or("");
    let permission = match (decision, source) {
        // `launch`: an ask rule stepped aside for the terminal's own --allowedTools.
        (_, "default" | "launch") => return None,
        ("allow", _) => "allow",
        ("deny", _) => "deny",
        _ => "ask",
    };
    let reason = r.get("reason").and_then(Value::as_str).unwrap_or("midna policy");
    Some(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": permission,
            "permissionDecisionReason": format!("midna: {reason}"),
        }
    }))
}

/// Claude Stop output when midnad's `agent.hook` result says the turn must go on (`block`).
pub fn stop_block(r: &Value) -> Option<Value> {
    let reason = r.get("block")?.as_str()?;
    Some(json!({ "decision": "block", "reason": reason }))
}

fn status_line(p: &Value) -> String {
    let model = p.pointer("/model/display_name").and_then(Value::as_str).unwrap_or("claude");
    match p.pointer("/cost/total_cost_usd").and_then(Value::as_f64) {
        Some(c) => format!("{model} · ${c:.2}"),
        None => model.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        assert_eq!(tool_value(&json!({"tool_name": "Bash", "tool_input": {"command": "ls -la"}})), "Bash(ls -la)");
        assert_eq!(tool_value(&json!({"tool_name": "TodoWrite", "tool_input": {}})), "TodoWrite");
    }

    #[test]
    fn a_rule_allow_answers_a_permission_request() {
        let human = json!({"added_by": {"kind": "human"}});
        let out = permission_allow(&json!({"decision": "allow", "source": "rule", "rule": human})).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
        // No rule (Claude's own flow decides), a deny or an ask: the human answers.
        assert!(permission_allow(&json!({"decision": "allow", "source": "default"})).is_none());
        // An allow rule an agent added doesn't answer for the human.
        assert!(permission_allow(&json!({"decision": "allow", "source": "rule", "rule": {"added_by": {"kind": "agent"}}})).is_none());
        assert!(permission_allow(&json!({"decision": "deny", "source": "rule"})).is_none());
        assert!(permission_allow(&json!({"decision": "ask", "source": "rule"})).is_none());
    }

    #[test]
    fn a_stop_blocks_only_when_midnad_says_so() {
        assert!(stop_block(&json!({"ok": true, "status": "working"})).is_none());
        let b = stop_block(&json!({"ok": true, "block": "send it as a snippet"})).unwrap();
        assert_eq!(b, json!({"decision": "block", "reason": "send it as a snippet"}));
    }

    #[test]
    fn decisions() {
        assert!(claude_decision(&json!({"decision": "allow", "source": "default"})).is_none());
        assert!(claude_decision(&json!({"decision": "allow", "source": "launch"})).is_none());
        let d = claude_decision(&json!({"decision": "deny", "source": "rule", "reason": "rule r_1"})).unwrap();
        assert_eq!(d["hookSpecificOutput"]["permissionDecision"], "deny");
        let d = claude_decision(&json!({"decision": "ask", "source": "timeout"})).unwrap();
        assert_eq!(d["hookSpecificOutput"]["permissionDecision"], "ask");
        // A monitor grant's allow is an answer: it gets past Claude's own check (auto mode too).
        let d = claude_decision(&json!({"decision": "allow", "source": "monitor", "reason": "this terminal's monitor grant covers it"})).unwrap();
        assert_eq!(d["hookSpecificOutput"]["permissionDecision"], "allow");
    }
}
