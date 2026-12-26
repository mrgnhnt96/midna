//! The title row midna draws above a window's content, where the system draws none.
//!
//! Every midna window hides the system title bar (`appears_transparent`). On macOS, AppKit
//! still draws the traffic lights and drags the window by its top. On Windows nothing does, so
//! this row stands in: GPUI hands its areas to Windows (`WindowControlArea`). The row is the
//! caption, which gives moving, double-click to maximise, Snap and the system menu. Its three
//! buttons are minimise, maximise/restore and close.
//!
//! GPUI takes the first control area under the pointer in paint order, parent before children,
//! so each button occludes the row behind it.
//!
//! On Linux the window manager draws the title bar, except on GNOME's Wayland, which leaves it
//! to the app (`Decorations::Client`). Only there is the row drawn, with the buttons and the
//! sides the desktop is set to. GPUI has no control areas on Linux, so the row moves, maximises
//! and closes the window itself, and strips along the edges resize it.
use crate::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// A press on the part of a window that stands in for its title bar: a drag moves the window,
/// and a double click does what one on a title bar does.
pub fn drag(ev: &MouseDownEvent, window: &Window) {
    if ev.click_count < 2 {
        window.start_window_move();
    } else if cfg!(target_os = "linux") {
        // GPUI's `titlebar_double_click` does nothing on Linux.
        if window.is_resizable() {
            window.zoom_window();
        }
    } else {
        window.titlebar_double_click();
    }
}

/// `content` under the title row, or as it is where the system draws the title bar.
#[cfg(target_os = "macos")]
pub fn wrap<E: IntoElement>(_t: &Theme, _window: &Window, _cx: &App, _title: impl FnOnce() -> SharedString, content: E) -> E {
    content
}

#[cfg(windows)]
pub fn wrap<E: IntoElement>(t: &Theme, window: &Window, _cx: &App, title: impl FnOnce() -> SharedString, content: E) -> Div {
    div().size_full().flex().flex_col().bg(t.bg).child(row(t, window, title())).child(div().flex_1().min_h_0().child(content))
}

#[cfg(target_os = "linux")]
pub fn wrap<E: IntoElement>(t: &Theme, window: &Window, cx: &App, title: impl FnOnce() -> SharedString, content: E) -> AnyElement {
    let Decorations::Client { tiling } = window.window_decorations() else { return content.into_any_element() };
    if window.is_fullscreen() {
        return content.into_any_element();
    }
    let free = !window.is_maximized();
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(t.bg)
        .when(free, |d| d.border_1().border_color(t.line))
        .child(row(t, window, cx, title()))
        .child(div().flex_1().min_h_0().child(content))
        .when(free && window.is_resizable(), |d| d.children(edges(tiling)))
        .into_any_element()
}

#[cfg(not(target_os = "macos"))]
const HEIGHT: f32 = 32.;

/// The row's own colour for its title and buttons: quieter while another window is in use.
#[cfg(not(target_os = "macos"))]
fn ink(t: &Theme, window: &Window) -> Hsla {
    if crate::windows::in_use(window) { t.dim } else { t.dim.opacity(0.6) }
}

#[cfg(not(target_os = "macos"))]
fn bar(t: &Theme) -> Stateful<Div> {
    div().id("caption").flex().flex_none().items_center().h(px(HEIGHT)).border_b_1().border_color(t.line).bg(t.panel)
}

#[cfg(not(target_os = "macos"))]
fn name(t: &Theme, fg: Hsla, title: SharedString) -> Div {
    div().flex_1().min_w_0().px(px(12.)).truncate().font_family(t.ui_font.clone()).text_size(px(12.)).text_color(fg).child(title)
}

/// A caption button's box and hover colours: red for close.
#[cfg(not(target_os = "macos"))]
fn button_box(t: &Theme, fg: Hsla, id: &'static str, close: bool) -> Stateful<Div> {
    let hover_bg: Hsla = if close { rgb(0xc42b1c).into() } else { t.raised };
    let hover_fg = if close { white() } else { t.fg };
    div().id(id).flex().flex_none().items_center().justify_center().w(px(46.)).h_full().occlude().text_color(fg).hover(move |s| s.bg(hover_bg).text_color(hover_fg))
}

/// The glyphs Windows' own caption buttons use (Segoe MDL2 Assets, on Windows 10 and 11).
#[cfg(windows)]
const ICONS: &str = "Segoe MDL2 Assets";

