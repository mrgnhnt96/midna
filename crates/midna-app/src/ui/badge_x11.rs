//! The badge's window under X11: GPUI's `PopUp`, which the window manager leaves alone
//! (`override_redirect`), so it never takes focus and midna places it. GPUI can't move, hide or
//! click through a window, so this does it from an X connection of its own; GPUI hears about it
//! from the X server. The same calls as `w32`'s, in root-window pixels, y down.
//!
//! It needs a compositor (every desktop has one): without one the transparent rectangle around
//! the badge is black. Wayland doesn't let an app place its own windows, keep one on top or
//! know where the pointer is, so there's no badge there.
use super::DOCK;
use super::{MX, MY, SIZE, WIN_H, WIN_W};
use gpui_kit::{App, Window};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask, KeyButMask, MapState, StackMode};
use x11rb::rust_connection::RustConnection;

/// An X window's id.
pub type Hwnd = u32;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_WORKAREA,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
    }
}

struct X {
    c: RustConnection,
    root: u32,
    atoms: Atoms,
    /// The selection a compositor owns while it runs (`_NET_WM_CM_S<screen>`).
    compositor: Atom,
}

impl X {
    fn connect() -> Option<X> {
        let (c, screen) = RustConnection::connect(None).ok()?;
        let root = c.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&c).ok()?.reply().ok()?;
        let compositor = c.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()).ok()?.reply().ok()?.atom;
        Some(X { c, root, atoms, compositor })
    }

    /// A list of numbers in one of the root window's properties.
    fn root_values(&self, property: Atom, kind: AtomEnum) -> Vec<u32> {
        let reply = self.c.get_property(false, self.root, property, kind, 0, 1024).ok().and_then(|r| r.reply().ok());
        reply.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    /// The window in front, as the window manager says.
    fn active(&self) -> Option<u32> {
        self.root_values(self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW).first().copied().filter(|w| *w != 0)
    }

    fn composited(&self) -> bool {
        self.c.get_selection_owner(self.compositor).ok().and_then(|r| r.reply().ok()).is_some_and(|r| r.owner != 0)
    }
}

thread_local! {
    /// The connection (the main thread's), or None when there's no X server to talk to.
    static X11: Option<X> = X::connect();
}

fn with<T>(f: impl FnOnce(&X) -> Option<T>) -> Option<T> {
    X11.with(|x| {
        let x = x.as_ref()?;
        // Nothing here asks for events; what arrives is an error about a window that's gone.
        while let Ok(Some(_)) = x.c.poll_for_event() {}
        let out = f(x);
        let _ = x.c.flush();
        out
    })
}

/// Windows can float here: placed by midna, above the others and see-through.
pub fn can_float(cx: &App) -> bool {
    cx.compositor_name() == "X11" && with(|x| Some(x.composited())).unwrap_or(false)
}

/// GPUI's window for `window`; None under Wayland.
pub fn hwnd(window: &Window) -> Option<Hwnd> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Xcb(h) = handle.as_raw() else { return None };
    Some(h.window.get())
}

/// Clicked through until the pointer is on something.
pub fn setup(h: Hwnd) {
    click_through(h, true);
}

/// Size the window to the badge's (`WIN_W` x `WIN_H` points at scale `s`).
pub fn fit(h: Hwnd, scale: f64, _cx: &mut App) {
    let size = |v: f32| (v as f64 * scale).round() as u32;
    configure(h, &ConfigureWindowAux::new().width(size(WIN_W)).height(size(WIN_H)));
}

fn configure(h: Hwnd, to: &ConfigureWindowAux) {
    with(|x| x.c.configure_window(h, to).ok().map(|c| c.ignore_error()));
}

/// Show it above everything.
pub fn show(h: Hwnd, _cx: &mut App) {
    raise(h);
    with(|x| x.c.map_window(h).ok().map(|c| c.ignore_error()));
}

