//! Linux desktop notifications for midnad's `notify.posted` events: the API of the macOS code in
//! `notify.rs`, through the desktop's notification service (`org.freedesktop.Notifications` on
//! the session bus).
//!
//! The service numbers each notification. midna remembers what each number was about ([`Shown`]),
//! so a later one with the same `notify.send` id replaces it, `withdraw` and `clear` find it, and
//! a click, button or dismissal reaches the app as `Clicked`, on the channel macOS's delegate
//! uses. That works while midna runs: one midnad posted (with no app connected) only shows.
//!
//! Every call runs on one thread of its own, so the main thread never waits on the bus; a second
//! one listens for what the human does with them.
//!
//! Sounds: few services play a sound file, so one with a file is posted silent and the file
//! plays here, unless the desktop isn't showing notifications (do not disturb). One without a
//! file leaves the sound to the desktop.
//!
//! With no session bus or no notification service (a bare window manager) there are no banners:
//! Settings ▸ Permissions says so, and the in-app cards still show.
use super::{Clicked, Permission};
use midna_proto::freedesktop::{DESKTOP_ENTRY, NOTIFICATIONS, NOTIFICATIONS_PATH, escape, file_uri, play_sound};
use midna_proto::notify::{Posted, Response, ResponseKind};
use midna_proto::toast::About;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;
use zbus::blocking::{Connection, MessageIterator, connection::Builder};
use zbus::zvariant::Value;
use zbus::{MatchRule, Message, message::Type};

static CLICKS: OnceLock<async_channel::Sender<Clicked>> = OnceLock::new();
/// Is there a notification service, as last seen: -1 not looked yet, 1 no, 2 yes.
static STATUS: AtomicI8 = AtomicI8::new(-1);
static WORKER: OnceLock<mpsc::Sender<Cmd>> = OnceLock::new();

/// How many shown notifications are remembered, newest last.
const KEEP: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(5);
/// The action a click on the notification itself invokes; a button's is `action:<label>`.
const DEFAULT_ACTION: &str = "default";
const ACTION_PREFIX: &str = "action:";
/// `NotificationClosed` reasons: it timed out, and the human dismissed it.
const EXPIRED: u32 = 1;
const DISMISSED: u32 = 2;

enum Cmd {
    Post(Note),
    Withdraw(String),
    Clear(String),
    ClearAll,
    Refresh,
}

struct Note {
    summary: String,
    body: String,
    image: Option<String>,
    actions: Vec<String>,
    /// Up until it's dismissed.
    stays: bool,
    /// The desktop's own sound plays with it.
    desktop_sound: bool,
    /// A sound file to play with it, and how loud (0–100).
    play: Option<(String, u8)>,
    about: About,
}

/// A notification the service has, by its number.
struct Shown {
    number: u32,
    about: About,
}

type Shelf = Arc<Mutex<Vec<Shown>>>;

/// Whether the desktop has a notification service. There's nothing to ask for.
pub fn permission() -> Permission {
    match STATUS.load(Ordering::Relaxed) {
        -1 => Permission::Unknown,
        1 => Permission::Denied,
        _ => Permission::Allowed,
    }
}

/// Take clicks to `clicks`, and look for the notification service. Call once, at launch.
pub fn start(clicks: async_channel::Sender<Clicked>) {
    let _ = CLICKS.set(clicks);
    send(Cmd::Refresh);
}

/// Look again whether there's a notification service.
pub fn refresh_permission() {
    send(Cmd::Refresh);
}

/// Linux never asks: look again.
pub fn request_permission() {
    send(Cmd::Refresh);
}

/// Show one notification about `session` (None: about midna in general).
pub fn post(p: &Posted, session: Option<&str>) {
    let file = p.sound_file.clone().filter(|_| p.sound);
    send(Cmd::Post(Note {
        summary: p.title.clone(),
        body: midna_proto::notify::plain_body(&p.body).to_string(),
        image: p.image.clone(),
        actions: p.actions.clone(),
        stays: p.stay_secs == Some(0),
        desktop_sound: p.sound && file.is_none(),
        play: file.map(|f| (f, p.volume.unwrap_or(100))),
        about: About { session: session.unwrap_or_default().to_string(), needs_you: p.needs_you_id.clone(), id: p.id.clone(), open: p.open.clone() },
    }));
}

