//! Approvals that outlive what they were about, forced closes without the human, no-wait
//! calls, projects an agent's open created, and Claude's folder-trust dialog as needs-you.
mod common;
use common::*;
use midna_proto::error::{HUMAN_ONLY, PENDING, REFUSED};
use midna_proto::{Client, ClientError};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;

fn approvals(h: &mut Client) -> Vec<Value> {
    call(h, "needs_you.list", json!({})).as_array().unwrap().iter().filter(|n| n["kind"] == "approval").cloned().collect()
}

fn wait_approval(h: &mut Client) -> Value {
    wait_for(5, "approval item", || approvals(h).into_iter().next())
}

#[test]
fn approval_is_withdrawn_when_its_target_closes() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let asker = open_sh(&mut h);
    let target = open_sh(&mut h);
    let mut a = d.agent(Some(&asker));
    let t = {
        let target = target.clone();
        std::thread::spawn(move || a.call_value("session.close", json!({ "id": target, "force": true })))
    };
    let item = wait_approval(&mut h);
    assert_eq!(item["approval"]["action"]["value"], format!("close --force {target}"));
    assert_eq!(item["approval"]["target_session"], target.as_str());
    // The agent (or the human) closes the target another way: the question is moot.
    call(&mut h, "session.close", json!({ "id": target }));
    let e = match t.join().unwrap() {
        Err(ClientError::Rpc(e)) => e,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(e.code, REFUSED);
    assert!(e.message.contains("withdrawn") && e.message.contains(&format!("terminal {target} closed")), "{}", e.message);
    assert!(approvals(&mut h).is_empty(), "nothing left in Needs you");
    let g = call(&mut h, "needs_you.get", json!({ "id": item["id"] }));
    assert_eq!(g["state"], "withdrawn");
    assert_eq!(g["resolution"]["kind"], "withdrawn");
}

#[test]
fn approval_is_withdrawn_when_the_asker_goes_away() {
    let d = TestDaemon::start();
    let mut h = d.human();
    call(&mut h, "rule.add", json!({ "effect": "ask", "matcher": { "kind": "command", "pattern": "deploy*" } }));

    // Its terminal closes: the blocked call gets a deny with source `withdrawn`.
    let asker = open_sh(&mut h);
    let mut a = d.agent(Some(&asker));
    let t = std::thread::spawn(move || a.call_value("policy.request", json!({ "action": { "kind": "command", "value": "deploy prod" }, "timeout_secs": 30 })).unwrap());
    wait_approval(&mut h);
    call(&mut h, "session.close", json!({ "id": asker }));
    let r = t.join().unwrap();
    assert_eq!((r["decision"].as_str(), r["source"].as_str()), (Some("deny"), Some("withdrawn")));
    assert!(approvals(&mut h).is_empty());

    // Its connection drops (the hook process was killed): the item goes within a second or so.
    let mut s = midna_proto::ipc::UnixStream::connect(d.socket()).unwrap();
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "policy.request", "params": { "caller": { "role": "agent" }, "action": { "kind": "command", "value": "deploy staging" }, "timeout_secs": 30 } });
    s.write_all(format!("{req}\n").as_bytes()).unwrap();
    let item = wait_approval(&mut h);
    drop(s);
    wait_for(5, "withdrawn after disconnect", || approvals(&mut h).is_empty().then_some(()));
    let g = call(&mut h, "needs_you.get", json!({ "id": item["id"] }));
    assert_eq!(g["state"], "withdrawn");
    assert!(g["resolution"]["reason"].as_str().unwrap().contains("disconnected"), "{g}");
}

#[test]
fn may_force_close_lets_agents_close_without_asking() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let me = open_sh(&mut h);
    let mut a = d.agent(Some(&me));
    // Human only: an agent can't turn it on for itself.
    assert_eq!(call_err(&mut a, "settings.set", json!({ "key": "agents.may_force_close", "value": true })).code, HUMAN_ONLY);
    for n in approvals(&mut h) {
        call(&mut h, "needs_you.resolve", json!({ "id": n["id"], "resolution": { "kind": "deny" } }));
    }
    assert_eq!(call(&mut h, "settings.get", json!({ "key": "agents.may_force_close" }))["value"], false);
    call(&mut h, "settings.set", json!({ "key": "agents.may_force_close", "value": true }));

    // A working terminal, closed with force: no approval.
    let busy = open_sh(&mut h);
    call(&mut d.agent(Some(&busy)), "agent.hook", json!({ "agent": "claude", "event": "UserPromptSubmit", "payload": {} }));
    call(&mut a, "session.close", json!({ "id": busy, "force": true }));
    assert!(approvals(&mut h).is_empty());
    assert!(call_err(&mut h, "session.get", json!({ "id": busy })).message.contains(&busy));
    // Plain close of someone else's idle terminal, even with may_close_idle off.
    call(&mut h, "settings.set", json!({ "key": "agents.may_close_idle", "value": false }));
    let idle = open_sh(&mut h);
    call(&mut a, "session.close", json!({ "id": idle }));
    // A rule still wins.
    call(&mut h, "rule.add", json!({ "effect": "deny", "matcher": { "kind": "cli", "pattern": "close --force*" } }));
    let other = open_sh(&mut h);
    assert_eq!(call_err(&mut a, "session.close", json!({ "id": other, "force": true })).code, REFUSED);
}

