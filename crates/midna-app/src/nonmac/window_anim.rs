//! A main window opening and closing off macOS: Windows animates its own windows, so midna adds
//! nothing. Same API as `src/ui/window_anim.rs`.
use gpui_kit::Window;
use std::time::Duration;

/// Unused: [`close`] never animates.
pub const CLOSE_AFTER: Duration = Duration::ZERO;

pub fn open(_window: &mut Window) {}

/// Not animated: the window goes at once.
pub fn close(_window: &Window) -> bool {
    false
}
