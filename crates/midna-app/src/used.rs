//! Tells each Mac whose window is open here that you're at this one (`window.used`), so
//! `midna focus` shows a terminal on the Mac you're using (midnad `front.rs`). Said when you
//! click or type in midna, or switch to it.
use crate::backend::{Backend, ConnState};
use gpui_kit::App;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// While you keep using midna, how often it says so again. Less than it takes to change Macs.
const EVERY: Duration = Duration::from_secs(2);

static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// The Macs being told now: one that's slow to answer isn't told twice at once.
static TELLING: Mutex<Option<HashSet<crate::windows::MacId>>> = Mutex::new(None);

/// Keys in any of midna's windows count. Clicks are counted by the windows' roots.
pub fn init(cx: &mut App) {
    cx.intercept_keystrokes(|_, _, cx| now(cx)).detach();
}

fn due(last: &mut Option<Instant>, now: Instant) -> bool {
    let due = last.is_none_or(|t| now.duration_since(t) >= EVERY);
    if due {
        *last = Some(now);
    }
    due
}

/// You just used midna here.
pub fn now(cx: &mut App) {
    if !due(&mut LAST.lock().unwrap(), Instant::now()) {
        return;
    }
    // Deferred: the window this came from is being updated.
    cx.defer(|cx| {
        for (b, conn) in crate::windows::backends(cx) {
            // A call through a link that's down would try to open it again.
            if conn == ConnState::Connected {
                tell(b);
            }
        }
    });
}

/// A main window came to the front: you did that only if this Mac's keyboard, mouse or trackpad
/// was just used. Otherwise midna did (a relaunch after an update, a `front` nobody's here for).
pub fn switched_to(cx: &mut App) {
    if since_input() < EVERY {
        now(cx);
    }
}

fn tell(b: Arc<dyn Backend>) {
    let mac = crate::backend::mac_id(&*b);
    if !TELLING.lock().unwrap().get_or_insert_default().insert(mac.clone()) {
        return;
    }
    std::thread::spawn(move || {
        // An older midnad doesn't know it: nothing to do about that here.
        let _ = b.call("window.used", Value::Null);
        TELLING.lock().unwrap().get_or_insert_default().remove(&mac);
    });
}

/// How long since this PC's keyboard or mouse was used. The tick count wraps every 49 days.
#[cfg(windows)]
fn since_input() -> Duration {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: GetLastInputInfo fills `last`, whose size it's told.
    let (ok, now) = unsafe { (GetLastInputInfo(&mut last), GetTickCount()) };
    if ok == 0 { Duration::MAX } else { Duration::from_millis(now.wrapping_sub(last.dwTime).into()) }
}

/// Not known elsewhere: only clicks and keys in midna count.
#[cfg(not(any(target_os = "macos", windows)))]
fn since_input() -> Duration {
    Duration::MAX
}

/// How long since this Mac's own keyboard, mouse or trackpad was used.
#[cfg(target_os = "macos")]
fn since_input() -> Duration {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }
    const HID_SYSTEM_STATE: i32 = 1;
    const ANY_INPUT: u32 = u32::MAX;
    let s = unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT) };
    Duration::try_from_secs_f64(s).unwrap_or(Duration::MAX)
}

/// Answer midnad's `window.command` that carried `ask` (an older midnad's has none): `shown`,
/// `coming` or `failed`. Off the UI thread.
pub fn answer(b: &Arc<dyn Backend>, ask: Option<u64>, state: &'static str) {
    let Some(ask) = ask else { return };
    let b = b.clone();
    std::thread::spawn(move || {
        if let Err(e) = b.call("window.shown", json!({ "ask": ask, "state": state })) {
            crate::lifecycle::log(&format!("window.shown {state}: {e}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_use_is_said_every_couple_of_seconds() {
        let t = Instant::now();
        let mut last = None;
        assert!(due(&mut last, t));
        assert!(!due(&mut last, t + Duration::from_millis(1900)));
        assert!(due(&mut last, t + EVERY));
        assert!(!due(&mut last, t + EVERY + Duration::from_millis(10)));
    }
}
