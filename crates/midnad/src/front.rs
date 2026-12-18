//! Which Mac a `front`, `split` or `open_screen` goes to: the one the human used last. A window
//! of this Mac's app and one driving this Mac from another both listen here, so each app says
//! when the human clicks, types in or switches to it (`window.used`), and answers whether it
//! showed what was asked (`window.shown`). DECISIONS.md, "A focused terminal shows on the Mac
//! you're using".
use crate::daemon::Daemon;
use midna_proto::ShownState;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// None: this Mac's own app, else the paired Mac's fingerprint (`Actor::peer`).
pub type Mac = Option<String>;

/// How long a Mac may stay silent before the next one is asked: its window closed (only its
/// needs-you feed still listens), its app is too old to answer, or it's asleep.
const SILENT: Duration = Duration::from_secs(2);
/// How long after `coming` (a terminal just opened isn't in the window's list yet) it may take.
const COMING: Duration = Duration::from_secs(8);

/// Not persisted: after a restart this Mac is asked until an app reports again.
#[derive(Default)]
pub struct Fronts {
    used: Mutex<HashMap<Mac, Instant>>,
    asks: Mutex<HashMap<u64, (Mac, Sender<ShownState>)>>,
    next: AtomicU64,
}

/// What came of a command.
#[derive(Default)]
pub struct Outcome {
    pub delivered: u32,
    /// The Mac that answered, and whether it showed it. None: none answered.
    pub answer: Option<(Mac, bool)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The Macs to ask, in turn: the one the call came from, then the last used, then this one.
/// Another Mac nobody has used isn't asked: it may only be listening for its needs-you pill.
fn order(listening: &HashSet<Mac>, used: &HashMap<Mac, Instant>, caller: Option<Mac>) -> Vec<Mac> {
    let mut by_use: Vec<(&Mac, &Instant)> = used.iter().collect();
    by_use.sort_by(|a, b| b.1.cmp(a.1));
    let mut out: Vec<Mac> = vec![];
    for m in caller.into_iter().chain(by_use.into_iter().map(|(m, _)| m.clone())).chain([None]) {
        if listening.contains(&m) && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

impl Fronts {
    /// `window.used`: the human is at `mac`.
    pub fn used(&self, mac: Mac) {
        lock(&self.used).insert(mac, Instant::now());
    }

    /// `window.shown`: `mac`'s answer. False when it wasn't asked, or answered too late.
    pub fn answer(&self, ask: u64, mac: &Mac, state: ShownState) -> bool {
        lock(&self.asks).get(&ask).is_some_and(|(asked, tx)| asked == mac && tx.send(state).is_ok())
    }
}

/// Send `window.command` `params` to the Mac the human is at and wait for its answer, asking
/// the next one only when it says nothing. `caller` is the Mac whose app asked, if one did.
pub fn show(d: &Daemon, params: &Value, caller: Option<Mac>) -> Outcome {
    let f = &d.fronts;
    let macs = order(&d.gui_macs(), &lock(&f.used), caller);
    let mut out = Outcome::default();
    for mac in macs {
        let ask = f.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = channel();
        lock(&f.asks).insert(ask, (mac.clone(), tx));
        let mut p = params.clone();
        p["ask"] = json!(ask);
        let sent = d.gui_send_to(&mac, "window.command", p);
        out.delivered += sent;
        let mut said = if sent > 0 { rx.recv_timeout(SILENT).ok() } else { None };
        if said == Some(ShownState::Coming) {
            said = Some(rx.recv_timeout(COMING).unwrap_or(ShownState::Failed));
        }
        lock(&f.asks).remove(&ask);
        if let Some(s) = said {
            out.answer = Some((mac, s == ShownState::Shown));
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(s: &str) -> Mac {
        Some(s.to_string())
    }

    #[test]
    fn the_mac_used_last_is_asked_first() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let all: HashSet<Mac> = [None, mac("work"), mac("air")].into();
        // Nobody has said anything: only this Mac, never one that may just be listening.
        assert_eq!(order(&all, &HashMap::new(), None), [None]);
        let used: HashMap<Mac, Instant> = [(None, at(1)), (mac("work"), at(3)), (mac("air"), at(2))].into();
        assert_eq!(order(&all, &used, None), [mac("work"), mac("air"), None]);
        // The Mac whose app asked comes before the one used last.
        assert_eq!(order(&all, &used, Some(None)), [None, mac("work"), mac("air")]);
        // One that left is skipped, this Mac included.
        assert_eq!(order(&[mac("air")].into(), &used, None), [mac("air")]);
    }

    #[test]
    fn only_the_mac_asked_may_answer() {
        let f = Fronts::default();
        let (tx, rx) = channel();
        lock(&f.asks).insert(7, (mac("work"), tx));
        assert!(!f.answer(7, &None, ShownState::Shown));
        assert!(!f.answer(8, &mac("work"), ShownState::Shown));
        assert!(rx.try_recv().is_err());
        assert!(f.answer(7, &mac("work"), ShownState::Shown));
        assert_eq!(rx.try_recv(), Ok(ShownState::Shown));
    }
}