#[cfg(windows)]
fn row(t: &Theme, window: &Window, title: SharedString) -> Stateful<Div> {
    let (max_glyph, max_id) = if window.is_maximized() { ("\u{E923}", "caption-restore") } else { ("\u{E922}", "caption-max") };
    let fg = ink(t, window);
    let button = |id, glyph: &'static str, area| button_box(t, fg, id, matches!(area, WindowControlArea::Close)).window_control_area(area).font_family(ICONS).text_size(px(10.)).child(glyph);
    bar(t)
        .window_control_area(WindowControlArea::Drag)
        .child(name(t, fg, title))
        .child(button("caption-min", "\u{E921}", WindowControlArea::Min))
        .child(button(max_id, max_glyph, WindowControlArea::Max))
        .child(button("caption-close", "\u{E8BB}", WindowControlArea::Close))
}

#[cfg(target_os = "linux")]
fn row(t: &Theme, window: &Window, cx: &App, title: SharedString) -> Stateful<Div> {
    let fg = ink(t, window);
    let layout = cx.button_layout().unwrap_or_else(WindowButtonLayout::linux_default);
    let can = window.window_controls();
    let shown = |b: &WindowButton| match b {
        WindowButton::Minimize => can.minimize,
        WindowButton::Maximize => can.maximize && window.is_resizable(),
        WindowButton::Close => true,
    };
    let side = |buttons: [Option<WindowButton>; MAX_BUTTONS_PER_SIDE]| buttons.into_iter().flatten().filter(shown).map(|b| button(t, fg, window, b)).collect::<Vec<_>>();
    bar(t)
        .on_mouse_down(MouseButton::Left, |ev, window, _| drag(ev, window))
        .when(can.window_menu, |d| d.on_mouse_down(MouseButton::Right, |ev, window, _| window.show_window_menu(ev.position)))
        .children(side(layout.left))
        .child(name(t, fg, title))
        .children(side(layout.right))
}

#[cfg(target_os = "linux")]
fn button(t: &Theme, fg: Hsla, window: &Window, which: WindowButton) -> Stateful<Div> {
    use crate::icons::Icon;
    use crate::ui::a11y::Node;
    let (id, label, icon) = match which {
        WindowButton::Minimize => ("caption-min", "Minimize", Icon::WindowMin),
        WindowButton::Maximize if window.is_maximized() => ("caption-restore", "Restore", Icon::WindowRestore),
        WindowButton::Maximize => ("caption-max", "Maximize", Icon::WindowMax),
        WindowButton::Close => ("caption-close", "Close", Icon::Cross),
    };
    button_box(t, fg, id, which == WindowButton::Close).node(Role::Button, id, label).child(icon.el(14., fg)).on_click(move |_, window, cx| match which {
        WindowButton::Minimize => window.minimize_window(),
        WindowButton::Maximize => window.zoom_window(),
        WindowButton::Close => crate::windows::close_button(window, cx),
    })
}

/// How far in from a window's edge the pointer resizes it, and how far along from a corner it
/// resizes both ways.
#[cfg(target_os = "linux")]
const GRIP: f32 = 5.;
#[cfg(target_os = "linux")]
const CORNER: f32 = 12.;

/// Strips over the window's edges that resize it, less those against a screen edge or another
/// tiled window. Corners last, so they win over the edges they meet.
#[cfg(target_os = "linux")]
fn edges(tiling: Tiling) -> Vec<Stateful<Div>> {
    use ResizeEdge::*;
    let (top, bottom, left, right) = (!tiling.top, !tiling.bottom, !tiling.left, !tiling.right);
    let strip = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
        div().id(id).absolute().occlude().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        })
    };
    let (grip, corner) = (px(GRIP), px(CORNER));
    [
        top.then(|| strip("resize-top", Top, CursorStyle::ResizeUpDown).top_0().left_0().right_0().h(grip)),
        bottom.then(|| strip("resize-bottom", Bottom, CursorStyle::ResizeUpDown).bottom_0().left_0().right_0().h(grip)),
        left.then(|| strip("resize-left", Left, CursorStyle::ResizeLeftRight).left_0().top_0().bottom_0().w(grip)),
        right.then(|| strip("resize-right", Right, CursorStyle::ResizeLeftRight).right_0().top_0().bottom_0().w(grip)),
        (top && left).then(|| strip("resize-top-left", TopLeft, CursorStyle::ResizeUpLeftDownRight).top_0().left_0().w(corner).h(grip)),
        (top && right).then(|| strip("resize-top-right", TopRight, CursorStyle::ResizeUpRightDownLeft).top_0().right_0().w(corner).h(grip)),
        (bottom && left).then(|| strip("resize-bottom-left", BottomLeft, CursorStyle::ResizeUpRightDownLeft).bottom_0().left_0().size(corner)),
        (bottom && right).then(|| strip("resize-bottom-right", BottomRight, CursorStyle::ResizeUpLeftDownRight).bottom_0().right_0().size(corner)),
    ]
    .into_iter()
    .flatten()
    .collect()
}