/// Take a `notify.send` notification away (`notify.withdraw`).
pub fn withdraw(id: &str) {
    send(Cmd::Withdraw(id.to_string()));
}

/// Take every midna notification away (`notify.clear`).
pub fn clear_all() {
    send(Cmd::ClearAll);
}

/// Take `session`'s notifications away: you're looking at its terminal now.
pub fn clear(session: &str) {
    send(Cmd::Clear(session.to_string()));
}

pub fn open_url(url: &str) {
    crate::opener::open(url);
}

/// Play a sound file, on a thread of its own.
pub fn play(file: &str, volume: u8) {
    if volume == 0 {
        return;
    }
    let file = file.to_string();
    let _ = std::thread::Builder::new().name("sound".into()).spawn(move || play_sound(&file, volume));
}

fn send(cmd: Cmd) {
    let tx = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        if let Err(e) = std::thread::Builder::new().name("notify".into()).spawn(move || worker(rx)) {
            eprintln!("notify: no notification thread: {e}");
        }
        tx
    });
    let _ = tx.send(cmd);
}

/// The notification service, and what midna has shown on it.
struct Service {
    bus: Connection,
    /// It reads markup in a body, so a terminal's text has to be escaped.
    markup: bool,
    shown: Shelf,
}

fn worker(rx: mpsc::Receiver<Cmd>) {
    let mut service: Option<Service> = None;
    let mut said = false;
    for cmd in rx {
        // Nothing to take away when nothing was shown.
        if service.is_none() && matches!(cmd, Cmd::Withdraw(_) | Cmd::Clear(_) | Cmd::ClearAll) {
            continue;
        }
        let done = match &mut service {
            Some(s) => run(s, &cmd),
            None => Err(zbus::Error::Failure("not connected".into())),
        };
        // Not connected yet, or the bus or the service went away: connect (again), once.
        let done = done.or_else(|_| {
            let s = service.insert(Service::connect()?);
            run(s, &cmd)
        });
        STATUS.store(if done.is_ok() { 2 } else { 1 }, Ordering::Relaxed);
        match done {
            Ok(()) => said = false,
            Err(e) => {
                service = None;
                if !std::mem::replace(&mut said, true) {
                    eprintln!("notify: no desktop notifications: {e}");
                }
                // Its sound still plays.
                if let Cmd::Post(Note { play: Some((file, volume)), .. }) = cmd {
                    play(&file, volume);
                }
            }
        }
    }
}

fn run(s: &Service, cmd: &Cmd) -> zbus::Result<()> {
    match cmd {
        Cmd::Refresh => s.capabilities().map(drop),
        Cmd::Post(note) => s.show(note),
        Cmd::Withdraw(id) => s.close(|a| a.id.as_deref() == Some(id)),
        Cmd::Clear(session) => s.close(|a| a.session == *session),
        Cmd::ClearAll => s.close(|_| true),
    }
}

impl Service {
    fn connect() -> zbus::Result<Service> {
        Service::on(Builder::session()?.method_timeout(TIMEOUT).build()?, report)
    }

    /// The service at the other end of `bus`; `heard` gets what the human does.
    fn on(bus: Connection, heard: impl Fn(&About, Response) + Send + 'static) -> zbus::Result<Service> {
        let mut s = Service { bus, markup: true, shown: Shelf::default() };
        s.markup = s.capabilities()?.iter().any(|c| c == "body-markup");
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(NOTIFICATIONS)?.path(NOTIFICATIONS_PATH)?.build();
        let signals = MessageIterator::for_match_rule(rule, &s.bus, Some(KEEP))?;
        let shown = s.shown.clone();
        // Ends with the connection.
        let spawned = std::thread::Builder::new().name("notify-clicks".into()).spawn(move || {
            for m in signals.flatten() {
                if let Some((about, response)) = heard_in(&m, &shown) {
                    heard(&about, response);
                }
            }
        });
        if let Err(e) = spawned {
            eprintln!("notify: clicks on notifications won't arrive: {e}");
        }
        Ok(s)
    }

    fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(&self, method: &str, body: &B) -> zbus::Result<Message> {
        self.bus.call_method(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), method, body)
    }

    fn capabilities(&self) -> zbus::Result<Vec<String>> {
        self.call("GetCapabilities", &())?.body().deserialize()
    }

    fn show(&self, note: &Note) -> zbus::Result<()> {
        // Held until the number is in it, so a click can't come before that.
        let mut shown = self.shown.lock().unwrap();
        let replaces = note.about.id.as_ref().and_then(|id| shown.iter().find(|s| s.about.id.as_ref() == Some(id))).map_or(0, |s| s.number);
        let mut hints: HashMap<&str, Value<'_>> = HashMap::from([("desktop-entry", Value::from(DESKTOP_ENTRY))]);
        if note.desktop_sound {
            hints.insert("sound-name", Value::from("message-new-instant"));
        } else {
            hints.insert("suppress-sound", Value::from(true));
        }
        if let Some(image) = &note.image {
            hints.insert("image-path", Value::from(file_uri(image)));
        }
        let body = if self.markup { escape(&note.body) } else { note.body.clone() };
        // -1: as long as the desktop likes. 0: until it's dismissed.
        let expires = if note.stays { 0i32 } else { -1 };
        let reply = self.call("Notify", &("Midna", replaces, "", note.summary.as_str(), body, actions(&note.actions), hints, expires))?;
        let number: u32 = reply.body().deserialize()?;
        shown.retain(|s| s.number != number && s.number != replaces);
        shown.push(Shown { number, about: note.about.clone() });
        if shown.len() > KEEP {
            shown.remove(0);
        }
        drop(shown);
        if let Some((file, volume)) = &note.play
            && !self.quiet()
        {
            play(file, *volume);
        }
        Ok(())
    }

    /// Take the notifications about what `which` picks away.
    fn close(&self, which: impl Fn(&About) -> bool) -> zbus::Result<()> {
        let gone: Vec<Shown> = self.shown.lock().unwrap().extract_if(.., |s| which(&s.about)).collect();
        for s in gone {
            match self.call("CloseNotification", &(s.number,)) {
                // It's gone already, which some services call an error.
                Ok(_) | Err(zbus::Error::MethodError(..)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Do not disturb: KDE's service says so itself, GNOME keeps it in its settings. False when
    /// neither can say.
    fn quiet(&self) -> bool {
        let inhibited = self
            .bus
            .call_method(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(NOTIFICATIONS, "Inhibited"))
            .ok()
            .and_then(|m| m.body().deserialize::<Value<'_>>().ok().and_then(|v| bool::try_from(v).ok()));
        inhibited.unwrap_or_else(|| {
            std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")))
                && std::process::Command::new("gsettings")
                    .args(["get", "org.gnome.desktop.notifications", "show-banners"])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .is_ok_and(|o| o.stdout.starts_with(b"false"))
        })
    }
}

/// The service's list of actions: each one's key, then its label.
fn actions(labels: &[String]) -> Vec<String> {
    let mut out = vec![DEFAULT_ACTION.to_string(), "Open".to_string()];
    for l in labels {
        out.extend([format!("{ACTION_PREFIX}{l}"), l.clone()]);
    }
    out
}

/// What the human did, when signal `m` says they did something with one of `shown`.
fn heard_in(m: &Message, shown: &Shelf) -> Option<(About, Response)> {
    let header = m.header();
    let body = m.body();
    match header.member()?.as_str() {
        "ActionInvoked" => {
            let (number, key) = body.deserialize::<(u32, &str)>().ok()?;
            let mut shown = shown.lock().unwrap();
            // Taken off first: the service closes it next, which is no dismissal.
            let at = shown.iter().position(|s| s.number == number)?;
            let about = shown.remove(at).about;
            let response = match key.strip_prefix(ACTION_PREFIX) {
                Some(label) => Response { kind: ResponseKind::Action, action: Some(label.to_string()) },
                None => Response { kind: ResponseKind::Clicked, action: None },
            };
            Some((about, response))
        }
        "NotificationClosed" => {
            let (number, reason) = body.deserialize::<(u32, u32)>().ok()?;
            // Timed out: some desktops keep it in a list, where it can still be clicked.
            if reason == EXPIRED {
                return None;
            }
            let mut shown = shown.lock().unwrap();
            let at = shown.iter().position(|s| s.number == number)?;
            let about = shown.remove(at).about;
            // midna's own notifications have no dismissal to report.
            (reason == DISMISSED && about.id.is_some()).then_some((about, Response { kind: ResponseKind::Dismissed, action: None }))
        }
        _ => None,
    }
}

fn report(about: &About, response: Response) {
    if let Some(tx) = CLICKS.get() {
        // midna's own notifications have nothing to report, only a terminal to show.
        let response = about.id.is_some().then_some(response);
        let _ = tx.try_send(Clicked { session: about.session.clone(), needs_you: about.needs_you.clone(), id: about.id.clone(), open: about.open.clone(), response });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    /// A desktop's notification service, at the other end of a socket pair.
    #[derive(Default)]
    struct Desktop {
        last: u32,
        /// (replaces, body, actions) of each `Notify`, and the numbers closed.
        got: Arc<Mutex<(Vec<(u32, String, Vec<String>)>, Vec<u32>)>>,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Desktop {
        fn get_capabilities(&self) -> Vec<String> {
            vec!["actions".into(), "body".into(), "body-markup".into()]
        }

        #[allow(clippy::too_many_arguments)]
        fn notify(&mut self, _app: &str, replaces: u32, _icon: &str, _summary: &str, body: &str, actions: Vec<String>, _hints: HashMap<String, Value<'_>>, _expires: i32) -> u32 {
            self.got.lock().unwrap().0.push((replaces, body.into(), actions));
            if replaces != 0 {
                return replaces;
            }
            self.last += 1;
            self.last
        }

        fn close_notification(&self, number: u32) {
            self.got.lock().unwrap().1.push(number);
        }
    }

    fn note(session: &str, id: Option<&str>, body: &str) -> Note {
        let about = About { session: session.into(), id: id.map(Into::into), ..About::default() };
        Note { summary: "t".into(), body: body.into(), image: None, actions: vec!["Deploy".into()], stays: false, desktop_sound: false, play: None, about }
    }

    #[test]
    fn notifications_are_replaced_clicked_dismissed_and_taken_away() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let desktop = Desktop::default();
        let got = desktop.got.clone();
        let server = std::thread::spawn(move || {
            Builder::async_io_unix_stream(theirs).server(zbus::Guid::generate()).unwrap().p2p().serve_at(NOTIFICATIONS_PATH, desktop).unwrap().build().unwrap()
        });
        let bus = Builder::async_io_unix_stream(ours).p2p().method_timeout(TIMEOUT).build().unwrap();
        let server = server.join().unwrap();
        let (tx, rx) = mpsc::channel();
        let s = Service::on(bus, move |a, r| {
            let _ = tx.send((a.session.clone(), r.kind, r.action));
        })
        .unwrap();
        let signal = |name: &str, body: &dyn Fn(&Connection, &str) -> zbus::Result<()>| body(&server, name).unwrap();
        let invoke = |n: u32, key: &str| signal("ActionInvoked", &|c, m| c.emit_signal(None::<&str>, NOTIFICATIONS_PATH, NOTIFICATIONS, m, &(n, key)));
        let closed = |n: u32, why: u32| signal("NotificationClosed", &|c, m| c.emit_signal(None::<&str>, NOTIFICATIONS_PATH, NOTIFICATIONS, m, &(n, why)));
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();

        s.show(&note("a", Some("deploy"), "<b> & c")).unwrap(); // 1
        s.show(&note("a", Some("deploy"), "again")).unwrap(); // 1 again
        s.show(&note("b", None, "midna's own")).unwrap(); // 2
        s.show(&note("c", Some("x"), "")).unwrap(); // 3
        s.show(&note("d", Some("y"), "")).unwrap(); // 4
        {
            let got = got.lock().unwrap();
            assert_eq!(got.0[0], (0, "&lt;b&gt; &amp; c".into(), ["default", "Open", "action:Deploy", "Deploy"].map(String::from).to_vec()));
            assert_eq!(got.0[1].0, 1, "the same id replaces it");
        }
        // A button; the close that follows it is no dismissal.
        invoke(1, "action:Deploy");
        closed(1, DISMISSED);
        assert_eq!(next(), ("a".into(), ResponseKind::Action, Some("Deploy".into())));
        // midna's own: a click shows its terminal.
        invoke(2, DEFAULT_ACTION);
        assert_eq!(next(), ("b".into(), ResponseKind::Clicked, None));
        // One that timed out can still be clicked where the desktop lists it, or dismissed.
        closed(3, EXPIRED);
        closed(3, DISMISSED);
        assert_eq!(next(), ("c".into(), ResponseKind::Dismissed, None));
        s.close(|a| a.session == "d").unwrap();
        s.close(|_| true).unwrap();
        assert_eq!(got.lock().unwrap().1, [4]);
        assert!(rx.try_recv().is_err());
    }
}