/// Back above everything: a window raised since may cover it.
pub fn raise(h: Hwnd) {
    configure(h, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
}

pub fn hide(h: Hwnd, _cx: &mut App) {
    with(|x| x.c.unmap_window(h).ok().map(|c| c.ignore_error()));
}

/// Clicks go through the window (to whatever's under it), or come to it.
pub fn click_through(h: Hwnd, on: bool) {
    with(|x| {
        let done = if on {
            x.c.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, h, 0, 0, &[])
        } else {
            x.c.shape_mask(shape::SO::SET, shape::SK::INPUT, h, 0, 0, x11rb::NONE)
        };
        done.ok().map(|c| c.ignore_error())
    });
}

/// X11 has no way to keep a window out of a screen share.
pub fn let_capture(_h: Hwnd, _on: bool) {}

/// The window's top left on screen.
pub fn client_origin(h: Hwnd) -> (f64, f64) {
    with(|x| x.c.translate_coordinates(h, x.root, 0, 0).ok()?.reply().ok()).map_or((0., 0.), |r| (r.dst_x as f64, r.dst_y as f64))
}

/// Put the window's top left at `to`.
pub fn move_to(h: Hwnd, to: (f64, f64), _cx: &mut App) {
    configure(h, &ConfigureWindowAux::new().x(to.0.round() as i32).y(to.1.round() as i32));
}

pub fn cursor() -> (f64, f64) {
    with(|x| x.c.query_pointer(x.root).ok()?.reply().ok()).map_or((0., 0.), |p| (p.root_x as f64, p.root_y as f64))
}

/// The primary button is down, wherever the pointer is.
pub fn primary_down() -> bool {
    with(|x| x.c.query_pointer(x.root).ok()?.reply().ok()).is_some_and(|p| p.mask.contains(KeyButMask::BUTTON1))
}

type Area = (f64, f64, f64, f64);

/// The work area (clear of panels and docks) of the screen at `p`, or the nearest one: left,
/// top, width, height.
pub fn work_area(p: (f64, f64)) -> Option<Area> {
    with(|x| {
        let monitors = x.c.randr_get_monitors(x.root, true).ok().and_then(|r| r.reply().ok()).map(|r| r.monitors).unwrap_or_default();
        let screens = monitors.iter().map(|m| (m.x as f64, m.y as f64, m.width as f64, m.height as f64));
        let screen = at_or_nearest(screens, p).or_else(|| {
            let g = x.c.get_geometry(x.root).ok()?.reply().ok()?;
            Some((0., 0., g.width as f64, g.height as f64))
        })?;
        let desktop = x.root_values(x.atoms._NET_CURRENT_DESKTOP, AtomEnum::CARDINAL).first().copied().unwrap_or(0) as usize;
        let areas = x.root_values(x.atoms._NET_WORKAREA, AtomEnum::CARDINAL);
        let area = areas.chunks_exact(4).nth(desktop).or_else(|| areas.chunks_exact(4).next());
        Some(area.map_or(screen, |a| clear_of_panels(screen, (a[0] as i32 as f64, a[1] as i32 as f64, a[2] as f64, a[3] as f64))))
    })
}

