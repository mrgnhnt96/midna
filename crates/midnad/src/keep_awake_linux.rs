//! Keeping a Linux PC awake: an idle inhibitor lock from logind, held while its file descriptor
//! is open (`systemd-inhibit` lists it). It stops only sleep from idleness: suspending by hand,
//! closing the lid and locking the screen work as ever.
//!
//! GNOME suspends an idle PC by its own clock and doesn't look at logind's locks, so its session
//! manager is asked as well. That is best effort: other desktops don't have it.
use midna_proto::keep_awake::Battery;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use zbus::blocking::{Connection, connection::Builder};

const TIMEOUT: Duration = Duration::from_secs(5);
/// GNOME's flag for "inhibit suspending the session".
const GNOME_SUSPEND: u32 = 4;

struct Held {
    _lock: OwnedFd,
    /// GNOME drops its inhibitor when the connection that asked closes.
    _gnome: Option<Connection>,
}

#[derive(Default)]
struct Locks {
    last: u32,
    held: Option<HashMap<u32, Held>>,
    /// Why the last lock was refused.
    refused: String,
}

static LOCKS: Mutex<Locks> = Mutex::new(Locks { last: 0, held: None, refused: String::new() });

fn locks() -> MutexGuard<'static, Locks> {
    LOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Take the lock; its id. The error has no number on Linux: [`refused`] has the reason.
pub fn create(name: &str) -> Result<u32, i32> {
    // `name` is "midna: what it's for": who and why, to logind.
    let (who, why) = name.split_once(": ").unwrap_or(("midna", name));
    let lock = inhibit(who, why);
    let gnome = lock.is_ok().then(|| gnome_inhibit(why)).flatten();
    let mut l = locks();
    match lock {
        Ok(lock) => {
            l.last = l.last.wrapping_add(1).max(1);
            let id = l.last;
            l.held.get_or_insert_with(HashMap::new).insert(id, Held { _lock: lock, _gnome: gnome });
            Ok(id)
        }
        Err(e) => {
            l.refused = e.to_string();
            Err(-1)
        }
    }
}

pub fn release(id: u32) {
    let held = locks().held.as_mut().and_then(|m| m.remove(&id));
    drop(held);
}

/// Why logind refused the last lock.
pub fn refused() -> String {
    locks().refused.clone()
}

fn inhibit(who: &str, why: &str) -> zbus::Result<OwnedFd> {
    let bus = Builder::system()?.method_timeout(TIMEOUT).build()?;
    let reply = bus.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "Inhibit", &("idle", who, why, "block"))?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
    Ok(fd.into())
}

fn gnome_inhibit(why: &str) -> Option<Connection> {
    let bus = Builder::session().ok()?.method_timeout(TIMEOUT).build().ok()?;
    bus.call_method(Some("org.gnome.SessionManager"), "/org/gnome/SessionManager", Some("org.gnome.SessionManager"), "Inhibit", &("com.mrgnhnt.midna", 0u32, why, GNOME_SUSPEND)).ok()?;
    Some(bus)
}

/// The battery: charge and whether it's on AC. None on a PC without one.
pub fn battery() -> Option<Battery> {
    battery_in(Path::new("/sys/class/power_supply"))
}

/// `scope` is `Device` for a mouse's or a headset's battery: not the PC's. With two batteries the
/// charge is of both together.
fn battery_in(dir: &Path) -> Option<Battery> {
    let read = |p: &Path, name: &str| std::fs::read_to_string(p.join(name)).ok().map(|s| s.trim().to_string());
    let (mut now, mut full, mut percents, mut discharging, mut mains) = (0u64, 0u64, vec![], false, None);
    for p in std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        match read(&p, "type").as_deref() {
            Some("Battery") if read(&p, "scope").as_deref() != Some("Device") => {
                let Some(percent) = read(&p, "capacity").and_then(|c| c.parse::<u64>().ok()) else { continue };
                percents.push(percent.min(100));
                discharging |= read(&p, "status").as_deref() == Some("Discharging");
                let num = |a: &str, b: &str| read(&p, a).or_else(|| read(&p, b)).and_then(|n| n.parse::<u64>().ok());
                if let (Some(n), Some(f)) = (num("energy_now", "charge_now"), num("energy_full", "charge_full")) {
                    now += n;
                    full += f;
                }
            }
            Some("Mains" | "USB") => {
                let on = read(&p, "online").is_some_and(|o| o != "0");
                mains = Some(mains.unwrap_or(false) || on);
            }
            _ => {}
        }
    }
    let percent = match percents[..] {
        [] => return None,
        [one] => one,
        _ if full > 0 => (now * 100 / full).min(100),
        _ => percents.iter().sum::<u64>() / percents.len() as u64,
    };
    Some(Battery { percent: percent as u8, on_ac: mains.unwrap_or(!discharging) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_from_sysfs() {
        let dir = std::env::temp_dir().join(format!("midna-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let supply = |name: &str, files: &[(&str, &str)]| {
            let p = dir.join(name);
            std::fs::create_dir_all(&p).unwrap();
            for (f, v) in files {
                std::fs::write(p.join(f), format!("{v}\n")).unwrap();
            }
        };
        assert!(battery_in(&dir).is_none());
        supply("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "3")]);
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        assert!(battery_in(&dir).is_none(), "a mouse's battery isn't the PC's");
        supply("BAT0", &[("type", "Battery"), ("capacity", "80"), ("status", "Discharging")]);
        let b = battery_in(&dir).unwrap();
        assert_eq!((b.percent, b.on_ac), (80, false));
        supply("AC", &[("online", "1")]);
        assert!(battery_in(&dir).unwrap().on_ac);
        supply("BAT0", &[("energy_now", "10"), ("energy_full", "100")]);
        supply("BAT1", &[("type", "Battery"), ("capacity", "100"), ("energy_now", "50"), ("energy_full", "50")]);
        assert_eq!(battery_in(&dir).unwrap().percent, 40, "both together");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
