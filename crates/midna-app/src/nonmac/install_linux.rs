//! Linux's half of the install (`nonmac/install.rs`).
//!
//! A packaged build (`packaging/package-linux.sh`) is the folder `usr/lib/midna`, holding
//! `midna-app`, `midnad`, `midna` and [`BUNDLE_MARKER`], whose first line says which package it
//! came in ([`Package`]):
//!
//! - the .deb puts it in `/usr/lib/midna`, with `/usr/bin/midna`, the desktop entry and the icon
//!   beside it, so there's nothing of those to add here, and apt replaces it;
//! - an AppImage is one file, mounted somewhere new each time it runs, so the app writes a desktop
//!   entry and an icon that name the file, links the `midna` command into `~/.local/bin`, and
//!   replaces the file to update itself (`update_linux.rs`).
//!
//! Both register midnad as the user's own systemd service (`midnad --install-service`), which
//! runs the copy in `MIDNA_HOME/bin/current`, never the package's.
use super::*;
use std::sync::OnceLock;

/// What an AppImage's own runtime sets for the program in it. Taken out of the environment, or a
/// browser or an editor the app starts would think it's that AppImage.
const APPIMAGE_VARS: [&str; 4] = ["APPIMAGE", "APPDIR", "ARGV0", "OWD"];
/// Our line in a desktop entry the app wrote, naming its AppImage: only an entry with it is
/// ever replaced or removed.
const ENTRY_MARK: &str = "X-Midna-AppImage=";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Package {
    Deb,
    AppImage,
}

/// How the build in `bundle` was packaged and its version, from its marker's first line
/// (`Midna 1.2.3 appimage. With this file…`).
pub fn package(marker: &str) -> Option<(Package, String)> {
    let kind = match marker.lines().next()?.split_whitespace().map(|w| w.trim_end_matches('.')).find(|w| matches!(*w, "deb" | "appimage"))? {
        "deb" => Package::Deb,
        _ => Package::AppImage,
    };
    Some((kind, marker_version(marker)?))
}

fn package_of(bundle: &Path) -> Option<Package> {
    std::fs::read_to_string(bundle.join(BUNDLE_MARKER)).ok().and_then(|t| package(&t)).map(|(k, _)| k)
}

static APPIMAGE: OnceLock<PathBuf> = OnceLock::new();

/// Note which AppImage this is and drop its runtime's variables. Call first in `main`, before
/// there's another thread.
pub fn take_appimage_env() {
    let Mode::Installed { bundle } = mode() else { return };
    if package_of(&bundle) != Some(Package::AppImage) {
        return;
    }
    if let Some(p) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) {
        let _ = APPIMAGE.set(p);
    }
    for v in APPIMAGE_VARS {
        // SAFETY: `main` calls this before it starts any thread.
        unsafe { std::env::remove_var(v) };
    }
}

/// The AppImage this app runs from. None for a .deb, a `cargo` build, or an AppImage someone
/// unpacked.
pub fn appimage() -> Option<&'static Path> {
    APPIMAGE.get().map(PathBuf::as_path)
}

/// Can this install replace itself? Only an AppImage, in a folder the user can write.
pub fn updates_itself() -> bool {
    appimage().and_then(Path::parent).is_some_and(writable)
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: a NUL-terminated string we own.
    unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// Why this install doesn't replace itself, for the human.
pub fn why_not_itself() -> String {
    match appimage().and_then(Path::parent) {
        Some(dir) => format!("Midna can't replace itself: you can't write to {}.", dir.display()),
        None => "This Midna came as a package, which doesn't replace itself.".into(),
    }
}

/// The program that starts this install's app, the same after an update: the AppImage, else
/// `/usr/bin/midna-app` when that's this build, else the executable itself.
pub fn program(bundle: &Path) -> PathBuf {
    if let Some(a) = appimage() {
        return a.to_path_buf();
    }
    let exe = bundle.join("midna-app");
    let bin = PathBuf::from("/usr/bin/midna-app");
    if is_same(&bin, &exe) { bin } else { exe }
}

fn is_same(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
}

// ------------------------------------------------------------------ midnad

fn run_midnad(bundle: &Path, args: &[&str]) -> Result<String, String> {
    let o = Command::new(bundle.join("midnad")).args(args).stdin(std::process::Stdio::null()).output().map_err(|e| format!("midnad {}: {e}", args[0]))?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).trim().to_string());
    }
    let why = String::from_utf8_lossy(&o.stderr).trim().to_string();
    Err(if why.is_empty() { format!("midnad {}: {}", args[0], o.status) } else { why })
}

/// Put the package's midnad and midna into `MIDNA_HOME/bin/current`.
pub fn install_daemon(bundle: &Path, home: &Path) -> Result<PathBuf, String> {
    run_midnad(bundle, &["--install-self", "--home", &home.to_string_lossy()])?;
    Ok(current_daemon(home))
}

