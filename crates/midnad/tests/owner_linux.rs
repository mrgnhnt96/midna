//! Linux: who is the owner's app (`peer_linux.rs`), asked of the real midnad on a temp home.
//!
//! The app here is a copy of this test binary, signed as `midna-release sign-app` signs
//! midna-app, with a key this midnad is told to trust (`MIDNA_APP_PUBKEY`, debug builds only).
//! Run as [`helper_app`] it reports the role it got and whether an owner-only call went through.
#![cfg(target_os = "linux")]
use ed25519_dalek::{Signer, SigningKey};
use midna_proto::{Client, ClientError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const HUMAN_ONLY: i64 = 2;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

/// This test binary, signed (or not), at `to`.
fn install(to: &Path, signer: Option<&SigningKey>) {
    let mut bin = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    if let Some(k) = signer {
        let hex: String = Sha256::digest(&bin).iter().map(|b| format!("{b:02x}")).collect();
        let sig = k.sign(format!("midna-app-v1\nsha256={hex}\n").as_bytes()).to_bytes();
        bin.extend_from_slice(&sig);
        bin.extend_from_slice(b"midna-app-sig-1\n");
    }
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    // `cp` writes the file that runs: a program another test is starting right now would inherit
    // our own open handle on it, and running it would fail ("Text file busy").
    let part = to.with_extension("part");
    std::fs::write(&part, bin).unwrap();
    sh(Command::new("cp").arg(&part).arg(to));
    std::fs::remove_file(&part).unwrap();
    std::fs::set_permissions(to, PermissionsExt::from_mode(0o755)).unwrap();
}

struct Bin {
    home: PathBuf,
    child: Child,
}

impl Bin {
    fn start() -> Bin {
        static N: AtomicU32 = AtomicU32::new(0);
        let home = PathBuf::from(format!("/tmp/midna-own-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("reports")).unwrap();
        use base64::Engine;
        let trusted = base64::engine::general_purpose::STANDARD.encode(key(7).verifying_key().to_bytes());
        let log = std::fs::File::create(home.join("daemon.log")).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_midnad"))
            .args(["--foreground", "--home"])
            .arg(&home)
            .env_remove("MIDNA_SOCKET")
            .env_remove("MIDNA_SESSION")
            .env_remove("MIDNA_APP_PATH")
            .env("MIDNA_SIGTERM", "stop")
            .env("MIDNA_APP_PUBKEY", trusted)
            .env("MIDNA_NO_GH", "1")
            .env("MIDNA_NOTIFY_SYSTEM", "0")
            .env("MIDNA_DEBUG_LOAD", "0")
            .env("SHELL", "/bin/sh")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let b = Bin { home, child };
        wait_for(10, "daemon socket", || Client::connect(b.socket()).ok());
        b
    }

    fn socket(&self) -> PathBuf {
        self.home.join("midnad.sock")
    }

    fn pid(&self) -> i64 {
        self.child.id() as i64
    }

    /// This test's own connection: the test binary isn't signed, so it's an agent.
    fn agent(&self) -> Client {
        Client::connect(self.socket()).unwrap().as_agent(None)
    }

    /// A new project, for the owner-only call to remove.
    fn project(&self, name: &str) -> String {
        let dir = self.home.join("projects").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        call(&mut self.agent(), "project.add", json!({ "path": dir }))["id"].as_str().unwrap().to_string()
    }

    fn terminal(&self, script: &str) -> String {
        call(&mut self.agent(), "session.open", json!({ "kind": "shell", "cwd": "/tmp", "command": ["/bin/sh", "-c", script] }))["id"].as_str().unwrap().to_string()
    }

    /// The environment that makes `app` report on `case`, as (name, value).
    fn env(&self, case: &str) -> Vec<(&'static str, String)> {
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        vec![("MIDNA_TEST_SOCKET", path(self.socket())), ("MIDNA_TEST_OUT", path(self.report_file(case))), ("MIDNA_TEST_PROJECT", self.project(case))]
    }

    /// `app` as a shell command that reports on `case`.
    fn line(&self, app: &Path, case: &str, more: &str) -> String {
        let env: String = self.env(case).iter().map(|(k, v)| format!("{k}='{v}' ")).collect();
        format!("{env}{more} '{}' {}", app.display(), ARGS.join(" "))
    }

    fn report_file(&self, case: &str) -> PathBuf {
        self.home.join("reports").join(case)
    }

    fn report(&self, case: &str) -> Value {
        wait_for(30, case, || serde_json::from_slice(&std::fs::read(self.report_file(case)).ok()?).ok())
    }

    /// Run `app` outside midnad, as a desktop would, and wait for its report.
    fn run(&self, app: &Path, case: &str) -> Value {
        let out = Command::new(app).args(ARGS).envs(self.env(case)).output().unwrap();
        assert!(out.status.success(), "{case}: {out:?}");
        self.report(case)
    }

    fn accepted(&self, app: &Path, case: &str) {
        let r = self.run(app, case);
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
        // Nobody here may call daemon.stop; with MIDNA_SIGTERM=stop the signal does it.
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        let t0 = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn call(c: &mut Client, m: &str, p: Value) -> Value {
    c.call_value(m, p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
}

fn wait_for<T>(secs: u64, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        if t0.elapsed() > Duration::from_secs(secs) {
            panic!("timed out waiting for {what}");
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

const ARGS: [&str; 4] = ["--exact", "helper_app", "--ignored", "--nocapture"];

/// The "app": waits for `MIDNA_TEST_GO` to exist if it's set, connects, and writes what it was
/// allowed to `MIDNA_TEST_OUT`.
#[test]
#[ignore]
fn helper_app() {
    let Ok(sock) = std::env::var("MIDNA_TEST_SOCKET") else { return };
    if let Ok(go) = std::env::var("MIDNA_TEST_GO") {
        wait_for(30, "the go", || Path::new(&go).exists().then_some(()));
    }
    let mut c = Client::connect(&sock).unwrap();
    c.set_caller(None);
    let role = call(&mut c, "daemon.info", json!({}))["role"].clone();
    let owner_call = match c.call_value("project.remove", json!({ "id": std::env::var("MIDNA_TEST_PROJECT").unwrap() })) {
        Ok(_) => json!("ok"),
        Err(ClientError::Rpc(e)) => json!(e.code),
        Err(e) => json!(e.to_string()),
    };
    if let Ok(claim) = std::env::var("MIDNA_TEST_CLAIM") {
        let mut c = Client::connect(&sock).unwrap().as_agent(Some(claim));
        call(&mut c, "needs_you.raise", json!({ "kind": "note", "message": "claimed" }));
    }
    let report = json!({ "role": role, "owner_call": owner_call, "ppid": unsafe { libc::getppid() }, "sid": unsafe { libc::getsid(0) } });
    let out = PathBuf::from(std::env::var("MIDNA_TEST_OUT").unwrap());
    let part = out.with_extension("part");
    std::fs::write(&part, report.to_string()).unwrap();
    std::fs::rename(&part, &out).unwrap();
}

#[test]
fn only_the_signed_app_is_the_owner() {
    let d = Bin::start();
    let app = d.home.join("opt/midna-app");
    install(&app, Some(&key(7)));
    d.accepted(&app, "app");
    // Its name and place don't matter; its bytes do.
    let moved = d.home.join("else/where");
    install(&moved, Some(&key(7)));
    d.accepted(&moved, "renamed-app");

    // The same program without the signature, and with someone else's, under the app's name.
    let copy = d.home.join("copy/midna-app");
    install(&copy, None);
    d.refused("unsigned", &d.run(&copy, "unsigned"));
    let forged = d.home.join("forged/midna-app");
    install(&forged, Some(&key(8)));
    d.refused("another key", &d.run(&forged, "another-key"));
}

/// An update or an uninstall replaces the file under a running app.
#[test]
fn a_running_app_stays_the_owner_when_its_file_is_replaced() {
    let d = Bin::start();
    let (app, go) = (d.home.join("opt/midna-app"), d.home.join("go"));
    install(&app, Some(&key(7)));
    let mut child = Command::new(&app).args(ARGS).envs(d.env("replaced")).env("MIDNA_TEST_GO", &go).stdout(Stdio::null()).spawn().unwrap();
    // Running the app's own file by now, not still this test's.
    wait_for(10, "the app", || (std::fs::read_link(format!("/proc/{}/exe", child.id())).ok()? == app).then_some(()));
    std::fs::remove_file(&app).unwrap();
    std::fs::write(&app, "another file").unwrap();
    std::fs::write(&go, "").unwrap();
    let r = d.report("replaced");
    child.wait().unwrap();
    assert_eq!((&r["role"], &r["owner_call"]), (&json!("human"), &json!("ok")), "{r}\n{}", d.log());
}

/// Even the real app is an agent when something in a terminal runs it, however it's started.
#[test]
fn nothing_from_a_terminal_is_the_owner() {
    let d = Bin::start();
    let app = d.home.join("opt/midna-app");
    install(&app, Some(&key(7)));
    d.accepted(&app, "outside");

    // The shell itself becomes the app.
    d.terminal(&format!("export {}; exec '{}' {}", d.env("shell").iter().map(|(k, v)| format!("{k}='{v}' ")).collect::<String>(), app.display(), ARGS.join(" ")));
    d.refused("a shell in a terminal", &d.report("shell"));

    // An agent (a stand-in: a program in the terminal) runs a tool, which runs the app.
    d.terminal(&format!("sh -c \"sh -c \\\"{}; true\\\"; true\"; true", d.line(&app, "child", "")));
    d.refused("an agent's child", &d.report("child"));

    // Its own session and process group, still under the terminal's shell.
    d.terminal(&format!("{}; sleep 60", d.line(&app, "setsid", "setsid -w")));
    d.refused("a new session", &d.report("setsid"));
}

/// A process that left its terminal (a new session, its parents gone, the terminal closed) is
/// midnad's child, so it's still refused, and it can't speak for a terminal either.
#[test]
fn a_detached_process_is_not_the_owner() {
    let d = Bin::start();
    let (app, go) = (d.home.join("opt/midna-app"), d.home.join("go"));
    install(&app, Some(&key(7)));
    d.accepted(&app, "outside");

    let other = d.terminal("sleep 300");
    let line = d.line(&app, "detached", &format!("MIDNA_TEST_GO='{}' MIDNA_TEST_CLAIM='{other}' setsid", go.display()));
    let pidfile = d.home.join("pid");
    let left = d.terminal(&format!("({line} >/dev/null 2>&1 </dev/null & echo $! > '{}'); sleep 300", pidfile.display()));
    let pid: i32 = wait_for(10, "the detached process", || std::fs::read_to_string(&pidfile).ok()?.trim().parse().ok());
    wait_for(10, "its new session", || (unsafe { libc::getsid(pid) } == pid).then_some(()));
    call(&mut d.agent(), "session.close", json!({ "id": left }));
    wait_for(10, "the terminal to close", || call(&mut d.agent(), "session.list", json!({})).as_array()?.iter().all(|s| s["id"] != left.as_str() || s["status"] == "exited").then_some(()));
    std::fs::write(&go, "").unwrap();

    let r = d.report("detached");
    assert_eq!((&r["ppid"], &r["sid"]), (&json!(d.pid()), &json!(pid)), "it left, and midnad adopted it: {r}");
    d.refused("a detached process", &r);
    let items = call(&mut d.agent(), "needs_you.list", json!({ "all": true }));
    let note = items.as_array().unwrap().iter().find(|n| n["title"] == "claimed").unwrap_or_else(|| panic!("{items}"));
    assert_ne!(note["session_id"], other.as_str(), "{note}");
}

fn has(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).exists()))
}

/// CI has every packaging tool (`MIDNA_TEST_PACKAGES=1`); elsewhere a missing one is said and
/// its part skipped.
fn tools(programs: &[&str], what: &str) -> bool {
    let missing: Vec<_> = programs.iter().filter(|p| !has(p)).collect();
    let fuse = what != "an AppImage's mount" || Path::new("/dev/fuse").exists();
    if missing.is_empty() && fuse {
        return true;
    }
    assert!(std::env::var_os("MIDNA_TEST_PACKAGES").is_none(), "{what}: missing {missing:?}, /dev/fuse: {fuse}");
    eprintln!("skipped {what}: missing {missing:?}, /dev/fuse: {fuse}");
    false
}

fn sh(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}: {out:?}");
}

#[test]
fn the_app_from_a_deb_is_the_owner() {
    if !tools(&["dpkg-deb"], "the .deb") {
        return;
    }
    let d = Bin::start();
    let (tree, deb, root) = (d.home.join("deb"), d.home.join("midna.deb"), d.home.join("root"));
    install(&tree.join("usr/bin/midna-app"), Some(&key(7)));
    std::fs::create_dir_all(tree.join("DEBIAN")).unwrap();
    std::fs::write(tree.join("DEBIAN/control"), "Package: midna\nVersion: 1\nArchitecture: amd64\nMaintainer: test\nDescription: test\n").unwrap();
    sh(Command::new("dpkg-deb").args(["--root-owner-group", "-Znone", "--build"]).arg(&tree).arg(&deb));
    sh(Command::new("dpkg-deb").arg("-x").arg(&deb).arg(&root));
    d.accepted(&root.join("usr/bin/midna-app"), "deb");
}

/// An AppImage runs the app from a read-only squashfs mount only its own user can read, at a
/// new path each time; where there's no FUSE it unpacks itself to a folder and runs that.
#[test]
fn the_app_from_an_appimage_is_the_owner() {
    let d = Bin::start();
    let dir = d.home.join("AppDir");
    install(&dir.join("usr/bin/midna-app"), Some(&key(7)));
    d.accepted(&dir.join("usr/bin/midna-app"), "unpacked");
    if !tools(&["mksquashfs", "squashfuse", "fusermount"], "an AppImage's mount") {
        return;
    }
    let image = d.home.join("app.squashfs");
    sh(Command::new("mksquashfs").arg(&dir).arg(&image).args(["-quiet", "-no-progress"]));
    let mount = d.home.join(".mount_MidnaXYZ");
    std::fs::create_dir_all(&mount).unwrap();
    sh(Command::new("squashfuse").arg(&image).arg(&mount));
    let r = std::panic::catch_unwind(|| d.accepted(&mount.join("usr/bin/midna-app"), "mounted"));
    sh(Command::new("fusermount").arg("-u").arg(&mount));
    r.unwrap();
}