#[test]
fn no_wait_returns_the_needs_you_id_and_finishes_later() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let me = open_sh(&mut h);
    let target = open_sh(&mut h);
    let mut a = d.agent(Some(&me)).no_wait();
    let t0 = std::time::Instant::now();
    let e = call_err(&mut a, "session.close", json!({ "id": target, "force": true }));
    assert!(t0.elapsed() < std::time::Duration::from_secs(3), "returned at once");
    assert_eq!(e.code, PENDING, "{}", e.message);
    let nid = e.data.unwrap()["needs_you_id"].as_str().unwrap().to_string();
    let g = call(&mut a, "needs_you.get", json!({ "id": nid }));
    assert_eq!((g["state"].as_str(), g["item"]["id"].as_str()), (Some("open"), Some(nid.as_str())));
    // Calls that need nobody answer normally.
    assert_eq!(call(&mut a, "session.rename", json!({ "id": me, "name": "board" }))["name"], "board");

    // The human approves later; the close happens then, and needs_you.get says how it went.
    let waiter = {
        let mut a = d.agent(Some(&me));
        let nid = nid.clone();
        std::thread::spawn(move || call(&mut a, "needs_you.get", json!({ "id": nid, "wait_secs": 20 })))
    };
    std::thread::sleep(std::time::Duration::from_millis(600));
    call(&mut h, "needs_you.resolve", json!({ "id": nid, "resolution": { "kind": "approve", "scope": { "kind": "once" } } }));
    let g = waiter.join().unwrap();
    assert_eq!(g["state"], "resolved");
    assert_eq!(g["resolution"]["kind"], "approve");
    assert_eq!(g["result"], json!({ "ok": true }), "{g}");
    wait_for(5, "target closed", || call(&mut h, "session.list", json!({})).as_array().unwrap().iter().all(|s| s["id"] != target.as_str()).then_some(()));

    // A denial ends up as the call's error.
    let target = open_sh(&mut h);
    let e = call_err(&mut a, "session.close", json!({ "id": target, "force": true }));
    let nid = e.data.unwrap()["needs_you_id"].as_str().unwrap().to_string();
    call(&mut h, "needs_you.resolve", json!({ "id": nid, "resolution": { "kind": "deny" } }));
    let g = call(&mut a, "needs_you.get", json!({ "id": nid, "wait_secs": 10 }));
    assert_eq!(g["state"], "resolved");
    assert_eq!(g["error"]["code"], REFUSED, "{g}");
    assert!(call(&mut h, "session.get", json!({ "id": target }))["id"].is_string(), "still open");
    assert_eq!(call_err(&mut a, "needs_you.get", json!({ "id": "n_nope" })).code, 3);
}

