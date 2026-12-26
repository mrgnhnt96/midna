//! The layer a sidebar row floats in once it's dragged out of its window: design A on the
//! "Move terminals between windows" canvas (design/window-drag, `.float` and `.ghostwin`).
//!
//! The row (`sidebar::float_row`) rides under the pointer on a 200px card, raised, with a lift
//! shadow and a 1px accent ring, held where it was grabbed. While letting go would open a new
//! window, a dashed accent outline shows exactly where that window opens (`windows::new_rect`),
//! with "New window · <project>" in a pill at its bottom.
//!
//! It draws in a window of its own over the display the pointer is on: transparent, borderless,
//! above every other window, and blind to the mouse, so the drag goes on in the window it began
//! in. The window opens when the row first leaves its window and closes when the drag ends.
//! The dev preset (`MIDNA_DEBUG_ROW_DRAG=…:out`) draws the same layer in the main window
//! instead, for screenshots.
use crate::app::MainWindow;
use crate::theme::{Theme, ThemeMode};
use crate::ui::row_drag::Floating;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// The floating row's width.
pub const FLOAT_W: f32 = 200.;

/// The layer's window: the window it floats over (`DragOverlay`), and the display it covers.
#[derive(Default)]
struct Layer(Option<(WindowHandle<DragOverlay>, DisplayId)>);

impl Global for Layer {}

/// The layer's view: what floats, from the window the row was dragged out of.
pub struct DragOverlay {
    src: WeakEntity<MainWindow>,
    theme: Theme,
    /// The display's top-left corner on screen: the layer's origin.
    origin: Point<Pixels>,
    shown: Option<Floating>,
}

impl Render for DragOverlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let root = div().size_full().relative();
        let (Some(f), Some(src)) = (self.shown.as_ref(), self.src.upgrade()) else { return root };
        let m = src.read(cx);
        root.text_color(t.fg).font_family(t.ui_font.clone()).text_size(px(13.)).line_height(px(13. * 1.45)).children(layer(m, f, self.origin, t, cx))
    }
}

/// The floating row and the new window's outline, placed for a layer whose top-left corner sits
/// at `origin` (the same coordinates as `f`).
fn layer(m: &MainWindow, f: &Floating, origin: Point<Pixels>, t: &Theme, cx: &App) -> Vec<AnyElement> {
    let mut out = vec![];
    if let Some(g) = f.ghost {
        out.push(ghost(t, Bounds::new(g.origin - origin, g.size), &project_of(m, &f.id)).into_any_element());
    }
    if let Some(s) = m.sessions.iter().find(|s| s.id == f.id) {
        let at = f.at - origin;
        out.push(float(t, crate::ui::sidebar::float_row(m, s, t, cx)).absolute().left(at.x).top(at.y).into_any_element());
    }
    out
}

/// The row's project, for the outline's pill.
fn project_of(m: &MainWindow, id: &str) -> Option<String> {
    let s = m.sessions.iter().find(|s| s.id == id)?;
    let p = s.project_id.as_deref()?;
    m.projects.iter().find(|x| x.id == p).map(|p| p.name.clone())
}

/// The floating card (design `.float`): 200px, raised, a lift shadow and a 1px accent ring.
fn float(t: &Theme, row: Div) -> Div {
    let a = if t.mode == ThemeMode::Dark { (0.5, 0.4) } else { (0.18, 0.12) };
    div()
        .w(px(FLOAT_W))
        .rounded(px(6.))
        .bg(t.raised)
        .shadow(vec![
            BoxShadow { color: hsla(0., 0., 0., a.0), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.), inset: false },
            BoxShadow { color: hsla(0., 0., 0., a.1), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
            BoxShadow { color: t.accent, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false },
        ])
        .child(row)
}

