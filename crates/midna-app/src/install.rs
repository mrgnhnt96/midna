//! First-launch install: where midna runs from and how midnad gets started.
//!
//! - **Installed** (`Midna.app/Contents/MacOS/midna-app`, no `MIDNA_DEV`): rename the bundled
//!   midnad over `MIDNA_HOME/bin/current/midnad`, the one path every build runs from (via
//!   `midnad --install-self`), register the LaunchAgent in `Contents/Library/LaunchAgents/` with
//!   SMAppService (macOS 13+; a plain `~/Library/LaunchAgents` plist + `launchctl bootstrap`
//!   below that), link the `midna` CLI into `~/.local/bin` when that is on the login shell's
//!   PATH, then make sure the running daemon is the installed build, by its build id
//!   (`daemon.upgrade` in place otherwise; shells survive).
//! - **Dev** (`MIDNA_DEV=1`, or not inside a bundle): nothing is registered; if midnad isn't
//!   answering, the sibling `midnad` binary is started directly (opt out: `MIDNA_NO_SPAWN=1`).
//!
//! All functions here block; `lifecycle` runs them off the UI thread.
use objc2_foundation::NSString;
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Dev,
    Installed { bundle: PathBuf },
}

/// `MIDNA_DEV=1` forces dev mode; otherwise we're installed when running from a `.app`.
pub fn mode() -> Mode {
    if std::env::var("MIDNA_DEV").is_ok_and(|v| !v.is_empty() && v != "0") {
        return Mode::Dev;
    }
    match bundle_of(&std::env::current_exe().unwrap_or_default()) {
        Some(bundle) => Mode::Installed { bundle },
        None => Mode::Dev,
    }
}

/// `/x/Midna.app/Contents/MacOS/midna-app` -> `/x/Midna.app`.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

// ------------------------------------------------------------------ login item (launchd)

#[derive(Clone, Debug, PartialEq)]
pub enum LoginItem {
    /// Dev mode: midnad is started directly.
    Dev,
    Checking,
    Enabled,
    /// Registered, but the human must switch it on in System Settings ▸ Login Items.
    RequiresApproval,
    NotRegistered,
    /// macOS 12: a plain `~/Library/LaunchAgents` plist.
    Legacy,
    Failed(String),
}

/// The LaunchAgent plist shipped in the bundle (the first one in `Contents/Library/LaunchAgents`).
pub fn bundled_agent_plist(bundle: &Path) -> Option<PathBuf> {
    let dir = bundle.join("Contents/Library/LaunchAgents");
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "plist")).collect();
    v.sort();
    v.into_iter().next()
}

/// A plist file as JSON (`plutil -convert json`).
pub fn read_plist(path: &Path) -> Option<Value> {
    let o = Command::new("/usr/bin/plutil").args(["-convert", "json", "-o", "-"]).arg(path).output().ok()?;
    o.status.success().then(|| serde_json::from_slice(&o.stdout).ok()).flatten()
}