/// The screen `p` is on, or the one nearest it.
fn at_or_nearest(screens: impl Iterator<Item = Area>, p: (f64, f64)) -> Option<Area> {
    let far = |s: &Area| {
        let past = |v: f64, from: f64, len: f64| (from - v).max(v - (from + len - 1.)).max(0.);
        past(p.0, s.0, s.2).hypot(past(p.1, s.1, s.3))
    };
    screens.min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// The part of `screen` inside the desktop's work area, which spans every screen. All of the
/// screen when they don't meet.
fn clear_of_panels(screen: Area, area: Area) -> Area {
    let (l, t) = (screen.0.max(area.0), screen.1.max(area.1));
    let (r, b) = ((screen.0 + screen.2).min(area.0 + area.2), (screen.1 + screen.3).min(area.1 + area.3));
    if r - l < SIZE as f64 || b - t < SIZE as f64 { screen } else { (l, t, r - l, b - t) }
}

/// Where the window goes (its origin, at the badge's scale `s`) for the badge docked in midna's
/// front main window (`DOCK` from its top right, at that window's scale).
pub fn dock_origin(mains: &[(Hwnd, f64)], s: f64) -> Option<(f64, f64)> {
    let (o, width, ms) = with(|x| {
        let seen = |w: u32| x.c.get_window_attributes(w).ok().and_then(|r| r.reply().ok()).is_some_and(|a| a.map_state == MapState::VIEWABLE);
        let &(m, ms) = mains.iter().find(|(m, _)| seen(*m))?;
        let o = x.c.translate_coordinates(m, x.root, 0, 0).ok()?.reply().ok()?;
        let g = x.c.get_geometry(m).ok()?.reply().ok()?;
        Some(((o.dst_x as f64, o.dst_y as f64), g.width as f64, ms))
    })?;
    let (bx, by) = (o.0 + width - DOCK.0 * ms - SIZE as f64 * s, o.1 + DOCK.1 * ms);
    Some((bx - MX as f64 * s, by - MY as f64 * s))
}

/// One of midna's main windows is in front (`Some(true)`), or another app or another of its
/// windows is (`Some(false)`); `None` when the badge is (it never should be).
pub fn here(badge: Hwnd, mains: &[(Hwnd, f64)]) -> Option<bool> {
    let front = with(X::active);
    if front == Some(badge) {
        return None;
    }
    Some(front.is_some_and(|f| mains.iter().any(|(m, _)| *m == f)))
}

/// A midna is the app in front: one of this one's windows (not the badge), or another build's
/// (either one's badge stays out of the way while you're in a midna). Every midna window's class
/// is its app id.
pub fn midna_in_front(badge: Hwnd) -> bool {
    with(|x| {
        let front = x.active().filter(|f| *f != badge)?;
        let class = x.c.get_property(false, front, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256).ok()?.reply().ok()?;
        Some(class.value.starts_with(midna_proto::freedesktop::DESKTOP_ENTRY.as_bytes()))
    })
    .unwrap_or(false)
}

/// The compositor stopped (some desktops turn it off for a game full screen): the badge stays
/// in, since the rectangle around it would be black.
pub fn must_stay_in() -> bool {
    with(|x| Some(!x.composited())).unwrap_or(true)
}

/// Keep `window` above the others, or stop (the window manager does it).
pub fn keep_above(window: &Window, on: bool) {
    let Some(h) = hwnd(window) else { return };
    with(|x| {
        let ask = ClientMessageEvent::new(32, h, x.atoms._NET_WM_STATE, [on as u32, x.atoms._NET_WM_STATE_ABOVE, 0, 1, 0]);
        let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        x.c.send_event(false, x.root, to, ask).ok().map(|c| c.ignore_error())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_under_a_point_or_the_nearest() {
        let two = [(0., 0., 1920., 1080.), (1920., 0., 1280., 1024.)];
        assert_eq!(at_or_nearest(two.into_iter(), (100., 100.)), Some(two[0]));
        assert_eq!(at_or_nearest(two.into_iter(), (1920., 10.)), Some(two[1]));
        assert_eq!(at_or_nearest(two.into_iter(), (3000., 1070.)), Some(two[1]));
        assert_eq!(at_or_nearest(two.into_iter(), (-50., 2000.)), Some(two[0]));
        assert_eq!(at_or_nearest([].into_iter(), (0., 0.)), None);
    }

    /// A panel along the top of the first screen, a dock down its left.
    #[test]
    fn the_work_area_is_the_screens_own_part() {
        let desktop = (64., 32., 3136., 1048.);
        assert_eq!(clear_of_panels((0., 0., 1920., 1080.), desktop), (64., 32., 1856., 1048.));
        assert_eq!(clear_of_panels((1920., 0., 1280., 1024.), desktop), (1920., 32., 1280., 992.));
        // A screen the window manager left out of it.
        assert_eq!(clear_of_panels((5000., 0., 800., 600.), desktop), (5000., 0., 800., 600.));
    }
}
