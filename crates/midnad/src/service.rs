//! Linux: midnad as a systemd user service, which starts it at sign-in (what the LaunchAgent in
//! Midna.app does on macOS), and what midnad reads back from the user's systemd.
//!
//! `midnad --install-service` puts this binary at `$MIDNA_HOME/bin/current/midnad` and writes
//! and enables the unit; `midnad --remove-service` stops and removes it. The unit runs
//! `midnad --launchd`: output to `$MIDNA_HOME/midnad.log`, always from that one path.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The unit file for a midnad serving `home`.
///
/// - `KillMode=process` with SIGINT: stopping it is midnad's own stop, which hangs up every
///   terminal; systemd doesn't signal the terminals' processes itself.
/// - `Restart=on-failure`: `midna daemon stop` is a clean exit and stays stopped.
/// - `OOMPolicy=continue`: when the kernel ends a build in a terminal for memory, systemd would
///   otherwise stop the service, and every terminal with it.
fn unit(binary: &Path, home: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=midna: terminals and agents\n\
         StartLimitIntervalSec=60\n\
         StartLimitBurst=5\n\
         \n\
         [Service]\n\
         Type=exec\n\
         ExecStart={} --launchd --home {}\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         KillMode=process\n\
         KillSignal=SIGINT\n\
         TimeoutStopSec=30\n\
         OOMPolicy=continue\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        quoted(binary, true),
        quoted(home, false)
    )
}

/// A path as a word of `ExecStart=`: quoted, with `%` (a specifier) and `$` (a variable, though
/// never in the program's own path) doubled.
fn quoted(p: &Path, program: bool) -> String {
    let s = p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    format!("\"{}\"", if program { s } else { s.replace('$', "$$") })
}

fn unit_path() -> PathBuf {
    midna_proto::paths::daemon_unit_path()
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let what = format!("systemctl --user {}", args.join(" "));
    let o = Command::new("systemctl").arg("--user").args(args).output().map_err(|e| format!("{what}: {e} (midna starts at sign-in through systemd)"))?;
    if o.status.success() { Ok(()) } else { Err(format!("{what}: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}

/// Install this binary into `home`, write its unit, turn it on, and start it unless a midnad
/// already answers on `socket`. What it did, for the human.
pub fn install(home: &Path, socket: &Path) -> Result<String, String> {
    let path = unit_path();
    midna_proto::paths::guard_write(&path).map_err(|e| e.to_string())?;
    let home = std::path::absolute(home).map_err(|e| format!("{}: {e}", home.display()))?;
    crate::install::install_self(&home).map_err(|e| format!("install into {}: {e}", home.display()))?;
    let text = unit(&crate::install::current_binary(&home), &home);
    let dir = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, text)).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = midna_proto::paths::daemon_unit();
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", &name])?;
    if midna_proto::ipc::UnixStream::connect(socket).is_ok() {
        return Ok(format!("{name} starts midnad at sign-in; the midnad running now carries on"));
    }
    systemctl(&["start", &name])?;
    Ok(format!("{name} starts midnad at sign-in, and is running"))
}

/// Stop the service (hanging up its terminals) and remove its unit. MIDNA_HOME stays.
pub fn remove() -> Result<String, String> {
    let (path, name) = (unit_path(), midna_proto::paths::daemon_unit());
    midna_proto::paths::guard_write(&path).map_err(|e| e.to_string())?;
    if !path.exists() {
        return Ok(format!("{name} isn't installed"));
    }
    systemctl(&["disable", "--now", &name])?;
    std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    systemctl(&["daemon-reload"])?;
    Ok(format!("removed {name}"))
}

/// Whether sign-in starts midnad: the unit is there, and the link `systemctl enable` makes.
pub fn enabled() -> bool {
    let path = unit_path();
    path.is_file() && path.with_file_name("default.target.wants").join(midna_proto::paths::daemon_unit()).exists()
}

/// Which display and bus a terminal's programs talk to. midnad starts before the desktop does,
/// so its own environment may not say.
const DESKTOP_VARS: [&str; 6] = ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "SSH_AUTH_SOCK"];

/// More handles than a call on the session bus opens.
const BUS_HANDLES: usize = 32;

/// The desktop's variables midnad itself doesn't have, from the user's systemd (desktops hand
/// theirs to it as they start). Empty when midnad has a display already, or there's no systemd,
/// or midnad is nearly out of file handles: the D-Bus client panics when it can't open its own,
/// and a terminal without a display beats one that doesn't start.
pub fn desktop_env() -> Vec<(String, String)> {
    if ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some()) || !crate::fd_limit::room_for(BUS_HANDLES) {
        return vec![];
    }
    manager_env().map(|e| pick(&e)).unwrap_or_default().into_iter().filter(|(k, _)| std::env::var_os(k).is_none()).collect()
}

fn manager_env() -> zbus::Result<Vec<String>> {
    const NAME: &str = "org.freedesktop.systemd1";
    let bus = zbus::blocking::connection::Builder::session()?.method_timeout(Duration::from_secs(1)).build()?;
    zbus::blocking::Proxy::new(&bus, NAME, "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager")?.get_property("Environment")
}

fn pick(env: &[String]) -> Vec<(String, String)> {
    env.iter().filter_map(|l| l.split_once('=')).filter(|(k, _)| DESKTOP_VARS.contains(k)).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_quotes_its_paths() {
        let u = unit(Path::new("/home/a b/bin/current/midnad"), Path::new("/home/a b/50%$x"));
        assert!(u.contains("ExecStart=\"/home/a b/bin/current/midnad\" --launchd --home \"/home/a b/50%%$$x\"\n"), "{u}");
        assert!(u.contains("\nKillSignal=SIGINT\n") && u.contains("\nWantedBy=default.target\n"), "{u}");
    }

    #[test]
    fn only_the_desktops_variables_are_taken() {
        let env = ["DISPLAY=:0", "PATH=/x", "WAYLAND_DISPLAY=wayland-0", "bad"].map(str::to_string);
        assert_eq!(pick(&env), [("DISPLAY".to_string(), ":0".to_string()), ("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string())]);
    }
}