pub fn macos_version() -> (u32, u32) {
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    let r = unsafe { libc::sysctlbyname(c"kern.osproductversion".as_ptr(), buf.as_mut_ptr() as *mut _, &mut len, std::ptr::null_mut(), 0) };
    if r != 0 {
        return (0, 0);
    }
    let s = String::from_utf8_lossy(&buf[..len.saturating_sub(1)]).to_string();
    let mut it = s.trim_end_matches('\0').split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn has_smappservice() -> bool {
    macos_version().0 >= 13
}

fn agent_service(plist: &Path) -> objc2::rc::Retained<SMAppService> {
    let name = plist.file_name().unwrap_or_default().to_string_lossy();
    unsafe { SMAppService::agentServiceWithPlistName(&NSString::from_str(&name)) }
}

fn from_status(s: SMAppServiceStatus) -> LoginItem {
    match s {
        SMAppServiceStatus::Enabled => LoginItem::Enabled,
        SMAppServiceStatus::RequiresApproval => LoginItem::RequiresApproval,
        SMAppServiceStatus::NotRegistered => LoginItem::NotRegistered,
        SMAppServiceStatus::NotFound => LoginItem::Failed("launch agent plist not found in the bundle".into()),
        _ => LoginItem::Failed("unknown SMAppService status".into()),
    }
}

fn label_of(plist: &Path) -> String {
    read_plist(plist).and_then(|v| v.get("Label").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(|| midna_proto::paths::DAEMON_LABEL.into())
}

fn legacy_plist_path(label: &str) -> PathBuf {
    home_dir().join("Library/LaunchAgents").join(format!("{label}.plist"))
}

pub fn login_status(bundle: &Path) -> LoginItem {
    let Some(plist) = bundled_agent_plist(bundle) else {
        return LoginItem::Failed("no launch agent plist in the bundle".into());
    };
    if has_smappservice() {
        from_status(unsafe { agent_service(&plist).status() })
    } else if legacy_plist_path(&label_of(&plist)).exists() {
        LoginItem::Legacy
    } else {
        LoginItem::NotRegistered
    }
}

/// Register the bundled LaunchAgent (idempotent). Returns the resulting state.
pub fn register(bundle: &Path) -> LoginItem {
    let Some(plist) = bundled_agent_plist(bundle) else {
        return LoginItem::Failed("no launch agent plist in the bundle".into());
    };
    if !has_smappservice() {
        return legacy_register(&plist);
    }
    let svc = agent_service(&plist);
    match unsafe { svc.status() } {
        SMAppServiceStatus::Enabled | SMAppServiceStatus::RequiresApproval => {}
        _ => {
            if let Err(e) = unsafe { svc.registerAndReturnError() } {
                let state = from_status(unsafe { svc.status() });
                // "Operation not permitted" = the human must approve it; status says so.
                if state != LoginItem::RequiresApproval {
                    return LoginItem::Failed(e.localizedDescription().to_string());
                }
            }
        }
    }
    from_status(unsafe { svc.status() })
}

/// Unregister (the Settings "Remove" path and test cleanup). Stops the daemon first so shells
/// are hung up deliberately rather than by launchd's SIGTERM.
pub fn unregister(bundle: &Path) -> Result<(), String> {
    let plist = bundled_agent_plist(bundle).ok_or("no launch agent plist in the bundle")?;
    if has_smappservice() {
        unsafe { agent_service(&plist).unregisterAndReturnError() }.map_err(|e| e.localizedDescription().to_string())
    } else {
        let label = label_of(&plist);
        let _ = Command::new("/bin/launchctl").args(["bootout", &format!("gui/{}/{label}", uid())]).status();
        std::fs::remove_file(legacy_plist_path(&label)).map_err(|e| e.to_string())
    }
}

/// macOS 12: copy the bundled plist to ~/Library/LaunchAgents with an absolute program path
/// (the stable `bin/current/midnad`) and bootstrap it.
fn legacy_register(plist: &Path) -> LoginItem {
    let Some(mut v) = read_plist(plist) else {
        return LoginItem::Failed("unreadable launch agent plist".into());
    };
    let label = label_of(plist);
    let home = midna_proto::paths::midna_home();
    let program = home.join("bin/current/midnad");
    if let Some(o) = v.as_object_mut() {
        o.remove("BundleProgram");
        o.remove("AssociatedBundleIdentifiers");
        o.insert("ProgramArguments".into(), serde_json::json!([program, "--launchd"]));
    }
    let dest = legacy_plist_path(&label);
    if let Err(e) = midna_proto::paths::guard_write(&dest) {
        return LoginItem::Failed(e.to_string());
    }
    let _ = std::fs::create_dir_all(dest.parent().unwrap());
    let tmp = dest.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec(&v).unwrap_or_default()).is_err() {
        return LoginItem::Failed(format!("can't write {}", dest.display()));
    }
    let ok = Command::new("/usr/bin/plutil").args(["-convert", "xml1", "-o"]).arg(&dest).arg(&tmp).status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&tmp);
    if !ok {
        return LoginItem::Failed("plutil failed".into());
    }
    let _ = Command::new("/bin/launchctl").args(["bootstrap", &format!("gui/{}", uid())]).arg(&dest).status();
    LoginItem::Legacy
}

/// Open System Settings ▸ General ▸ Login Items (where a RequiresApproval agent is switched on).
pub fn open_login_items() {
    if has_smappservice() {
        unsafe { SMAppService::openSystemSettingsLoginItems() };
    } else {
        let _ = Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension").status();
    }
}

/// `launchctl kickstart` the agent (enabled but not answering, e.g. after `daemon.stop`).
pub fn kickstart(bundle: &Path) {
    if let Some(plist) = bundled_agent_plist(bundle) {
        let _ = Command::new("/bin/launchctl").args(["kickstart", &format!("gui/{}/{}", uid(), label_of(&plist))]).output();
    }
}

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

