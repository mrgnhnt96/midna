//! Tool hooks that arrive with no turn around them. Claude Code (2.1.340) runs the tools of a
//! prompt it predicts the human will send next ahead of time: a PreToolUse with no prompt hook
//! before it and no PostToolUse or Stop after, while its title stays stopped (`✳`). The
//! terminal must not stay working, or a message queued for when it's idle never goes out.
//! The agent is a script that sets the title the real one does and echoes what it's sent.
mod common;
use common::*;
use midna_proto::Client;
use serde_json::{Value, json};
use std::time::Duration;

fn script(tag: &str, title: &str) -> std::path::PathBuf {
    let bin = std::path::PathBuf::from(format!("/tmp/midna-sth-{}-{tag}.sh", std::process::id()));
    let body = format!("#!/bin/sh\nprintf '\\033]0;{title} work\\007'\nwhile read l; do echo \"got $l\"; done\n");
    std::fs::write(&bin, body).unwrap();
    std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    bin
}

fn hook(a: &mut Client, ev: &str, payload: Value) {
    call(a, "agent.hook", json!({ "agent": "claude", "event": ev, "payload": payload }));
}

fn state(h: &mut Client, sid: &str) -> String {
    call(h, "session.get", json!({ "id": sid }))["status"]["state"].as_str().unwrap().to_string()
}

/// A Claude terminal (titled `title`) that has finished one turn.
fn after_a_turn(d: &TestDaemon, h: &mut Client, title: &str) -> (String, Client) {
    let sid = call(h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": "/tmp", "cols": 120 }))["id"].as_str().unwrap().to_string();
    wait_for(10, "the agent's title", || call(h, "session.get", json!({ "id": sid }))["title"].as_str().filter(|t| t.starts_with(title)).map(|_| ()));
    let mut a = d.agent(Some(&sid));
    hook(&mut a, "UserPromptSubmit", json!({ "prompt": "plan the goal" }));
    hook(&mut a, "Stop", json!({}));
    assert_eq!(state(h, &sid), "done");
    (sid, a)
}

#[test]
fn a_tool_call_outside_a_turn_settles_back_and_the_queue_delivers() {
    let bin = script("stopped", "\\342\\234\\263");
    let b = bin.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(b));
    let mut h = d.human();
    let (sid, mut a) = after_a_turn(&d, &mut h, "✳");

    // The predicted prompt's tool: working for a moment, then back to done with the title still stopped.
    hook(&mut a, "PreToolUse", json!({ "tool_name": "Bash", "tool_input": { "command": "tb goal show G337" } }));
    assert_eq!(state(&mut h, &sid), "working");
    wait_for(10, "back to done", || (state(&mut h, &sid) == "done").then_some(()));
    let status = call(&mut h, "session.get", json!({ "id": sid }))["status"].clone();
    assert_eq!(status["reason"], "tool call outside a turn", "{status}");
    let turns = call(&mut h, "events.list", json!({ "filter": { "kinds": ["agent.turn_"] } }));
    assert_eq!(turns.as_array().unwrap().len(), 2, "no turn opened or ended for it: {turns}");

    // A message queued for when it's idle goes out.
    call(&mut h, "queue.add", json!({ "session": sid, "text": "board says done", "when": { "kind": "idle" } }));
    wait_for(20, "the queued message typed", || read(&mut h, &sid).contains("got board says done").then_some(()));
    let _ = std::fs::remove_file(bin);
}

#[test]
fn a_tool_call_outside_a_turn_stays_working_while_the_title_spins() {
    // Claude takes a prompt the human queued in its own input box as soon as a turn stops: the
    // prompt hook fired before that Stop, so the next turn's tools arrive with no turn open.
    // Its title spins: it really is working.
    let bin = script("spinning", "\\342\\227\\220");
    let b = bin.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(b));
    let mut h = d.human();
    let (sid, mut a) = after_a_turn(&d, &mut h, "◐");
    hook(&mut a, "PreToolUse", json!({ "tool_name": "Bash", "tool_input": { "command": "tb notify-me --list" } }));
    assert_eq!(state(&mut h, &sid), "working");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(state(&mut h, &sid), "working");
    let _ = std::fs::remove_file(bin);
}
