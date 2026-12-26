//! Stale tabs the human didn't open close by themselves (`terminal.auto_close_after`), logged
//! with why and who decided; the human's tabs, typed-into tabs and kept tabs stay.
mod common;
use common::*;
use midna_proto::Client;
use serde_json::{Value, json};

fn events(c: &mut Client, kind: &str) -> Vec<Value> {
    // The filter matches by prefix (session.auto_close takes in session.auto_close_kept).
    let all = call(c, "events.list", json!({ "filter": { "kinds": [kind] } })).as_array().cloned().unwrap_or_default();
    all.into_iter().filter(|e| e["kind"] == kind).collect()
}

fn open(c: &mut Client) -> String {
    open_sh(c)
}

/// Open the tab the others come from: an agent's (a call from a plain shell tab counts as the human).
fn opener(d: &TestDaemon, h: &mut Client) -> String {
    let id = open(h);
    d.daemon().core().state.session_mut(&id).unwrap().agent = Some(midna_proto::AgentKind::Claude);
    id
}

fn alive(h: &mut Client, id: &str) -> bool {
    call(h, "session.list", json!({})).as_array().unwrap().iter().any(|s| s["id"] == id)
}

#[test]
fn a_stale_tab_an_agent_opened_closes_and_the_humans_stay() {
    let d = TestDaemon::start();
    let mut h = d.human();
    let opener = opener(&d, &mut h);
    let mut a = d.agent(Some(&opener));
    let left = open(&mut a);
    let typed = open(&mut a);
    let kept = open(&mut a);
    let mine = open(&mut h);
    // The human typed into one; the opener keeps another.
    call(&mut h, "session.input", json!({ "id": typed, "text": "true\n" }));
    call(&mut a, "session.close", json!({ "id": kept, "keep": true }));
    assert_eq!(call(&mut h, "session.get", json!({ "id": kept }))["auto_close_kept"], true);
    assert_eq!(events(&mut h, "session.auto_close_kept").len(), 1);

    call(&mut h, "settings.set", json!({ "key": "terminal.auto_close_after", "value": 1 }));
    std::thread::sleep(std::time::Duration::from_millis(2500));
    let dm = d.daemon();
    midnad::auto_close::sweep(&dm);
    wait_for(10, "the stale tab to close", || (!alive(&mut h, &left)).then_some(()));
    for id in [&opener, &typed, &kept, &mine] {
        assert!(alive(&mut h, id), "{id} stays");
    }
    let closes = events(&mut h, "session.auto_close");
    assert_eq!(closes.len(), 1, "{closes:?}");
    let e = &closes[0];
    assert_eq!(e["session_id"], left.as_str());
    assert_eq!(e["data"]["decided_by"], "midnad");
    assert_eq!(e["data"]["opened_by"]["session"], opener.as_str());
    assert!(e["data"]["reason"].as_str().unwrap().starts_with("shell tab"), "{e}");
    let closed = events(&mut h, "session.closed");
    assert!(closed.iter().any(|c| c["session_id"] == left.as_str() && c["data"]["how"] == "auto_close"), "{closed:?}");

    // Off at 0: nothing more closes.
    call(&mut h, "settings.set", json!({ "key": "terminal.auto_close_after", "value": 0 }));
    let other = open(&mut a);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    midnad::auto_close::sweep(&dm);
    assert!(alive(&mut h, &other));
}

#[test]
fn with_a_monitor_watching_it_asks_the_monitor_instead_and_logs_its_verdict() {
    let d = TestDaemon::start();
    let dm = d.daemon();
    let mut h = d.human();
    let opener = opener(&d, &mut h);
    // Linux: `cat`, since dash's errors about the note land in the middle of its echo.
    let monitor = if cfg!(target_os = "linux") {
        let s = call(&mut h, "session.open", json!({ "kind": "shell", "cwd": tmp(), "command": [sh(), "-c", "stty -echo; exec cat"] }));
        s["id"].as_str().unwrap().to_string()
    } else {
        open(&mut h)
    };
    // The monitor's terminal runs an agent (only an agent tab monitors).
    dm.core().state.session_mut(&monitor).unwrap().agent = Some(midna_proto::AgentKind::Claude);
    call(&mut h, "session.monitor_grant", json!({ "id": monitor, "scope": "all" }));
    let mut a = d.agent(Some(&opener));
    let first = open(&mut a);
    let second = open(&mut a);
    call(&mut h, "settings.set", json!({ "key": "terminal.auto_close_after", "value": 1 }));
    std::thread::sleep(std::time::Duration::from_millis(2500));

    // midnad leaves them to the monitor...
    midnad::auto_close::sweep(&dm);
    assert!(alive(&mut h, &first) && alive(&mut h, &second));
    assert!(events(&mut h, "session.auto_close").is_empty());
    // ...whose note lists them with their opener and how to close or keep them.
    midnad::monitor::check(&dm);
    let note = wait_for(10, "the monitor's note", || {
        let q = call(&mut h, "queue.list", json!({ "session": monitor }));
        let text: String = q.as_array().into_iter().flatten().filter_map(|i| i["text"].as_str()).collect();
        // The note may already be typed, wrapped at the terminal's width.
        let screen = read(&mut h, &monitor).replace('\n', "");
        [text, screen].into_iter().find(|t| t.contains(&format!("({first})")) && t.contains(&format!("({second})")))
    });
    let short: String = opener.chars().take(4).collect();
    assert!(note.contains(&format!("opened by {short}…")), "{note}");
    assert!(note.contains(&format!("midna close --keep {first}")), "{note}");

    // The monitor closes one (logged as its verdict) and keeps the other.
    let mut m = d.agent(Some(&monitor));
    call(&mut m, "session.close", json!({ "id": first }));
    call(&mut m, "session.close", json!({ "id": second, "keep": true }));
    wait_for(10, "the first tab to close", || (!alive(&mut h, &first)).then_some(()));
    let closes = events(&mut h, "session.auto_close");
    assert_eq!(closes.len(), 1, "{closes:?}");
    assert_eq!((closes[0]["session_id"].as_str(), closes[0]["data"]["decided_by"].as_str()), (Some(first.as_str()), Some("monitor")));
    assert_eq!(closes[0]["actor"]["session"], monitor.as_str());
    let kept = events(&mut h, "session.auto_close_kept");
    assert_eq!(kept[0]["data"]["by"]["session"], monitor.as_str());

    // The grant ends: the kept tab still stays.
    call(&mut h, "session.monitor_revoke", json!({ "id": monitor }));
    midnad::auto_close::sweep(&dm);
    assert!(alive(&mut h, &second));
}
