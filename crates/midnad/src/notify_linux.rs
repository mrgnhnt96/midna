//! Linux: desktop notifications midnad shows itself (no app connected), through the desktop's
//! notification service (`org.freedesktop.Notifications` on the session bus), and playing sound
//! files.
//!
//! One thread sends them in order over one connection, so a newer notification for the same thing
//! replaces the older. Clicking one does nothing: there's no app to open yet. The sound is
//! midnad's own, at the setting's volume, so the desktop is asked not to add one.
//!
//! With no session bus or no notification service (a server, a bare window manager) nothing is
//! shown: the log says so once, and the sound still plays if it can.
use midna_proto::freedesktop::{DESKTOP_ENTRY, NOTIFICATIONS, NOTIFICATIONS_PATH, escape, file_uri, play_sound, run_player};
use midna_proto::notify::Posted;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{OnceLock, mpsc};
use std::time::Duration;
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::Value;

const TIMEOUT: Duration = Duration::from_secs(5);
/// How many shown notifications are remembered, to be replaced by a newer one.
const REMEMBERED: usize = 200;

struct Note {
    /// What a newer one replaces it by.
    id: Option<String>,
    summary: String,
    body: String,
    image: Option<String>,
    /// Stays until it's dismissed (a terminal needs the human).
    stays: bool,
}

/// Show `p`, and play its sound.
pub fn show(home: &Path, p: &Posted, session: Option<&str>) {
    let note = Note {
        id: p.id.clone().or_else(|| session.map(|s| format!("{}:{s}", p.category))),
        summary: p.title.clone(),
        body: midna_proto::notify::plain_body(&p.body),
        image: p.image.clone(),
        stays: p.stay_secs == Some(0),
    };
    static SHOWER: OnceLock<mpsc::Sender<Note>> = OnceLock::new();
    let tx = SHOWER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Note>();
        let _ = std::thread::Builder::new().name("notify".into()).spawn(move || shower(rx));
        tx
    });
    let _ = tx.send(note);
    if let Some(file) = &p.sound_file {
        play(home, file, p.volume.unwrap_or(100));
    }
}

fn shower(rx: mpsc::Receiver<Note>) {
    let mut bus: Option<Connection> = None;
    let mut shown: Vec<(String, u32)> = vec![];
    let mut complained = false;
    for note in rx {
        // A connection kept from before may be dead (the desktop signed out and in): try afresh.
        let sent = match bus.take().map(|b| (send(&b, &note, &shown), b)) {
            Some((Ok(n), b)) => Ok((n, b)),
            _ => connect().and_then(|b| send(&b, &note, &shown).map(|n| (n, b))),
        };
        match sent {
            Ok((n, b)) => {
                bus = Some(b);
                complained = false;
                if let Some(id) = note.id {
                    shown.retain(|(i, _)| *i != id);
                    shown.push((id, n));
                    if shown.len() > REMEMBERED {
                        shown.remove(0);
                    }
                }
            }
            Err(e) if !complained => {
                eprintln!("midnad: could not show a notification: {e}");
                complained = true;
            }
            Err(_) => {}
        }
    }
}

fn connect() -> zbus::Result<Connection> {
    Builder::session()?.method_timeout(TIMEOUT).build()
}

fn send(bus: &Connection, note: &Note, shown: &[(String, u32)]) -> zbus::Result<u32> {
    let replaces = note.id.as_ref().and_then(|id| shown.iter().find(|(i, _)| i == id)).map_or(0, |(_, n)| *n);
    let mut hints: HashMap<&str, Value<'_>> = HashMap::from([("suppress-sound", Value::from(true)), ("desktop-entry", Value::from(DESKTOP_ENTRY))]);
    if let Some(image) = &note.image {
        hints.insert("image-path", Value::from(file_uri(image)));
    }
    // -1: as long as the desktop likes. 0: until it's dismissed.
    let expires = if note.stays { 0i32 } else { -1 };
    let actions: &[&str] = &[];
    let reply = bus.call_method(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), "Notify", &("Midna", replaces, "", note.summary.as_str(), escape(&note.body), actions, hints, expires))?;
    reply.body().deserialize()
}

/// Play a sound file at `volume` (1–100) with the first player there is: PipeWire's, then
/// PulseAudio's, then ALSA's (WAV only, with the volume put into the file).
pub fn play(home: &Path, file: &str, volume: u8) {
    let (home, file) = (home.to_path_buf(), file.to_string());
    let _ = std::thread::Builder::new().name("notify-sound".into()).spawn(move || {
        if play_sound(&file, volume) {
            return;
        }
        if let Some(wav) = crate::notify_media::rendered(&home, &file, volume) {
            run_player("aplay", &["-q", &wav.to_string_lossy()]);
        }
    });
}
