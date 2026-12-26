//! Windows: who is the owner's app (`peer_windows.rs`), asked of the real midnad on a temp home.
//!
//! The app here is a copy of this test binary, recorded in the home as an install records
//! midna-app.exe. Run as [`helper_app`] it reports the role it got and whether an owner-only call
//! went through. With a record, a debug midnad is as strict as a release one.
#![cfg(windows)]
mod common;
use common::{call, sh, sh_word, tmp, wait_for};
use midna_proto::install_record::InstalledApp;
use midna_proto::{Client, ClientError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const HUMAN_ONLY: i64 = 2;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// This test binary at `to`, with `build` after its last byte, so each build has its own bytes.
fn program(to: &Path, build: &str) {
    let mut bin = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    bin.extend_from_slice(build.as_bytes());
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, bin).unwrap();
}

struct Bin {
    home: PathBuf,
    child: Child,
}

impl Bin {
    fn start() -> Bin {
        common::git_on_path();
        static N: AtomicU32 = AtomicU32::new(0);
        let home = tmp().join(format!("midna-own-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("reports")).unwrap();
        let child = Bin::spawn(&home);
        Bin { home, child }
    }

    fn spawn(home: &Path) -> Child {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(home.join("daemon.log")).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_midnad"))
            .args(["--foreground", "--home"])
            .arg(home)
            .env_remove("MIDNA_SOCKET")
            .env_remove("MIDNA_SESSION")
            .env_remove("MIDNA_APP_PATH")
            .env("MIDNA_NO_GH", "1")
            .env("MIDNA_NOTIFY_SYSTEM", "0")
            .env("MIDNA_DEBUG_LOAD", "0")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        wait_for(20, "the daemon's socket", || Client::connect(home.join("midnad.sock")).ok());
        child
    }

    /// End midnad at once, as a crash would, and start another on the same home. The terminals'
    /// keepers stay.
    fn crash_and_restart(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        self.child = Bin::spawn(&self.home);
    }

    /// Install `build` as the app: put it in place, keeping a running one's file under another
    /// name, and record it, as `midna-app --apply-update` does.
    fn install(&self, build: &str) -> PathBuf {
        let app = self.home.join("Programs/Midna/midna-app.exe");
        if app.exists() {
            std::fs::rename(&app, app.with_extension(format!("{build}.old"))).unwrap();
        }
        program(&app, build);
        let sha = Sha256::digest(std::fs::read(&app).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        InstalledApp::new(&app, build, sha).unwrap().write(&self.home).unwrap();
        app
    }

    /// This test's own connection: the test binary isn't the installed app, so it's an agent.
    fn agent(&self) -> Client {
        Client::connect(self.home.join("midnad.sock")).unwrap().as_agent(None)
    }

    fn terminal(&self, script: &str) -> String {
        self.open(&[&sh(), "-c", script])
    }

    fn open(&self, command: &[&str]) -> String {
        call(&mut self.agent(), "session.open", json!({ "kind": "shell", "cwd": self.home, "command": command }))["id"].as_str().unwrap().to_string()
    }

    fn close(&self, id: &str) {
        call(&mut self.agent(), "session.close", json!({ "id": id }));
        wait_for(20, "the terminal to close", || call(&mut self.agent(), "session.list", json!({})).as_array()?.iter().all(|s| s["id"] != id || s["status"] == "exited").then_some(()));
    }

    /// The environment that makes an app report on `case`, with a new project for the owner-only
    /// call to remove.
    fn env(&self, case: &str) -> Vec<(&'static str, String)> {
        let dir = self.home.join("projects").join(case);
        std::fs::create_dir_all(&dir).unwrap();
        let project = call(&mut self.agent(), "project.add", json!({ "path": dir }))["id"].as_str().unwrap().to_string();
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        vec![("MIDNA_TEST_SOCKET", path(self.home.join("midnad.sock"))), ("MIDNA_TEST_OUT", path(self.report_file(case))), ("MIDNA_TEST_PROJECT", project)]
    }

    /// What makes [`helper_launcher`] start `app` for `case`, which then waits for [`Bin::go`].
    fn launch_env(&self, app: &Path, case: &str) -> Vec<(&'static str, String)> {
        let mut env = self.env(case);
        env.push(("MIDNA_TEST_APP", app.to_string_lossy().into_owned()));
        env.push(("MIDNA_TEST_GO", self.go_file(case).to_string_lossy().into_owned()));
        env
    }

    fn report_file(&self, case: &str) -> PathBuf {
        self.home.join("reports").join(case)
    }

    fn go_file(&self, case: &str) -> PathBuf {
        self.home.join("reports").join(format!("{case}.go"))
    }

    /// Wait for `case`'s app to be up and waiting for its go.
    fn up(&self, case: &str) {
        let t0 = std::time::Instant::now();
        while !up_file(&self.report_file(case)).exists() {
            assert!(t0.elapsed().as_secs() < 30, "{case}: the app didn't start; its launcher said {:?}\n{}", self.how(case), self.log());
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }

    /// What [`helper_launcher`] said of `case`.
    fn how(&self, case: &str) -> Option<String> {
        std::fs::read_to_string(how_file(&self.report_file(case))).ok()
    }

    fn go(&self, case: &str) {
        std::fs::write(self.go_file(case), "").unwrap();
    }

    fn report(&self, case: &str) -> Value {
        wait_for(30, case, || serde_json::from_slice(&std::fs::read(self.report_file(case)).ok()?).ok())
    }

    /// Run `app` outside midnad, as Explorer would, and wait for its report.
    fn run(&self, app: &Path, case: &str) -> Value {
        let out = Command::new(app).args(APP).envs(self.env(case)).output().unwrap();
        assert!(out.status.success(), "{case}: {out:?}\n{}", self.log());
        self.report(case)
    }

    fn accepted(&self, case: &str, r: &Value) {
        assert_eq!((&r["role"], &r["owner_call"]), (&json!("human"), &json!("ok")), "{case}: {r}\n{}", self.log());
    }

    fn refused(&self, case: &str, r: &Value) {
        assert_eq!((&r["role"], &r["owner_call"]), (&json!("agent"), &json!(HUMAN_ONLY)), "{case}: {r}\n{}", self.log());
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.home.join("daemon.log")).unwrap_or_default()
    }
}

impl Drop for Bin {
    fn drop(&mut self) {
        // A keeper outlives a midnad that's killed, so the terminals are closed first. Nothing
        // here may panic: the test may be failing already.
        if let Ok(c) = Client::connect(self.home.join("midnad.sock")) {
            let mut c = c.as_agent(None);
            for s in c.call_value("session.list", json!({})).ok().and_then(|l| l.as_array().cloned()).unwrap_or_default() {
                let _ = c.call_value("session.close", json!({ "id": s["id"] }));
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

const APP: [&str; 4] = ["--exact", "helper_app", "--ignored", "--nocapture"];
const LAUNCHER: [&str; 4] = ["--exact", "helper_launcher", "--ignored", "--nocapture"];

/// `exe args` with `env`, as a line for [`sh`].
fn line(env: &[(&str, String)], exe: &Path, args: &[&str]) -> String {
    let env: String = env.iter().map(|(k, v)| format!("{k}={} ", sh_word(v))).collect();
    format!("{env}{} {}", sh_word(exe), args.join(" "))
}

fn up_file(report: &Path) -> PathBuf {
    report.with_extension("up")
}

fn how_file(report: &Path) -> PathBuf {
    report.with_extension("how")
}

/// The "app": waits for `MIDNA_TEST_GO` to exist if it's set, connects, and writes what it was
/// allowed to `MIDNA_TEST_OUT`.
#[test]
#[ignore]
fn helper_app() {
    let Ok(sock) = std::env::var("MIDNA_TEST_SOCKET") else { return };
    let out = PathBuf::from(std::env::var("MIDNA_TEST_OUT").unwrap());
    std::fs::write(up_file(&out), "").unwrap();
    if let Ok(go) = std::env::var("MIDNA_TEST_GO") {
        wait_for(90, "the go", || Path::new(&go).exists().then_some(()));
    }
    let mut c = Client::connect(&sock).unwrap();
    c.set_caller(None);
    let role = call(&mut c, "daemon.info", json!({}))["role"].clone();
    let owner_call = match c.call_value("project.remove", json!({ "id": std::env::var("MIDNA_TEST_PROJECT").unwrap() })) {
        Ok(_) => json!("ok"),
        Err(ClientError::Rpc(e)) => json!(e.code),
        Err(e) => json!(e.to_string()),
    };
    let part = out.with_extension("part");
    std::fs::write(&part, json!({ "role": role, "owner_call": owner_call }).to_string()).unwrap();
    std::fs::rename(&part, &out).unwrap();
}

/// Starts `MIDNA_TEST_APP` with no console, outside the job it's in itself when Windows lets it,
/// writes how that went beside the report, and exits.
#[test]
#[ignore]
fn helper_launcher() {
    let Ok(app) = std::env::var("MIDNA_TEST_APP") else { return };
    let start = |flags| Command::new(&app).args(APP).creation_flags(flags).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let apart = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    let how = match start(apart | CREATE_BREAKAWAY_FROM_JOB) {
        Ok(_) => "broke away".to_string(),
        Err(e) => match start(apart) {
            Ok(_) => format!("stayed: {e}"),
            Err(e2) => format!("didn't start: {e}, {e2}"),
        },
    };
    std::fs::write(how_file(Path::new(&std::env::var("MIDNA_TEST_OUT").unwrap())), how).unwrap();
}

#[test]
fn only_the_installed_app_is_the_owner() {
    let d = Bin::start();
    let app = d.install("1.0.0");
    d.accepted("the installed app", &d.run(&app, "app"));

    // The same bytes under the same name, somewhere else.
    let copy = d.home.join("else/midna-app.exe");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(&app, &copy).unwrap();
    d.refused("a copy elsewhere", &d.run(&copy, "copy"));
    // Another program under its name, and beside it as the command line is.
    let other = d.home.join("other/midna-app.exe");
    program(&other, "another program");
    d.refused("another program named midna-app.exe", &d.run(&other, "named"));
    let cli = app.with_file_name("midna.exe");
    program(&cli, "the command line");
    d.refused("midna.exe", &d.run(&cli, "cli"));

    // Another program in the app's own place, without the install's record.
    std::fs::rename(&app, app.with_extension("aside")).unwrap();
    program(&app, "another program");
    d.refused("a program put in its place", &d.run(&app, "in-its-place"));
    // The record can't be read.
    let app = d.install("1.0.1");
    std::fs::write(InstalledApp::file(&d.home), "{").unwrap();
    d.refused("a broken record", &d.run(&app, "broken-record"));
}

/// The update's helper starts the new app and exits, so the app's parent is gone.
#[test]
fn the_app_is_the_owner_right_after_an_update() {
    let d = Bin::start();
    let old = d.install("1.0.0");
    d.accepted("before", &d.run(&old, "before"));
    let mut running = Command::new(&old).args(APP).envs(d.launch_env(&old, "old")).stdout(Stdio::null()).spawn().unwrap();
    d.up("old");

    let new = d.install("2.0.0");
    let launcher = d.home.join("staged/midna-app.exe");
    program(&launcher, "2.0.0");
    assert!(Command::new(&launcher).args(LAUNCHER).envs(d.launch_env(&new, "updated")).stdout(Stdio::null()).status().unwrap().success());
    d.up("updated");
    d.go("updated");
    d.accepted("after the update", &d.report("updated"));

    // One still running from before isn't the installed app any more.
    d.go("old");
    d.refused("the old app", &d.report("old"));
    running.wait().unwrap();
}

/// Even the installed app is an agent when something in a terminal runs it.
#[test]
fn nothing_from_a_terminal_is_the_owner() {
    let d = Bin::start();
    let app = d.install("1.0.0");
    d.accepted("outside", &d.run(&app, "outside"));

    d.terminal(&format!("{}; sleep 60", line(&d.env("shell"), &app, &APP)));
    d.refused("run by a terminal's shell", &d.report("shell"));

    // An agent (a stand-in: a program in the terminal) runs a tool, which runs the app.
    let script = d.home.join("tool.sh");
    std::fs::write(&script, format!("{}\n", line(&d.env("child"), &app, &APP))).unwrap();
    d.terminal(&format!("sh -c \"sh {}; true\"; sleep 60", sh_word(script.to_string_lossy().replace('\\', "/"))));
    d.refused("an agent's child", &d.report("child"));

    // The terminal's own program is the app.
    let env = d.env("program");
    let id = d.terminal(&format!("export {}; exec {} {}", env.iter().map(|(k, v)| format!("{k}={} ", sh_word(v))).collect::<String>(), sh_word(&app), APP.join(" ")));
    d.refused("a terminal's own program", &d.report("program"));
    d.close(&id);
}

/// A process that left its terminal: outside the terminal's own job, with no console, its parent
/// gone and the terminal closed, which ends what is still in that job. That it still reports shows
/// that it got away.
#[test]
fn a_detached_process_is_not_the_owner() {
    let mut d = Bin::start();
    let app = d.install("1.0.0");
    let launcher = d.home.join("tools/launch.exe");
    program(&launcher, "a tool");
    // Its keeper holds the name of the job they share, for the midnad started below.
    d.terminal("sleep 300");

    // From PowerShell, which starts programs in its own job: the launcher leaves it by asking.
    let script = d.home.join("detach.ps1");
    let env: String = d.launch_env(&app, "detached").iter().map(|(k, v)| format!("$env:{k} = '{v}'\n")).collect();
    std::fs::write(&script, format!("{env}& '{}' {}\nStart-Sleep 300\n", launcher.display(), LAUNCHER.join(" "))).unwrap();
    let id = d.open(&["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script.to_string_lossy()]);
    d.up("detached");
    assert_eq!(wait_for(10, "the launcher", || d.how("detached")), "broke away");
    d.close(&id);
    d.go("detached");
    d.refused("a detached process", &d.report("detached"));

    // From Git Bash, which starts programs outside its job already, where that's allowed.
    let id = d.terminal(&format!("{}; sleep 300", line(&d.launch_env(&app, "after-a-crash"), &launcher, &LAUNCHER)));
    d.up("after-a-crash");
    println!("from Git Bash the launcher said {:?}", wait_for(10, "the launcher", || d.how("after-a-crash")));
    d.close(&id);
    d.crash_and_restart();
    d.go("after-a-crash");
    d.refused("a detached process, asked by the next midnad", &d.report("after-a-crash"));
    d.accepted("the app", &d.run(&app, "app"));
}
