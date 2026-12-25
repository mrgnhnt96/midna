//! An agent midna started that exits leaves a login shell behind in the same terminal
//! (`agents.shell_on_exit`), below the agent's last screen.
mod common;
use common::*;
use midna_proto::Client;
use serde_json::{Value, json};

/// A fake agent that prints a line and exits.
fn fake_agent(tag: &str, secs: &str) -> String {
    script(tmp().join(format!("midna-soe-{}-{tag}.sh", std::process::id())), &format!("echo AGENT-BYE\nsleep {secs}\n"))
}

fn start(tag: &str) -> TestDaemon {
    start_for(tag, "0.3")
}

/// With an agent that runs for `secs` seconds.
fn start_for(tag: &str, secs: &str) -> TestDaemon {
    // The shell left behind is $SHELL: keep it free of the user's dotfiles. Windows ignores a
    // SHELL that isn't a Windows path, so there it's PowerShell, the default.
    unsafe { std::env::set_var("SHELL", "/bin/sh") };
    let bin = fake_agent(tag, secs);
    TestDaemon::start_with(move |c| c.agent_bin = Some(bin))
}

fn get(h: &mut Client, sid: &str) -> Value {
    call(h, "session.get", json!({ "id": sid }))
}

#[test]
fn an_exited_agent_becomes_a_shell_below_its_last_screen() {
    let d = start("on");
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": tmp() }))["id"].as_str().unwrap().to_string();
    let s = wait_for(10, "the shell", || {
        let s = get(&mut h, &sid);
        (s["kind"] == "shell" && !s["pid"].is_null()).then_some(s)
    });
    assert!(s["agent"].is_null(), "{s}");
    // A login shell. On Windows that's PowerShell (unless MIDNA_SHELL names another), without its banner.
    let shell = s["command"][0].as_str().unwrap_or_default().to_ascii_lowercase();
    let pwsh = cfg!(windows) && (shell.ends_with("powershell.exe") || shell.ends_with("pwsh.exe"));
    assert_eq!(s["command"][1], if pwsh { "-NoLogo" } else { "-l" }, "{s}");
    assert_eq!(s["status"]["state"], "idle", "{s}");
    assert_eq!(s["status"]["reason"], "claude exited", "{s}");
    assert!(read(&mut h, &sid).contains("AGENT-BYE"), "the agent's screen carries over");
    let sum = if pwsh { "echo SHELL-$(40+2)" } else { "echo SHELL-$((40+2))" };
    call(&mut h, "session.input", json!({ "id": sid, "text": sum, "enter": true }));
    wait_for(10, "the shell to answer", || read(&mut h, &sid).contains("SHELL-42").then_some(()));
    assert!(read(&mut h, &sid).contains("AGENT-BYE"));
}

#[test]
fn off_leaves_the_agent_exited() {
    let d = start("off");
    let mut h = d.human();
    call(&mut h, "settings.set", json!({ "key": "agents.shell_on_exit", "value": false }));
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": tmp() }))["id"].as_str().unwrap().to_string();
    wait_for(10, "exit", || (get(&mut h, &sid)["status"]["state"] == "exited").then_some(()));
    std::thread::sleep(std::time::Duration::from_millis(500));
    let s = get(&mut h, &sid);
    assert_eq!(s["kind"], "agent", "{s}");
    assert!(s["pid"].is_null(), "{s}");
}

fn shell_after_exit(h: &mut Client, sid: &str) {
    wait_for(10, "the shell", || {
        let s = get(h, sid);
        (s["kind"] == "shell" && !s["pid"].is_null()).then_some(())
    });
}

fn closed_record(h: &mut Client, sid: &str) -> Value {
    call(h, "session.close", json!({ "id": sid, "force": true }));
    let list = call(h, "summary.list", json!({}));
    list["closed"].as_array().unwrap().iter().find(|c| c["id"] == sid).cloned().unwrap_or_else(|| panic!("no record of {sid}: {list}"))
}

#[test]
fn a_shell_left_by_an_agent_keeps_its_conversation_for_the_summary() {
    let d = start_for("conv", "1.5");
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": "/tmp", "agent_args": ["--model", "opus"] }))["id"]
        .as_str()
        .unwrap()
        .to_string();
    call(&mut d.agent(Some(&sid)), "agent.hook", json!({ "agent": "claude", "event": "SessionStart", "payload": { "session_id": "conv-7", "cwd": "/tmp" } }));
    shell_after_exit(&mut h, &sid);
    let c = closed_record(&mut h, &sid);
    assert_eq!(c["kind"], "agent", "the record reopens the conversation, not a shell: {c}");
    assert_eq!(c["agent"], "claude", "{c}");
    assert_eq!(c["conversation_id"], "conv-7", "{c}");
    assert_eq!(c["agent_args"], json!(["--model", "opus"]), "{c}");

    // Resuming it starts the agent in that conversation.
    let r = call(&mut h, "summary.resume", json!({ "id": sid }));
    let cmd = r["session"]["command"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(r["session"]["kind"], "agent");
    assert!(cmd.windows(2).any(|w| w == ["--resume", "conv-7"]), "{cmd:?}");
}

#[test]
fn a_resumed_agent_that_dies_before_its_first_hook_keeps_the_conversation() {
    let d = start("resume");
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": "/tmp", "resume": "conv-9" }))["id"].as_str().unwrap().to_string();
    shell_after_exit(&mut h, &sid);
    let c = closed_record(&mut h, &sid);
    assert_eq!(c["kind"], "agent", "{c}");
    assert_eq!(c["conversation_id"], "conv-9", "{c}");
    assert_eq!(c["cwd"], "/tmp", "{c}");
}

#[test]
fn a_plain_shell_records_no_conversation() {
    let d = start("plain");
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "shell", "cwd": "/tmp", "command": ["/bin/sh"] }))["id"].as_str().unwrap().to_string();
    let c = closed_record(&mut h, &sid);
    assert_eq!(c["kind"], "shell", "{c}");
    assert!(c["conversation_id"].is_null(), "{c}");
}
