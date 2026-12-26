//! The load guard on memory (#106): macOS's memory pressure at `system.busy_memory` holds new
//! heavy work back and raises a needs-you, and local model runs wait for a model slot. Every
//! daemon in this binary sees warning pressure with 60 MB available (MIDNA_DEBUG_MEMORY) and a
//! calm CPU.
mod common;
use common::*;
use midna_proto::Client;
use serde_json::{Value, json};

fn short_of_memory() -> TestDaemon {
    short_of_memory_with(json!({}))
}

/// `settings` are there from the start: the guard's first sample may be in before a call could
/// change them.
fn short_of_memory_with(settings: Value) -> TestDaemon {
    unsafe {
        std::env::set_var("MIDNA_DEBUG_MEMORY", "warning:60");
        std::env::set_var("MIDNA_DEBUG_CPU", "10:5");
    }
    TestDaemon::start_with(|cfg| {
        std::fs::create_dir_all(&cfg.home).unwrap();
        std::fs::write(cfg.home.join("state.json"), json!({ "version": 1, "settings": settings }).to_string()).unwrap();
    })
}

/// `policy.request` for a tool call, as `midna hook claude` sends it.
fn request(a: &mut Client, value: &str) -> Value {
    call(a, "policy.request", json!({ "action": { "kind": "tool", "value": value } }))
}

#[test]
fn memory_pressure_holds_heavy_work_back_and_says_so() {
    let d = short_of_memory();
    let mut h = d.human();
    let sid = open_sh(&mut h);
    let mut a = d.agent(Some(&sid));
    // Windows: the guard's first sample may not be in yet (it opens every process there).
    #[cfg(windows)]
    wait_for(5, "a memory sample", || (call(&mut h, "system.load", json!({}))["memory_total_bytes"].as_u64() > Some(0)).then_some(()));
    let l = call(&mut h, "system.load", json!({}));
    assert_eq!((l["memory_pressure"].as_str(), l["memory_held"].as_bool(), l["held"].as_bool()), (Some("warning"), Some(true), Some(false)), "{l}");
    assert!(l["memory_total_bytes"].as_u64().unwrap() > 0, "{l}");
    assert_eq!(l["memory_available_bytes"].as_u64(), Some(60 << 20), "{l}");
    // midnad's own use, from the guard's first sample.
    let l = wait_for(15, "midnad's own memory", || {
        let l = call(&mut h, "system.load", json!({}));
        (l["daemon"]["memory_bytes"].as_u64().unwrap_or(0) > 0).then_some(l)
    });
    assert!(l["daemon"]["cpu_percent"].is_u64() && l["daemon"]["uptime_secs"].is_u64(), "{l}");
    let r = request(&mut a, "Bash(cargo build)");
    assert_eq!((r["decision"].as_str(), r["source"].as_str()), (Some("deny"), Some("guard")), "{r}");
    assert!(r["reason"].as_str().unwrap().contains("short of memory"), "{r}");
    assert!(r["reason"].as_str().unwrap().contains("`midna system wait`"), "{r}");
    let r = request(&mut a, "Bash(uv run mflux-generate --prompt cat)");
    assert!(r["reason"].as_str().unwrap().contains("Don't start model runs"), "{r}");
    assert_eq!(request(&mut a, "Bash(git status)")["source"], "default");
    // The needs-you says so, once per spell.
    let item = wait_for(15, "memory needs-you", || {
        let list = call(&mut h, "needs_you.list", json!({}));
        list.as_array().unwrap().iter().find(|n| n["title"].as_str().is_some_and(|t| t.contains("short of memory"))).cloned()
    });
    let said = if cfg!(windows) { "memory load is warning (60 MB available" } else { "pressure is warning (60 MB available" };
    assert!(item["detail"].as_str().unwrap().contains(said), "{item}");
    let events = call(&mut h, "events.list", json!({ "filter": { "kinds": ["system.memory_pressure"] } }));
    assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
    // Only at critical: warning goes ahead.
    call(&mut h, "settings.set", json!({ "key": "system.busy_memory", "value": "critical" }));
    assert_eq!(request(&mut a, "Bash(cargo build)")["source"], "default");
}

#[test]
fn memory_alert_off_still_holds_but_raises_no_needs_you() {
    let d = short_of_memory_with(json!({ "guard.memory_alert": false }));
    let mut h = d.human();
    let sid = open_sh(&mut h);
    let mut a = d.agent(Some(&sid));
    let r = request(&mut a, "Bash(cargo build)");
    assert_eq!((r["decision"].as_str(), r["source"].as_str()), (Some("deny"), Some("guard")), "{r}");
    // The spell still fires its event, with no needs-you behind it.
    let event = wait_for(15, "memory event", || {
        let events = call(&mut h, "events.list", json!({ "filter": { "kinds": ["system.memory_pressure"] } }));
        events.as_array().unwrap().first().cloned()
    });
    assert!(event["data"]["needs_you_id"].is_null(), "{event}");
    let list = call(&mut h, "needs_you.list", json!({}));
    assert!(!list.as_array().unwrap().iter().any(|n| n["title"].as_str().is_some_and(|t| t.contains("short of memory"))), "{list}");
}

#[test]
fn model_runs_wait_for_a_model_slot_apart_from_builds() {
    let d = short_of_memory();
    let mut h = d.human();
    call(&mut h, "settings.set", json!({ "key": "system.busy_memory", "value": "off" }));
    call(&mut h, "settings.set", json!({ "key": "guard.build_slots", "value": 1 }));
    let (s1, s2) = (open_sh(&mut h), open_sh(&mut h));
    let mut a = d.agent(Some(&s1));
    assert_eq!(request(&mut a, "Bash(mflux-generate --prompt cat)")["source"], "default");
    // Builds have their own line: a model run doesn't take their slot.
    assert_eq!(request(&mut a, "Bash(cargo build)")["source"], "default");
    let mut b = d.agent(Some(&s2));
    let waiting = std::thread::spawn(move || request(&mut b, "Bash(python3 -m mlx_audio.tts.generate --text hi)"));
    let l = wait_for(5, "a model run in line", || {
        let l = call(&mut h, "system.load", json!({}));
        (l["builds"].as_array().unwrap().iter().filter(|b| b["model"] == true).count() == 2).then_some(l)
    });
    assert_eq!(l["model_slots"], 1, "{l}");
    assert!(!waiting.is_finished());
    // The first run returned and nothing it started runs: the next one goes.
    call(&mut a, "agent.hook", json!({ "agent": "claude", "event": "PostToolUse", "payload": { "tool_name": "Bash", "tool_input": { "command": "mflux-generate --prompt cat" }, "tool_response": {} } }));
    assert_eq!(waiting.join().unwrap()["source"], "default");
}