/// The link `systemctl --user enable` makes, which is what starts the service at sign-in.
fn wants_link() -> PathBuf {
    midna_proto::paths::daemon_unit_path().with_file_name("default.target.wants").join(midna_proto::paths::daemon_unit())
}

pub fn login_status(_bundle: &Path) -> LoginItem {
    let on = midna_proto::paths::daemon_unit_path().is_file() && std::fs::symlink_metadata(wants_link()).is_ok();
    if on { LoginItem::Enabled } else { LoginItem::NotRegistered }
}

fn systemctl(args: &[&str]) -> Option<String> {
    let o = Command::new("systemctl").arg("--user").args(args).stdin(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// The human switched the service off (`systemctl --user disable`). systemd has to say so: with
/// no systemd to ask, a unit with no link is one that never got as far as being enabled.
fn switched_off(bundle: &Path) -> bool {
    midna_proto::paths::daemon_unit_path().is_file() && login_status(bundle) == LoginItem::NotRegistered && systemctl(&["is-enabled", &midna_proto::paths::daemon_unit()]).as_deref() == Some("disabled")
}

/// Register midnad's service, start it and turn it on at sign-in. Without a systemd to do that
/// midnad is started directly, so there are terminals all the same until the user signs out.
pub fn register(bundle: &Path) -> LoginItem {
    let (home, socket) = (midna_proto::paths::midna_home(), crate::backend::daemon::socket_path());
    match run_midnad(bundle, &["--install-service", "--home", &home.to_string_lossy(), "--socket", &socket.to_string_lossy()]) {
        Ok(_) => login_status(bundle),
        Err(e) => {
            start_directly(&home, &socket);
            LoginItem::Failed(e)
        }
    }
}

/// What each launch does: [`register`], but a service the human switched off stays off; it's only
/// started. (Settings' button switches it back on.)
pub fn register_at_launch(bundle: &Path) -> LoginItem {
    if !switched_off(bundle) {
        return register(bundle);
    }
    if !socket_alive(&crate::backend::daemon::socket_path()) {
        kickstart(bundle);
    }
    LoginItem::NotRegistered
}

fn start_directly(home: &Path, socket: &Path) {
    if socket_alive(socket) {
        return;
    }
    let mut cmd = Command::new(current_daemon(home));
    cmd.args(["--launchd", "--home"]).arg(home).arg("--socket").arg(socket);
    cmd.current_dir("/").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    detach(&mut cmd);
    match cmd.spawn() {
        Ok(_) => crate::lifecycle::log("started midnad without a service"),
        Err(e) => crate::lifecycle::log(&format!("midnad not started: {e}")),
    }
}

/// Stop the service and take it out. Where systemd doesn't answer (or the user isn't signed in,
/// when a package is removed), its files go all the same, so it can't start again.
pub fn unregister(bundle: &Path) -> Result<(), String> {
    let r = run_midnad(bundle, &["--remove-service"]);
    let unit = midna_proto::paths::daemon_unit_path();
    if r.is_ok() || !unit.exists() {
        return r.map(drop);
    }
    midna_proto::paths::guard_write(&unit).and_then(|()| std::fs::remove_file(&unit)).map_err(|e| format!("{}: {e}", unit.display()))?;
    let _ = std::fs::remove_file(wants_link());
    Ok(())
}

pub fn open_login_items() {}

pub fn kickstart(_bundle: &Path) {
    let _ = systemctl(&["start", &midna_proto::paths::daemon_unit()]);
}

// ------------------------------------------------------------------ the desktop entry

fn entry_path() -> PathBuf {
    midna_proto::paths::app_data_dir().join("applications").join(format!("{}.desktop", midna_proto::paths::app_id()))
}

/// The icon's place under a `share` folder.
fn icon_in(share: &Path) -> PathBuf {
    share.join("icons/hicolor/256x256/apps").join(format!("{}.png", midna_proto::paths::app_id()))
}

/// A path as the one word of `Exec=`: quoted, with the characters special inside the quotes
/// escaped, `%` doubled (it starts a field code), then the file's own escaping of backslashes.
fn exec_word(p: &str) -> String {
    let mut quoted = String::from("\"");
    for c in p.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

/// The package's own desktop entry (`template`), starting `program` instead.
fn entry_for(template: &str, program: &Path) -> Result<String, String> {
    let p = program.to_str().filter(|p| !p.contains(char::is_control)).ok_or_else(|| format!("{}: a desktop entry can't hold this path", program.display()))?;
    let plain = p.replace('\\', "\\\\");
    let mut out = String::new();
    for line in template.lines().filter(|l| !l.starts_with("TryExec=") && !l.starts_with(ENTRY_MARK)) {
        if line.starts_with("Exec=") {
            // With TryExec, a menu drops the entry once the file is gone.
            out.push_str(&format!("Exec={}\nTryExec={plain}\n{ENTRY_MARK}{plain}\n", exec_word(p)));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// The AppImage an entry we wrote starts; None when the entry isn't ours.
fn entry_appimage(entry: &str) -> Option<PathBuf> {
    entry.lines().find_map(|l| l.strip_prefix(ENTRY_MARK)).map(|p| PathBuf::from(p.replace("\\\\", "\\")))
}

/// An AppImage: put it in the desktop's list of apps, or point its entry at where the file is now.
/// Anything else: drop an entry left by an AppImage that's gone, which would hide the package's.
pub fn sync_desktop_entry(bundle: &Path) -> Result<(), String> {
    let path = entry_path();
    let old = std::fs::read_to_string(&path).ok();
    let Some(appimage) = appimage() else {
        if old.as_deref().and_then(entry_appimage).is_some_and(|a| !a.exists()) {
            remove_desktop_entry();
        }
        return Ok(());
    };
    if old.as_deref().is_some_and(|o| entry_appimage(o).is_none()) {
        return Err(format!("{} isn't one Midna wrote; left alone", path.display()));
    }
    let share = bundle.join("../../share");
    let name = path.file_name().unwrap_or_default();
    let template = share.join("applications").join(name);
    let text = entry_for(&std::fs::read_to_string(&template).map_err(|e| format!("{}: {e}", template.display()))?, appimage)?;
    // The icon first: the entry's change is what makes a desktop look again.
    let (from, to) = (icon_in(&share), icon_in(&midna_proto::paths::app_data_dir()));
    let icon = std::fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
    if std::fs::read(&to).ok().as_ref() != Some(&icon) {
        write(&to, &icon)?;
    }
    if old.as_deref() != Some(&text) { write(&path, text.as_bytes()) } else { Ok(()) }
}

/// Write `path` in one step, making its folder.
fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    let tmp = dir.join(format!(".midna.{}", std::process::id()));
    midna_proto::paths::guard_write(path)
        .and_then(|()| std::fs::create_dir_all(dir))
        .and_then(|()| std::fs::write(&tmp, bytes))
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

/// Remove the entry and icon the app wrote. Returns what went.
pub fn remove_desktop_entry() -> Vec<PathBuf> {
    let entry = entry_path();
    if std::fs::read_to_string(&entry).ok().as_deref().and_then(entry_appimage).is_none() {
        return vec![];
    }
    [entry, icon_in(&midna_proto::paths::app_data_dir())].into_iter().filter(|p| midna_proto::paths::guard_write(p).and_then(|()| std::fs::remove_file(p)).is_ok()).collect()
}

// ------------------------------------------------------------------ the midna command

/// Note the program that starts the app, for `midna <folder>` (`midna-cli`).
pub fn note_program(bundle: &Path, home: &Path) -> Result<(), String> {
    let (path, text) = (midna_proto::paths::app_path_file(home), format!("{}\n", program(bundle).display()));
    if std::fs::read_to_string(&path).is_ok_and(|t| t == text) { Ok(()) } else { write(&path, text.as_bytes()) }
}

/// Another install of Midna than this one, still there, that this home's app was last started
/// from.
pub fn other_program(bundle: &Path, home: &Path) -> Option<PathBuf> {
    let p = PathBuf::from(std::fs::read_to_string(midna_proto::paths::app_path_file(home)).ok()?.trim_end_matches('\n'));
    (p.exists() && !is_same(&p, &program(bundle))).then_some(p)
}

/// The `midna` the package itself put on everyone's PATH.
pub fn packaged_cli(bundle: &Path) -> Option<PathBuf> {
    let link = PathBuf::from("/usr/bin/midna");
    is_same(&link, &bundle.join("midna")).then_some(link)
}

/// The PATH a terminal gets, else this process's.
pub fn login_shell_path() -> Option<String> {
    midna_proto::preview_cmd::login_shell_path().or_else(|| std::env::var("PATH").ok())
}

fn dir_on_path(dir: &Path, path: &str) -> bool {
    std::env::split_paths(path).any(|p| !p.as_os_str().is_empty() && (p == dir || is_same(&p, dir)))
}

/// Link [`cli_link`] to `MIDNA_HOME/bin/current/midna`, even when its folder isn't on PATH yet:
/// Ubuntu's `~/.profile` adds `~/.local/bin` at the next sign-in once the folder is there.
pub fn link_cli(home: &Path, shell_path: Option<&str>, _force_dir: bool) -> CliLink {
    let (dir, link) = (cli_link_dir(), cli_link());
    let target = home.join("bin/current/midna");
    let old = std::fs::read_link(&link).ok();
    if std::fs::symlink_metadata(&link).is_ok() && !old.as_ref().is_some_and(|t| t.ends_with("bin/current/midna")) {
        return CliLink::Conflict { link };
    }
    if old.as_ref() != Some(&target) {
        let tmp = dir.join(format!(".midna.{}", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let made = midna_proto::paths::guard_write(&link)
            .and_then(|()| std::fs::create_dir_all(&dir))
            .and_then(|()| std::os::unix::fs::symlink(&target, &tmp))
            .and_then(|()| std::fs::rename(&tmp, &link));
        if let Err(e) = made {
            let _ = std::fs::remove_file(&tmp);
            return CliLink::Failed(format!("{}: {e}", link.display()));
        }
    }
    let on_path = cli_link_dir_pinned() || shell_path.is_some_and(|p| dir_on_path(&dir, p));
    if on_path { CliLink::Linked { link } } else { CliLink::NotOnPath { dir } }
}

// ------------------------------------------------------------------ uninstall and relaunch

/// Is this process in one of this Midna's own terminals? Removing Midna stops midnad, and with it
/// the terminal the removal runs in.
pub fn in_own_terminal() -> bool {
    std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|c| in_unit(&c, &midna_proto::paths::daemon_unit()))
}

fn in_unit(cgroup: &str, unit: &str) -> bool {
    cgroup.lines().any(|l| l.split('/').any(|part| part == unit))
}

/// Start the app again once this process has exited, after an update.
pub fn relaunch_after_exit(bundle: &Path) -> Result<(), String> {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", "i=0; while kill -0 \"$1\" 2>/dev/null && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done; exec \"$2\"", "sh", &std::process::id().to_string()])
        .arg(program(bundle))
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detach(&mut cmd);
    cmd.spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_says_the_package_and_the_version() {
        assert_eq!(package("Midna 1.2.3 deb. With this file\n"), Some((Package::Deb, "1.2.3".into())));
        assert_eq!(package("Midna Dev 0.1.0-beta.9 appimage. With this file beside\n"), Some((Package::AppImage, "0.1.0-beta.9".into())));
        assert_eq!(package("Midna 1.2.3. With this file\ndeb"), None, "only the first line");
        assert_eq!(package("Midna deb."), None);
        assert_eq!(package(""), None);
    }

    #[test]
    fn a_desktop_entry_starts_the_appimage_whatever_its_path_holds() {
        let template = "[Desktop Entry]\nName=Midna\nExec=midna-app\nTryExec=midna-app\nIcon=x\n";
        let path = r#"/home/me/50% of "$x"\a b/Midna.AppImage"#;
        let e = entry_for(template, Path::new(path)).unwrap();
        assert!(e.contains(concat!(r#"Exec="/home/me/50%% of \\"\\$x\\"\\\\a b/Midna.AppImage""#, "\n")), "{e}");
        assert_eq!(e.matches("Exec=").count(), 2, "one Exec and one TryExec: {e}");
        assert!(e.contains(concat!("\nTryExec=", r#"/home/me/50% of "$x"\\a b/Midna.AppImage"#, "\n")), "{e}");
        assert_eq!(entry_appimage(&e), Some(PathBuf::from(path)));
        assert_eq!(entry_for(&e, Path::new(path)).unwrap(), e, "writing it again changes nothing");
        assert_eq!(entry_appimage(template), None);
        assert!(entry_for(template, Path::new("/a\nExec=evil")).is_err());
    }

    #[test]
    fn a_process_in_midnads_unit_is_in_its_terminal() {
        let unit = "com.mrgnhnt.midna.daemon.service";
        let base = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/";
        assert!(in_unit(&format!("{base}{unit}\n"), unit));
        assert!(in_unit(&format!("{base}{unit}/sub\n"), unit));
        assert!(!in_unit(&format!("{base}com.mrgnhnt.midna.dev.daemon.service\n"), unit));
        assert!(!in_unit(&format!("{base}app-gnome.scope\n"), unit));
    }

    #[test]
    fn another_install_is_one_that_still_exists_somewhere_else() {
        let d = std::env::temp_dir().join(format!("midna-install-other-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (bundle, home) = (d.join("lib"), d.join("home"));
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("midna-app"), "").unwrap();
        assert_eq!(other_program(&bundle, &home), None, "never started");
        note_program(&bundle, &home).unwrap();
        assert_eq!(other_program(&bundle, &home), None, "this one");
        let theirs = d.join("Midna.AppImage");
        std::fs::write(midna_proto::paths::app_path_file(&home), format!("{}\n", theirs.display())).unwrap();
        assert_eq!(other_program(&bundle, &home), None, "gone");
        std::fs::write(&theirs, "").unwrap();
        assert_eq!(other_program(&bundle, &home), Some(theirs));
        let _ = std::fs::remove_dir_all(&d);
    }
}