// ------------------------------------------------------------------ stable daemon binary

/// `bin/current/midnad` under MIDNA_HOME: the one path every midnad build runs from (launchd's
/// trampoline, `daemon.restart`, `daemon.upgrade` and the upgrade watchdog's fallback), so macOS
/// asks for Local Network access once. `bin/current` is a real directory, and each install
/// renames the new build over this file, keeping the one it replaces as `midnad.prev`.
pub fn current_daemon(home: &Path) -> PathBuf {
    home.join("bin/current/midnad")
}

/// Make `bin/current/midnad` the bundled midnad (and `bin/current/midna` the bundled CLI):
/// `midnad --install-self` renames them over the fixed paths in place, and turns a `bin/current`
/// left a symlink by an older install into a real directory. Skips it when it already is.
pub fn install_daemon(bundle: &Path, home: &Path) -> Result<PathBuf, String> {
    midna_proto::paths::guard_write(home).map_err(|e| e.to_string())?;
    let bundled = bundle.join("Contents/MacOS/midnad");
    if !bundled.is_file() {
        return Err(format!("{} is missing", bundled.display()));
    }
    let cur = current_daemon(home);
    if current_is_dir(home) && same_bytes(&bundled, &cur) {
        return Ok(cur);
    }
    let o = Command::new(&bundled).arg("--install-self").env("MIDNA_HOME", home).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("midnad --install-self: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(cur)
}

/// `bin/current` is a real directory (not an older install's symlink to `bin/<version>-<hash>/`).
fn current_is_dir(home: &Path) -> bool {
    std::fs::symlink_metadata(home.join("bin/current")).is_ok_and(|m| m.is_dir())
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    ma.len() == mb.len() && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// The build id `daemon.info` reports for the build in `path`: the first 16 hex digits of the
/// SHA-256 of its bytes (midnad's `install::build_id`).
pub fn build_id_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => ctx.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(ctx.finish().as_ref().iter().take(8).map(|b| format!("{b:02x}")).collect())
}

/// Does the daemon `daemon.info` describes run the installed build, from `bin/current/midnad`?
/// Every build runs from that one path, so its build id tells them apart: a daemon still
/// running the build an install replaced reports `midnad.prev` and the old id. Daemons from
/// before build ids (0.1.0-beta.61 and older) report a `bin/<version>-<hash>/` path, which the
/// path and version checks catch.
pub fn runs_installed(info: &Value, home: &Path) -> bool {
    let want = current_daemon(home);
    let Ok(want) = std::fs::canonicalize(&want) else {
        return false;
    };
    let running = info.get("binary").and_then(Value::as_str).and_then(|b| std::fs::canonicalize(b).ok());
    if running.as_ref() != Some(&want) || info.get("version").and_then(Value::as_str) != Some(midna_proto::VERSION) {
        return false;
    }
    match info.get("build_id").and_then(Value::as_str) {
        Some(id) => build_id_of(&want).as_deref() == Some(id),
        None => true,
    }
}

/// Delete the `bin/<version>-<hash>/` directories that installs before the fixed path made.
/// The upgrade watchdog falls back to `bin/current/midnad.prev` now, so none is kept. Only once
/// `bin/current` is a real directory, and only call it once the running daemon runs
/// `bin/current/midnad` ([`runs_installed`]): an older daemon still running from a versioned
/// directory needs it for its own fallback.
pub fn prune_old_installs(home: &Path) {
    if !current_is_dir(home) {
        return;
    }
    let dirs = std::fs::read_dir(home.join("bin")).into_iter().flatten().flatten();
    for e in dirs {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name == "current" || name.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let _ = std::fs::remove_dir_all(e.path());
    }
}

pub fn socket_alive(socket: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}

/// Dev mode: start the `midnad` next to this executable (it detaches itself).
pub fn spawn_dev_daemon() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let midnad = exe.with_file_name("midnad");
    if !midnad.is_file() {
        return Err(format!("no midnad next to {}", exe.display()));
    }
    let o = Command::new(&midnad).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

// ------------------------------------------------------------------ midna CLI for agents

#[derive(Clone, Debug, PartialEq)]
pub enum CliLink {
    Dev,
    /// `link` -> `target`, and `link`'s directory is on PATH.
    Linked {
        link: PathBuf,
    },
    /// The link dir isn't on the login shell's PATH; Settings offers to install it anyway.
    NotOnPath {
        dir: PathBuf,
    },
    /// Something that isn't ours already lives at `link`; left alone.
    Conflict {
        link: PathBuf,
    },
    Failed(String),
}

/// Midna Dev: `<its home>/cli`. Else `MIDNA_CLI_LINK_DIR` (tests), else `~/.local/bin`.
pub fn cli_link_dir() -> PathBuf {
    if let Some(h) = midna_proto::paths::DEV_HOME {
        return Path::new(h).join("cli");
    }
    std::env::var_os("MIDNA_CLI_LINK_DIR").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".local/bin"))
}