#[test]
fn agents_may_remove_projects_their_open_created() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let dir = tmp().join(format!("midna-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut a = d.agent(None);
    let s = call(&mut a, "session.open", json!({ "kind": "shell", "cwd": dir, "command": [sh()] }));
    let (sid, pid) = (s["id"].as_str().unwrap().to_string(), s["project_id"].as_str().unwrap().to_string());
    let p = call(&mut h, "project.list", json!({})).as_array().unwrap().iter().find(|p| p["id"] == pid.as_str()).cloned().unwrap();
    assert_eq!(p["auto_created"], true);
    // Not while a terminal runs in it (that becomes the usual human approval).
    assert_eq!(call_err(&mut a, "project.remove", json!({ "id": pid })).code, HUMAN_ONLY);
    call(&mut a, "session.close", json!({ "id": sid }));
    call(&mut a, "project.remove", json!({ "id": pid }));
    assert!(call(&mut h, "project.list", json!({})).as_array().unwrap().iter().all(|p| p["id"] != pid.as_str()));

    // A project the human added stays human only.
    let mine = call(&mut h, "project.add", json!({ "path": dir }));
    assert!(mine.get("auto_created").is_none());
    assert_eq!(call_err(&mut a, "project.remove", json!({ "id": mine["id"] })).code, HUMAN_ONLY);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stand-in for `claude` that draws Claude Code 2.1.288's folder-trust dialog, records every
/// byte typed at it, and once Enter picks a choice draws an input box ("Yes": a down arrow came
/// first) or exits ("No, exit" is highlighted), as Claude does. A down arrow moves the highlight
/// onto "Yes" and redraws the dialog.
struct FakeTrust {
    dir: PathBuf,
}

impl FakeTrust {
    fn new(tag: &str) -> FakeTrust {
        let dir = tmp().join(format!("midna-trust-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = format!("{}/tests/fixtures/claude-2.1.288-trust-folder.screen.txt", env!("CARGO_MANIFEST_DIR"));
        // Raw input: `tty` on Unix. Windows has no termios: its console gets VT output and VT
        // input without line input or echo, which is how Claude Code reads keys there.
        let (vt, raw) = if cfg!(windows) {
            ("import ctypes; k = ctypes.windll.kernel32; k.SetConsoleMode(k.GetStdHandle(-11), 7)", "k.SetConsoleMode(k.GetStdHandle(-10), 0x200)")
        } else {
            ("", "import tty; tty.setraw(0)")
        };
        // Debug-quoted paths are Python string literals, Windows backslashes included.
        let script = format!(
            "#!/usr/bin/env python3\n\
             import os, sys\n\
             {vt}\n\
             screen = [l.rstrip() for l in open({fixture:?}, encoding='utf-8').read().splitlines()]\n\
             while screen and not screen[-1]: screen.pop()\n\
             sys.stdout.write('\\x1b[H\\x1b[2J' + '\\r\\n'.join(screen)); sys.stdout.flush()\n\
             d = {d:?}\n\
             real = lambda p: os.path.normcase(os.path.realpath(p))\n\
             keys = os.path.join(os.getcwd(), 'keys') if real(os.getcwd()).startswith(os.path.join(real(d), '')) else os.path.join(d, 'keys')\n\
             {raw}\n\
             while True:\n\
             \x20   b = os.read(0, 64)\n\
             \x20   if not b: break\n\
             \x20   open(keys, 'ab').write(b)\n\
             \x20   if b'\\x1b[B' in b:\n\
             \x20       screen = [l.replace('❯ No', '  No').replace('  Yes', '❯ Yes') for l in screen]\n\
             \x20       sys.stdout.write('\\x1b[H\\x1b[2J' + '\\r\\n'.join(screen)); sys.stdout.flush()\n\
             \x20   if b'\\r' in b and b'\\x1b[B' not in open(keys, 'rb').read(): break\n\
             \x20   if b'\\r' in b:\n\
             \x20       sys.stdout.write('\\x1b[H\\x1b[2J  welcome\\r\\n> '); sys.stdout.flush()\n",
            d = dir
        );
        let bin = dir.join("claude");
        #[cfg(unix)]
        {
            std::fs::write(&bin, script).unwrap();
            std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        // Windows runs no script by its shebang: `claude.cmd` starts Python on it.
        #[cfg(windows)]
        {
            std::fs::write(bin.with_extension("py"), script).unwrap();
            std::fs::write(bin.with_extension("cmd"), format!("@{} \"{}\"\r\n", python(), bin.with_extension("py").display())).unwrap();
        }
        FakeTrust { dir }
    }

    /// The program to start as `claude`.
    fn bin(&self) -> String {
        let bin = self.dir.join("claude");
        if cfg!(windows) { bin.with_extension("cmd") } else { bin }.to_string_lossy().into_owned()
    }

    fn keys(&self) -> Vec<u8> {
        std::fs::read(self.dir.join("keys")).unwrap_or_default()
    }

    /// What was typed at one opened in the subfolder `sub` of its folder.
    fn keys_in(&self, sub: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(sub).join("keys")).unwrap_or_default()
    }
}

impl Drop for FakeTrust {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn folder_trust_dialog_is_a_needs_you_item() {
    let fake = FakeTrust::new("item");
    let bin = fake.bin();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": tmp() }))["id"].as_str().unwrap().to_string();
    let item = wait_for(10, "trust item", || {
        call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().iter().find(|n| n["kind"] == "permission_prompt").cloned()
    });
    assert!(item["title"].as_str().unwrap().starts_with("Trust this folder?"), "{item}");
    let s = call(&mut h, "session.get", json!({ "id": sid }));
    assert_eq!((s["status"]["state"].as_str(), s["status"]["reason"].as_str()), (Some("needs_you"), Some("folder trust")));
    // Agents can't type the answer themselves.
    assert_eq!(call_err(&mut d.agent(None), "session.input", json!({ "id": sid, "text": "" })).code, HUMAN_ONLY);

    // Approve picks "Yes, I trust this folder": one down from the highlighted "No, exit", then Enter.
    call(&mut h, "needs_you.resolve", json!({ "id": item["id"], "resolution": { "kind": "approve", "scope": { "kind": "once" } } }));
    wait_for(5, "keys typed", || (fake.keys() == b"\x1b[B\r").then_some(()));
    let s = call(&mut h, "session.get", json!({ "id": sid }));
    assert_eq!(s["status"]["state"], "idle");
    std::thread::sleep(std::time::Duration::from_millis(3500));
    assert!(call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().is_empty(), "not raised again once answered");
    // Trusting it saves the folder.
    assert_eq!(call(&mut h, "settings.get", json!({ "key": "agents.trust_folders" }))["value"], json!([as_saved(&tmp().to_string_lossy())]));
}

/// `cwd` the way `agents.trust_folders` saves it: as `~…` under the home folder. Windows' temp
/// folder is inside the home folder; macOS's isn't.
fn as_saved(cwd: &str) -> String {
    let home = midna_proto::paths::home_var().unwrap_or_default();
    midna_proto::paths::after(cwd, &home).map_or_else(|| cwd.to_string(), |rest| format!("~{rest}"))
}

#[test]
fn trusting_one_folder_trusts_the_projects_other_open_ones() {
    let fake = FakeTrust::new("siblings");
    let bin = fake.bin();
    let root = fake.dir.to_string_lossy().into_owned();
    std::fs::create_dir_all(fake.dir.join("slot-1")).unwrap();
    std::fs::create_dir_all(fake.dir.join("slot-2")).unwrap();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    let pid = call(&mut h, "project.add", json!({ "path": root }))["id"].as_str().unwrap().to_string();
    let slot = |sub: &str| fake.dir.join(sub).to_string_lossy().into_owned();
    let open = |h: &mut Client, sub: &str| {
        let cwd = slot(sub);
        call(h, "session.open", json!({ "kind": "agent", "agent": "claude", "project_id": pid, "cwd": cwd }))["id"].as_str().unwrap().to_string()
    };
    let (one, two) = (open(&mut h, "slot-1"), open(&mut h, "slot-2"));
    let items = wait_for(10, "two trust items", || {
        let list = call(&mut h, "needs_you.list", json!({}));
        let items: Vec<Value> = list.as_array().unwrap().iter().filter(|n| n["kind"] == "permission_prompt").cloned().collect();
        (items.len() == 2).then_some(items)
    });
    let first = items.iter().find(|n| n["session_id"] == one).unwrap();
    call(&mut h, "needs_you.resolve", json!({ "id": first["id"], "resolution": { "kind": "approve", "scope": { "kind": "once" } } }));
    wait_for(5, "Yes typed in both", || (fake.keys_in("slot-1") == b"\x1b[B\r" && fake.keys_in("slot-2") == b"\x1b[B\r").then_some(()));
    assert!(call(&mut h, "needs_you.list", json!({})).as_array().unwrap().iter().all(|n| n["kind"] != "permission_prompt"), "both closed");
    for sid in [&one, &two] {
        assert_eq!(call(&mut h, "session.get", json!({ "id": sid }))["status"]["state"], "idle");
    }
    let saved = call(&mut h, "settings.get", json!({ "key": "agents.trust_folders" }))["value"].clone();
    assert_eq!(saved, json!([as_saved(&slot("slot-1")), as_saved(&slot("slot-2"))]));
}

#[test]
fn trust_folders_answers_yes_without_asking() {
    let fake = FakeTrust::new("auto");
    let bin = fake.bin();
    let cwd = fake.dir.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    // Agents can't widen it themselves: that asks the human.
    let err = call_err(&mut d.agent(None), "settings.set", json!({ "key": "agents.trust_folders", "value": tmp() }));
    assert_eq!(err.code, HUMAN_ONLY);
    call(&mut h, "settings.set", json!({ "key": "agents.trust_folders", "value": tmp().join("midna-trust-auto-*") }));
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": cwd }))["id"].as_str().unwrap().to_string();
    wait_for(10, "keys typed", || (fake.keys() == b"\x1b[B\r").then_some(()));
    let items = call(&mut h, "needs_you.list", json!({ "session_id": sid }));
    assert!(items.as_array().unwrap().iter().all(|n| n["kind"] != "permission_prompt"), "{items}");
    let audit = call(&mut h, "events.list", json!({ "limit": 1000 }));
    assert!(audit.to_string().contains("folder_trusted"), "{audit}");
}

/// An item already open when its folder lands in `agents.trust_folders` (here by hand; in use,
/// "Yes" typed in a sibling terminal saves it) is answered and closed too.
#[test]
fn trust_folders_answers_an_item_already_open() {
    let fake = FakeTrust::new("late");
    let bin = fake.dir.join("claude").to_string_lossy().into_owned();
    let cwd = fake.dir.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": cwd }))["id"].as_str().unwrap().to_string();
    wait_for(10, "trust item", || (!call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().is_empty()).then_some(()));
    call(&mut h, "settings.set", json!({ "key": "agents.trust_folders", "value": "/tmp/midna-trust-late-*" }));
    wait_for(10, "keys typed", || (fake.keys() == b"\x1b[B\r").then_some(()));
    wait_for(5, "item closed", || call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().is_empty().then_some(()));
    wait_for(5, "idle", || (call(&mut h, "session.get", json!({ "id": sid }))["status"]["state"] == "idle").then_some(()));
}

/// Claude never remembers trusting ~, so a restarted (resumed) agent asks again even though its
/// conversation is known: that dialog is answered too.
#[test]
fn trust_folders_answers_again_after_a_restart() {
    let fake = FakeTrust::new("restart");
    let bin = fake.bin();
    let cwd = fake.dir.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    call(&mut h, "settings.set", json!({ "key": "agents.trust_folders", "value": tmp().join("midna-trust-restart-*") }));
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": cwd }))["id"].as_str().unwrap().to_string();
    wait_for(10, "keys typed", || (fake.keys() == b"\x1b[B\r").then_some(()));
    call(&mut d.agent(Some(&sid)), "agent.hook", json!({ "agent": "claude", "event": "SessionStart", "payload": { "session_id": "conv-1" } }));
    call(&mut h, "session.restart", json!({ "id": sid }));
    // The old process's last hook lands after the new one started: it doesn't count for it.
    call(&mut d.agent(Some(&sid)), "agent.hook", json!({ "agent": "claude", "event": "SessionEnd", "payload": { "session_id": "conv-1" } }));
    wait_for(10, "keys typed again", || (fake.keys() == b"\x1b[B\r\x1b[B\r").then_some(()));
}

#[test]
fn denying_trust_saves_nothing() {
    let fake = FakeTrust::new("deny");
    let bin = fake.bin();
    let cwd = fake.dir.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": cwd }))["id"].as_str().unwrap().to_string();
    let item = wait_for(10, "trust item", || {
        call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().iter().find(|n| n["kind"] == "permission_prompt").cloned()
    });
    call(&mut h, "needs_you.resolve", json!({ "id": item["id"], "resolution": { "kind": "deny" } }));
    wait_for(5, "keys typed", || (fake.keys() == b"\r").then_some(()));
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert_eq!(call(&mut h, "settings.get", json!({ "key": "agents.trust_folders" }))["value"], json!([]));
}

/// Opens the fake in its own folder, waits for its trust item and types `keys` at it as the
/// human, the way answering in the terminal does; returns the saved agents.trust_folders after
/// the agent has had time to exit (or not).
fn answer_in_terminal(tag: &str, keys: &str) -> (Value, Value) {
    let fake = FakeTrust::new(tag);
    let bin = fake.bin();
    let cwd = fake.dir.to_string_lossy().into_owned();
    let d = TestDaemon::start_with(move |c| c.agent_bin = Some(bin));
    let mut h = d.human();
    let sid = call(&mut h, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": cwd }))["id"].as_str().unwrap().to_string();
    wait_for(10, "trust item", || {
        call(&mut h, "needs_you.list", json!({ "session_id": sid })).as_array().unwrap().iter().find(|n| n["kind"] == "permission_prompt").cloned()
    });
    for k in keys.split_inclusive('\r') {
        call(&mut h, "session.input", json!({ "id": sid, "text": k, "enter": false }));
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(3500));
    let cwd = call(&mut h, "session.get", json!({ "id": sid }))["cwd"].clone();
    (call(&mut h, "settings.get", json!({ "key": "agents.trust_folders" }))["value"].clone(), cwd)
}

#[test]
fn yes_typed_in_the_terminal_saves_the_folder() {
    let (saved, cwd) = answer_in_terminal("typed-yes", "\x1b[B\r");
    assert_eq!(saved, json!([as_saved(cwd.as_str().unwrap())]));
}

#[test]
fn no_typed_in_the_terminal_saves_nothing() {
    let (saved, _) = answer_in_terminal("typed-no", "\r");
    assert_eq!(saved, json!([]));
}

/// An agent that said it was blocked and then got a new prompt from the human (their answer)
/// moved on: its own `blocked` item closes. Notes, and items other
/// terminals raised about it, stay.
#[test]
fn a_new_prompt_closes_the_agents_own_blocked_item() {
    let d = TestDaemon::start();
    let mut h = d.human();
    // Without replacing, so its blocked item and note are both open.
    call(&mut h, "settings.set", json!({ "key": "needs_you.replace", "value": false }));
    let sid = open_sh(&mut h);
    let other = open_sh(&mut h);
    let mut a = d.agent(Some(&sid));
    let mut b = d.agent(Some(&other));
    let hook = |c: &mut Client, ev: &str| call(c, "agent.hook", json!({ "agent": "claude", "event": ev, "payload": { "session_id": "c1", "prompt": "go" } }));
    hook(&mut a, "UserPromptSubmit");
    let blocked = call(&mut a, "needs_you.raise", json!({ "kind": "blocked", "message": "which option?" }))["id"].as_str().unwrap().to_string();
    let note = call(&mut a, "needs_you.raise", json!({ "kind": "note", "message": "fyi" }))["id"].as_str().unwrap().to_string();
    let elsewhere = call(&mut b, "needs_you.raise", json!({ "kind": "blocked", "message": "mine" }))["id"].as_str().unwrap().to_string();
    hook(&mut a, "Stop");
    let open = |h: &mut Client| call(h, "needs_you.list", json!({})).as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(open(&mut h).contains(&blocked), "a finished turn keeps the question open");

    hook(&mut a, "UserPromptSubmit");
    let ids = open(&mut h);
    assert!(!ids.contains(&blocked), "{ids:?}");
    assert!(ids.contains(&note) && ids.contains(&elsewhere), "{ids:?}");
    let got = call(&mut h, "needs_you.get", json!({ "id": blocked }));
    assert_eq!(got["resolution"], json!({ "kind": "done", "auto": true, "reason": "prompt" }), "{got}");
}

/// A monitor's own trigger typing into its terminal answers none of its questions: its
/// `blocked` item stays open until the human's prompt.
#[test]
fn a_trigger_typing_into_the_terminal_leaves_its_blocked_item_open() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let sid = open_sh(&mut h);
    let mut a = d.agent(Some(&sid));
    let hook = |c: &mut Client, ev: &str, prompt: &str| call(c, "agent.hook", json!({ "agent": "claude", "event": ev, "payload": { "session_id": "c1", "prompt": prompt } }));
    let t = call(
        &mut a,
        "trigger.add",
        json!({ "name": "Heartbeat", "source": "local", "event": "hook.Stop", "action": { "kind": "send_to_session", "steps": [{ "text": "echo heartbeat-tick" }] }, "enabled": true }),
    );
    assert_eq!(t["state"], "active", "{t}");
    hook(&mut a, "UserPromptSubmit", "watch the other tabs");
    let blocked = call(&mut a, "needs_you.raise", json!({ "kind": "blocked", "message": "which option?" }))["id"].as_str().unwrap().to_string();
    let is_open = |h: &mut Client| call(h, "needs_you.list", json!({})).as_array().unwrap().iter().any(|n| n["id"] == blocked.as_str());

    hook(&mut a, "Stop", "");
    // Its Enter is in once the queue says it sent it; the agent's prompt hook comes after.
    let sent = |h: &mut Client| call(h, "events.list", json!({ "filter": { "kinds": ["session.queue"] }, "limit": 50 })).as_array().unwrap().iter().any(|e| e["data"]["action"] == "sent");
    wait_for(20, "the trigger's send typed", || sent(&mut h).then_some(()));
    hook(&mut a, "UserPromptSubmit", "echo heartbeat-tick");
    assert!(is_open(&mut h), "the trigger's prompt kept it open");

    hook(&mut a, "Stop", "");
    hook(&mut a, "UserPromptSubmit", "option two");
    assert!(!is_open(&mut h), "the human's prompt closed it");
    let got = call(&mut h, "needs_you.get", json!({ "id": blocked }));
    assert_eq!(got["resolution"]["reason"], "prompt", "{got}");
}

#[test]
fn a_setting_change_shows_both_values_and_saves_the_humans_edit() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let me = open_sh(&mut h);
    let mut a = d.agent(Some(&me));
    let asked = json!(["daemon", "/Users/me/bin/ci.sh", "keys"]);
    assert_eq!(call_err(&mut a, "settings.set", json!({ "key": "ui.status.items", "value": asked })).code, HUMAN_ONLY);
    let n = wait_approval(&mut h);
    let was = call(&mut h, "settings.get", json!({ "key": "ui.status.items" }))["value"].clone();
    assert_eq!(n["setting"], json!({ "key": "ui.status.items", "from": was, "to": asked }), "{n}");
    assert!(n["detail"].as_str().unwrap().contains("ci.sh"), "the value is shown, not hidden: {n}");

    // The human keeps the script but drops keys.
    let mine = json!(["/Users/me/bin/ci.sh", "daemon"]);
    let ok = json!({ "id": n["id"], "resolution": { "kind": "approve", "scope": { "kind": "once" } }, "value": mine });
    call(&mut h, "needs_you.resolve", ok);
    assert_eq!(call(&mut h, "settings.get", json!({ "key": "ui.status.items" }))["value"], mine);
    let g = call(&mut a, "needs_you.get", json!({ "id": n["id"] }));
    assert!(g.to_string().contains("ci.sh"), "the agent can see what was saved: {g}");

    // A value on any other approval is refused.
    let other = open_sh(&mut h);
    let e = call_err(&mut d.agent(Some(&me)).no_wait(), "session.close", json!({ "id": other, "force": true }));
    let close = e.data.unwrap()["needs_you_id"].clone();
    let bad = json!({ "id": close, "resolution": { "kind": "approve", "scope": { "kind": "once" } }, "value": 1 });
    assert!(call_err(&mut h, "needs_you.resolve", bad).message.contains("setting change"));
    call(&mut h, "needs_you.resolve", json!({ "id": close, "resolution": { "kind": "deny" } }));

    // A reset proposes the default.
    call(&mut h, "settings.set", json!({ "key": "agents.may_force_close", "value": true }));
    call_err(&mut a, "settings.reset", json!({ "key": "agents.may_force_close" }));
    let n = wait_approval(&mut h);
    assert_eq!(n["setting"], json!({ "key": "agents.may_force_close", "from": true, "to": false }), "{n}");
}

#[test]
fn a_global_ask_steps_aside_for_tools_the_human_launched_the_agent_with() {
    let d = TestDaemon::start_with(|c| c.agent_bin = Some(posix_bin("cat")));
    let mut h = d.human();
    let slack = "mcp__claude_ai_Slack__slack_send_message";
    let open = |c: &mut Client| call(c, "session.open", json!({ "kind": "agent", "agent": "claude", "cwd": tmp(), "agent_args": ["--allowedTools", slack] }))["id"].clone();
    let mine = open(&mut h);
    call(&mut h, "rule.add", json!({ "effect": "ask", "matcher": { "kind": "tool", "pattern": "mcp__claude_ai_Slack__*" } }));
    let check = |c: &mut Client, sid: &Value, tool: &str| {
        let r = call(c, "policy.check", json!({ "action": { "kind": "tool", "value": tool, "session": sid } }));
        (r["decision"].as_str().unwrap().to_string(), r["source"].as_str().unwrap().to_string())
    };
    assert_eq!(check(&mut h, &mine, slack), ("allow".into(), "launch".into()));
    // What its PreToolUse hook gets: no approval, so Claude's own --allowedTools decides.
    let r = call(&mut d.agent(Some(mine.as_str().unwrap())), "policy.request", json!({ "action": { "kind": "tool", "value": slack } }));
    assert_eq!((r["decision"].as_str(), r["source"].as_str()), (Some("allow"), Some("launch")), "{r}");
    assert!(approvals(&mut h).is_empty());
    // Not another Slack tool it wasn't launched with.
    assert_eq!(check(&mut h, &mine, "mcp__claude_ai_Slack__slack_read_channel"), ("ask".into(), "rule".into()));
    // An agent's own arguments grant nothing: it could have written anything there.
    let theirs = open(&mut d.agent(Some(mine.as_str().unwrap())));
    assert_eq!(call(&mut h, "session.get", json!({ "id": theirs }))["allowed_tools"], Value::Null);
    assert_eq!(check(&mut h, &theirs, slack), ("ask".into(), "rule".into()));
    // A session ask on that terminal still asks; a deny anywhere still denies.
    let ask = call(&mut h, "rule.add", json!({ "effect": "ask", "matcher": { "kind": "tool", "pattern": slack }, "scope": { "kind": "session", "id": mine } }));
    assert_eq!(check(&mut h, &mine, slack), ("ask".into(), "rule".into()));
    call(&mut h, "rule.remove", json!({ "id": ask["id"] }));
    call(&mut h, "rule.add", json!({ "effect": "deny", "matcher": { "kind": "tool", "pattern": slack } }));
    assert_eq!(check(&mut h, &mine, slack).0, "deny");
}

fn run_items(h: &mut Client) -> Vec<Value> {
    call(h, "needs_you.list", json!({})).as_array().unwrap().iter().filter(|n| n["kind"] == "run_command").cloned().collect()
}

#[test]
fn an_agent_asks_the_human_to_run_commands_and_run_types_them_as_the_human() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let me = open_sh(&mut h);
    let mut a = d.agent(Some(&me));
    let ask = |commands: Value| json!({ "kind": "run_command", "message": "needs your sign-off", "commands": commands });
    // Each command is one line; at least one.
    assert!(call_err(&mut a, "needs_you.raise", ask(json!([]))).message.contains("at least one"));
    assert!(call_err(&mut a, "needs_you.raise", ask(json!(["echo a\necho b"]))).message.contains("one line"));
    assert!(call_err(&mut a, "needs_you.raise", json!({ "kind": "note", "message": "x", "commands": ["ls"] })).message.contains("run_command"));

    let n = call(&mut a, "needs_you.raise", ask(json!(["echo ran-$((40+2))", "echo second-ok"])));
    assert_eq!(n["kind"], "run_command");
    assert_eq!(n["session_id"], me.as_str());
    assert_eq!(n["commands"], json!(["echo ran-$((40+2))", "echo second-ok"]));
    assert_eq!(n["title"], "Run `echo ran-$((40+2))` (+1 more)?");
    assert_eq!(n["detail"], "needs your sign-off");
    assert_eq!(run_items(&mut h).len(), 1);

    // Only the human runs them: not the agent that asked, and only once.
    let run = |scope: &str| json!({ "id": n["id"], "resolution": { "kind": "approve", "scope": { "kind": scope } } });
    assert_eq!(call_err(&mut a, "needs_you.resolve", run("once")).code, HUMAN_ONLY);
    assert!(call_err(&mut h, "needs_you.resolve", run("session")).message.contains("once"));
    call(&mut h, "needs_you.resolve", run("once"));
    assert!(run_items(&mut h).is_empty());
    wait_for(10, "the commands' output", || {
        let screen = read(&mut h, &me);
        (screen.contains("ran-42") && screen.contains("second-ok")).then_some(())
    });
    let g = call(&mut a, "needs_you.get", json!({ "id": n["id"] }));
    assert_eq!((g["state"].as_str(), g["resolution"]["kind"].as_str(), g["resolved_by"]["kind"].as_str()), (Some("resolved"), Some("approve"), Some("human")), "{g}");
    assert!(g["resolution"]["queued"].as_str().is_some_and(|q| q.starts_with("q_")), "{g}");
    let events = call(&mut h, "events.list", json!({ "limit": 500 }));
    let sent = events.as_array().unwrap().iter().find(|e| e["kind"] == "session.queue" && e["data"]["action"] == "sent").cloned().expect("a sent queue event");
    assert_eq!(sent["actor"]["kind"], "human", "typed as the human: {sent}");
    assert_eq!(sent["data"]["text"], "echo ran-$((40+2)) && echo second-ok", "a plain shell gets no `!`: {sent}");
}

#[test]
fn a_run_command_ask_is_the_humans_to_deny_or_withdraw_and_no_monitor_answers_it() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let target = open_sh(&mut h);
    let monitor = open_sh(&mut h);
    let mut a = d.agent(Some(&target));
    let ask = json!({ "kind": "run_command", "message": "merge", "commands": ["echo never-$((1+1))"] });

    // A monitor grant can't answer it.
    call(&mut h, "session.monitor_grant", json!({ "id": monitor, "scope": "all" }));
    let n = call(&mut a, "needs_you.raise", ask.clone());
    let mut m = d.agent(Some(&monitor));
    for res in [json!({ "kind": "approve", "scope": { "kind": "once" } }), json!({ "kind": "deny" })] {
        let e = call_err(&mut m, "needs_you.resolve", json!({ "id": n["id"], "resolution": res }));
        assert_eq!(e.code, HUMAN_ONLY, "{}", e.message);
    }
    // The human denies: nothing runs.
    call(&mut h, "needs_you.resolve", json!({ "id": n["id"], "resolution": { "kind": "deny" } }));
    assert_eq!(call(&mut a, "needs_you.get", json!({ "id": n["id"] }))["resolution"]["kind"], "deny");

    // The agent that asked takes it back.
    let n = call(&mut a, "needs_you.raise", ask.clone());
    call(&mut a, "needs_you.resolve", json!({ "id": n["id"], "resolution": { "kind": "done" } }));
    assert!(run_items(&mut h).is_empty());

    // Its terminal closes: the ask is withdrawn.
    let n = call(&mut a, "needs_you.raise", ask);
    call(&mut h, "session.close", json!({ "id": target }));
    assert_eq!(call(&mut h, "needs_you.get", json!({ "id": n["id"] }))["state"], "withdrawn");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!read(&mut h, &monitor).contains("never-2"));
}
