//! Linux: what midnad's own notifications and the app's share: text and paths as the desktop's
//! notification service takes them, and playing a sound file.
use std::process::{Command, Stdio};

/// The notification service's bus name, and its interface's.
pub const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
pub const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
/// The desktop file (`<this>.desktop`) that names midna, its windows and its notifications.
pub const DESKTOP_ENTRY: &str = crate::paths::app_id();

/// A notification's body may hold markup, so a terminal's text is escaped.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `path` as a `file://` URI.
pub fn file_uri(path: &str) -> String {
    let path: String = path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("file://{path}")
}

/// Run a player to its end: whether it's there and played.
pub fn run_player(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Play a sound file at `volume` (1–100) with PipeWire's player, else PulseAudio's, and wait for
/// it. False when neither could.
pub fn play_sound(file: &str, volume: u8) -> bool {
    let share = f32::from(volume.min(100)) / 100.;
    run_player("pw-play", &[&format!("--volume={share:.2}"), file]) || run_player("paplay", &[&format!("--volume={}", (share * 65536.) as u32), file])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_paths_are_escaped() {
        assert_eq!(escape("a <b> & c"), "a &lt;b&gt; &amp; c");
        assert_eq!(file_uri("/home/me/My pic#1.png"), "file:///home/me/My%20pic%231.png");
    }
}