/// Where a new window opens (design `.ghostwin`): a dashed 2px accent outline over an 8% accent
/// fill, rounded 10px, with "New window · <project>" in an accent pill at its bottom centre.
fn ghost(t: &Theme, b: Bounds<Pixels>, project: &Option<String>) -> Div {
    let label = match project {
        Some(p) => format!("New window · {p}"),
        None => "New window".to_string(),
    };
    div()
        .absolute()
        .left(b.origin.x)
        .top(b.origin.y)
        .w(b.size.width)
        .h(b.size.height)
        .rounded(px(10.))
        .border_2()
        .border_dashed()
        .border_color(t.accent)
        .bg(t.accent.opacity(0.08))
        .flex()
        .flex_col()
        .justify_end()
        .items_center()
        .pb(px(14.))
        .child(
            div()
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .bg(t.accent)
                .text_color(t.accent_fg)
                .text_size(px(12.))
                .line_height(px(12. * 1.45))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(label),
        )
}

/// The layer drawn in the main window: for the dev preset (Slate shoots only that window), and
/// where no window can float over the others (`badge::can_float`). There the row shows while it's
/// over this window, without the outline, which would lie outside it.
pub fn in_window(m: &MainWindow, t: &Theme, cx: &App) -> Option<AnyElement> {
    let mut f = m.row_drag.floating(cx)?;
    let origin = if m.row_drag.forced() {
        point(px(0.), px(0.))
    } else if super::badge::can_float(cx) {
        return None;
    } else {
        f.ghost = None;
        m.row_drag.origin()?
    };
    Some(div().absolute().inset_0().children(layer(m, &f, origin, t, cx)).into_any_element())
}

/// Shows what floats now, over the display under the pointer: opens the layer's window when the
/// row first leaves its window, moves it with the pointer from display to display, and closes
/// it once nothing floats.
pub fn sync(m: &MainWindow, cx: &mut Context<MainWindow>) {
    // Hidden runs (Slate) show nothing outside the main window; the dev preset draws in it.
    let shown = m.row_drag.floating(cx).filter(|_| !m.row_drag.forced() && !crate::hidden::enabled() && super::badge::can_float(cx));
    let theme = m.row_drag.theme().cloned();
    let src = cx.weak_entity();
    cx.defer(move |cx| show(shown, theme, src, cx));
}

fn show(shown: Option<Floating>, theme: Option<Theme>, src: WeakEntity<MainWindow>, cx: &mut App) {
    let current = cx.try_global::<Layer>().and_then(|l| l.0);
    let display = shown.as_ref().and_then(|f| {
        cx.displays().into_iter().find(|d| d.bounds().contains(&f.pointer)).or_else(|| cx.primary_display())
    });
    let (Some(f), Some(d), Some(theme)) = (shown, display, theme) else {
        return close(cx);
    };
    if let Some((h, _)) = current.filter(|(_, id)| *id == d.id()) {
        let ok = h.update(cx, |v, _, cx| {
            v.shown = Some(f.clone());
            cx.notify();
        });
        if ok.is_ok() {
            return;
        }
    }
    close(cx);
    let bounds = d.bounds();
    let opts = WindowOptions {
        // Relative to the display it's on.
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), bounds.size))),
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        is_movable: false,
        display_id: Some(d.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        // It never takes focus; unfocused windows are otherwise drawn at a reduced rate.
        inactive_frame_interval: None,
        ..Default::default()
    };
    let h = cx.open_window(opts, |window, cx| {
        #[cfg(not(target_os = "macos"))]
        super::badge::pass_clicks(window);
        #[cfg(target_os = "macos")]
        if let Some(ns) = super::twilight::ns_window(window) {
            // GPUI makes it a titled panel; a titled window draws a rim along its top.
            ns.setStyleMask(objc2_app_kit::NSWindowStyleMask::Borderless | objc2_app_kit::NSWindowStyleMask::NonactivatingPanel);
            ns.setHasShadow(false);
            ns.setIgnoresMouseEvents(true);
        }
        cx.new(|_| DragOverlay { src, theme, origin: bounds.origin, shown: Some(f) })
    });
    cx.set_global(Layer(h.ok().map(|h| (h, d.id()))));
}

fn close(cx: &mut App) {
    let Some((h, _)) = cx.try_global::<Layer>().and_then(|l| l.0) else { return };
    cx.set_global(Layer(None));
    let _ = h.update(cx, |_, window, _| window.remove_window());
}

/// Whether `window` is the drag's layer (it doesn't keep midna running, or count as a window).
pub fn is_layer(window: AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<Layer>().and_then(|l| l.0).is_some_and(|(h, _)| h.window_id() == window.window_id())
}