/// The link dir was chosen for us (Midna Dev, tests): link there whether or not it's on PATH.
pub fn cli_link_dir_pinned() -> bool {
    midna_proto::paths::is_dev() || std::env::var_os("MIDNA_CLI_LINK_DIR").is_some()
}

/// The user's PATH as their login shell sets it (the app's own PATH from launchd is minimal).
/// Reads only; never edits shell files.
pub use midna_proto::preview_cmd::login_shell_path;

fn dir_on_path(dir: &Path, path: &str) -> bool {
    let want = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    path.split(':').any(|p| !p.is_empty() && std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p)) == want)
}

/// Is `link` a symlink we made (pointing at some midna home's `bin/current/midna`)?
fn is_our_link(link: &Path) -> bool {
    std::fs::read_link(link).is_ok_and(|t| t.ends_with("bin/current/midna"))
}

/// Link `<dir>/midna` -> `MIDNA_HOME/bin/current/midna`. `force_dir`: install even when `dir`
/// isn't on PATH (the human asked in Settings).
pub fn link_cli(home: &Path, shell_path: Option<&str>, force_dir: bool) -> CliLink {
    let dir = cli_link_dir();
    let link = dir.join("midna");
    let target = home.join("bin/current/midna");
    let on_path = cli_link_dir_pinned() || shell_path.is_some_and(|p| dir_on_path(&dir, p));
    if std::fs::symlink_metadata(&link).is_ok() {
        if !is_our_link(&link) {
            return CliLink::Conflict { link };
        }
        if std::fs::read_link(&link).ok().as_deref() == Some(target.as_path()) {
            return if on_path { CliLink::Linked { link } } else { CliLink::NotOnPath { dir } };
        }
    }
    if !on_path && !force_dir {
        return CliLink::NotOnPath { dir };
    }
    if let Err(e) = midna_proto::paths::guard_write(&link).and_then(|()| std::fs::create_dir_all(&dir)) {
        return CliLink::Failed(format!("{}: {e}", dir.display()));
    }
    let tmp = dir.join(format!(".midna.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    if let Err(e) = std::os::unix::fs::symlink(&target, &tmp).and_then(|_| std::fs::rename(&tmp, &link)) {
        let _ = std::fs::remove_file(&tmp);
        return CliLink::Failed(e.to_string());
    }
    if on_path { CliLink::Linked { link } } else { CliLink::NotOnPath { dir } }
}

// ------------------------------------------------------------------ relaunch

/// Start `app` again once this process has exited (LaunchServices `open`), e.g. after an
/// update or an Accessibility grant (a running process never sees a new grant). The caller
/// quits right after.
pub fn relaunch_after_exit(app: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let pid = std::process::id().to_string();
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", "i=0; while kill -0 \"$1\" 2>/dev/null && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done; exec /usr/bin/open \"$2\"", "sh", &pid])
        .arg(app)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_detection() {
        assert_eq!(bundle_of(Path::new("/A/Midna.app/Contents/MacOS/midna-app")), Some(PathBuf::from("/A/Midna.app")));
        assert_eq!(bundle_of(Path::new("/x/target/debug/midna-app")), None);
        assert_eq!(bundle_of(Path::new("/x/Foo/Contents/MacOS/midna-app")), None);
    }

    #[test]
    fn path_membership() {
        assert!(dir_on_path(Path::new("/usr/bin"), "/opt/x:/usr/bin"));
        assert!(!dir_on_path(Path::new("/usr/sbin"), "/opt/x:/usr/bin"));
    }

    fn temp_home(tag: &str) -> PathBuf {
        let h = std::env::temp_dir().join(format!("midna-app-inst-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&h);
        std::fs::create_dir_all(h.join("bin/current")).unwrap();
        h
    }

    #[test]
    fn build_id_is_midnads() {
        let home = temp_home("id");
        let f = home.join("bin/current/midnad");
        std::fs::write(&f, b"abc").unwrap();
        // SHA-256("abc") starts ba7816bf8f01cfea.
        assert_eq!(build_id_of(&f).as_deref(), Some("ba7816bf8f01cfea"));
        assert_eq!(build_id_of(&home.join("missing")), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_build_id_tells_builds_at_the_fixed_path_apart() {
        let home = temp_home("runs");
        let cur = current_daemon(&home);
        let prev = home.join("bin/current/midnad.prev");
        std::fs::write(&cur, b"new build").unwrap();
        std::fs::write(&prev, b"old build").unwrap();
        let info = |binary: &Path, version: &str, id: Option<String>| json_info(binary, version, id);
        let (new_id, old_id) = (build_id_of(&cur), build_id_of(&prev));
        assert!(runs_installed(&info(&cur, midna_proto::VERSION, new_id.clone()), &home));
        assert!(!runs_installed(&info(&cur, midna_proto::VERSION, old_id.clone()), &home), "another build at the fixed path");
        assert!(!runs_installed(&info(&prev, midna_proto::VERSION, old_id), &home), "the replaced build, still running");
        assert!(!runs_installed(&info(&cur, "0.0.1", new_id), &home), "another version");
        // A daemon from before build ids: its path and version decide.
        assert!(runs_installed(&info(&cur, midna_proto::VERSION, None), &home));
        let versioned = home.join("bin/0.1.0-beta.61-abcd1234/midnad");
        std::fs::create_dir_all(versioned.parent().unwrap()).unwrap();
        std::fs::write(&versioned, b"new build").unwrap();
        assert!(!runs_installed(&info(&versioned, midna_proto::VERSION, None), &home), "a versioned directory");
        std::fs::remove_file(&cur).unwrap();
        assert!(!runs_installed(&info(&cur, midna_proto::VERSION, None), &home), "nothing installed");
        let _ = std::fs::remove_dir_all(&home);
    }

    fn json_info(binary: &Path, version: &str, id: Option<String>) -> Value {
        let mut v = serde_json::json!({ "binary": binary, "version": version });
        if let Some(id) = id {
            v["build_id"] = id.into();
        }
        v
    }

    #[test]
    fn pruning_removes_versioned_dirs_once_current_is_a_directory() {
        let home = temp_home("prune");
        let bin = home.join("bin");
        for d in ["0.1.0-beta.60-aaaa1111", "0.1.0-beta.61-bbbb2222", ".current.new.42"] {
            std::fs::create_dir_all(bin.join(d)).unwrap();
            std::fs::write(bin.join(d).join("midnad"), b"x").unwrap();
        }
        std::fs::write(bin.join("current/midnad"), b"x").unwrap();
        // While bin/current is still a symlink, nothing goes.
        std::fs::rename(bin.join("current"), bin.join("real")).unwrap();
        std::os::unix::fs::symlink("0.1.0-beta.61-bbbb2222", bin.join("current")).unwrap();
        prune_old_installs(&home);
        assert!(bin.join("0.1.0-beta.60-aaaa1111").is_dir() && bin.join("real").is_dir());
        std::fs::remove_file(bin.join("current")).unwrap();
        std::fs::rename(bin.join("real"), bin.join("current")).unwrap();
        prune_old_installs(&home);
        let mut left: Vec<String> = std::fs::read_dir(&bin).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [".current.new.42", "current"]);
        assert!(bin.join("current/midnad").is_file());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn cli_link_respects_foreign_files() {
        let tmp = std::env::temp_dir().join(format!("midna-cli-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        unsafe { std::env::set_var("MIDNA_CLI_LINK_DIR", &tmp) };
        let home = tmp.join("home");
        assert_eq!(link_cli(&home, None, false), CliLink::Linked { link: tmp.join("midna") });
        assert_eq!(std::fs::read_link(tmp.join("midna")).unwrap(), home.join("bin/current/midna"));
        // a file that isn't our link is never replaced
        std::fs::remove_file(tmp.join("midna")).unwrap();
        std::fs::write(tmp.join("midna"), "#!/bin/sh\n").unwrap();
        assert!(matches!(link_cli(&home, None, false), CliLink::Conflict { .. }));
        unsafe { std::env::remove_var("MIDNA_CLI_LINK_DIR") };
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
