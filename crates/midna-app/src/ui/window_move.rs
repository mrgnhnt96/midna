//! Moving terminals between main windows: design A, on the "Move terminals between windows"
//! canvas (design/window-drag).
//!
//! A sidebar row dragged over another window of the same Mac lands at the place under the
//! pointer: that window lights a ring, and a slot opens among the project's rows there, under
//! the project's heading sliding in, marked "new here", when the window doesn't show it yet
//! (`windows::DropHint`, drawn by `ui::sidebar`). Pulled out the side (or held against the
//! screen's edge) it opens a new window instead (`ui::row_drag`). The row menu's "Move to New
//! Window" and "Move to window ›" make the same moves without a drag.
//!
//! The window a move leaves empty closes, while another window is open (never the last one);
//! during the drag it dims and says so (`ui::window_anim` fades it out, and scales a new one
//! in). A toast at the bottom of the receiving window's sidebar offers Undo (⌘Z while it
//! shows), which brings the terminals back, reopening their window where it was; there's no
//! Undo for a move once its toast has gone. Closing a terminal shows a toast without Undo,
//! "<name> closed", and when that left its window empty, the window closes too and the toast
//! shows in the window that comes to the front.
//!
//! As the pointer moves the slot to another place among the rows, the slot and the rows it
//! passes glide there (`Glides`), as they do in the design.
use crate::app::MainWindow;
use crate::icons::Icon;
use crate::model::Session;
use crate::theme::Theme;
use crate::windows::{DropHint, Moved};
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::wording::os;
use std::time::{Duration, Instant};

/// How long the toast stays.
const TOAST_FOR: Duration = Duration::from_secs(8);
/// The slot (and a heading sliding in) opening, and gliding to another place.
const SLIDE_MS: f32 = 160.;

/// The design's motion: `cubic-bezier(.2,.8,.2,1)`.
fn ease(t: f32) -> f32 {
    crate::ui::setup_screen::bezier(0.2, 0.8, 0.2, 1., t.clamp(0., 1.))
}

/// The drop slot and the rows it passed gliding from where they were drawn to their new places
/// (design: the rows and slot are FLIPped, `transform 160ms cubic-bezier(.2,.8,.2,1)`).
#[derive(Default)]
pub struct Glides {
    /// The place they're laid out for: the group, the slot's index among its rows.
    at: Option<(String, usize)>,
    rows: std::collections::HashMap<String, (f32, Instant)>,
    slot: Option<(f32, Instant)>,
}

fn glide_value((from, at): (f32, Instant), now: Instant) -> f32 {
    from * (1. - ease(now.saturating_duration_since(at).as_secs_f32() * 1000. / SLIDE_MS))
}

impl Glides {
    /// The slot is now at `index` among `rows` (ids with their heights) in `group`: when it
    /// was elsewhere in the same group, the rows between start where they were drawn (a slot
    /// of height `h` away) and the slot starts where it was, and all ease to their places.
    /// `still` (reduce motion) puts them there at once.
    pub fn aim(&mut self, group: Option<&str>, index: usize, rows: &[(String, f32)], h: f32, now: Instant, still: bool) {
        let was = std::mem::replace(&mut self.at, group.map(|g| (g.to_string(), index)));
        self.rows.retain(|_, g| glide_value(*g, now).abs() >= 0.01);
        self.slot = self.slot.filter(|g| glide_value(*g, now).abs() >= 0.01);
        let from = match was {
            Some((g, from)) if Some(g.as_str()) == group => from,
            _ => {
                (self.rows.clear(), self.slot = None);
                return;
            }
        };
        if from == index || still {
            return;
        }
        let (lo, hi) = (from.min(index), from.max(index).min(rows.len()));
        let down = index > from;
        let mut passed = 0.;
        for (id, rh) in rows.get(lo..hi).unwrap_or_default() {
            passed += rh;
            let now_at = self.rows.get(id).map_or(0., |g| glide_value(*g, now));
            self.rows.insert(id.clone(), (now_at + if down { h } else { -h }, now));
        }
        let now_at = self.slot.map_or(0., |g| glide_value(g, now));
        self.slot = Some((now_at + if down { -passed } else { passed }, now));
    }

    /// How far row `id` is drawn from its place.
    pub fn row(&self, id: &str, now: Instant) -> f32 {
        self.rows.get(id).map_or(0., |g| glide_value(*g, now))
    }

    /// How far the slot is drawn from its place.
    pub fn slot(&self, now: Instant) -> f32 {
        self.slot.map_or(0., |g| glide_value(g, now))
    }

    /// Still gliding.
    pub fn moving(&self, now: Instant) -> bool {
        let busy = |g: &(f32, Instant)| now.saturating_duration_since(g.1).as_secs_f32() * 1000. < SLIDE_MS;
        self.rows.values().any(busy) || self.slot.as_ref().is_some_and(busy)
    }
}

/// Where moved terminals go.
pub enum Dest {
    /// Another main window, at a place among the project's rows there (None: after them).
    Window(gpui_kit::EntityId, Option<usize>),
    /// A new main window (None: beside this one).
    New(Option<Bounds<Pixels>>),
}

/// The toast at the bottom of the sidebar after a move (`MainWindow::move_toast`).
#[derive(Clone)]
pub struct MoveToast {
    pub msg: String,
    pub at: Instant,
    /// The move Undo puts back (None: no Undo).
    pub undo: Option<u64>,
}

/// The place under `y` (window coordinates) among `mids`, the rows' middles in order: after
/// every row whose middle is above it.
fn index_at(mids: &[f32], y: f32) -> usize {
    mids.iter().filter(|m| **m < y).count()
}

/// Where a row of group `group` (a project's id, "root", or the Background group) dragged to
/// `y` (window coordinates) lands in `m`: its place among the group's rows, and whether `m`
/// adds the group (it doesn't show it yet).
pub fn place_in(m: &MainWindow, group: &str, y: f32) -> (usize, bool) {
    if group == crate::ui::sidebar::BACKGROUND {
        return (m.background_sessions().len(), false);
    }
    let Some(g) = m.groups().into_iter().find(|g| g.project.map_or("root", |p| p.id.as_str()) == group) else { return (0, true) };
    if m.collapsed.contains(group) {
        return (g.sessions.len(), false);
    }
    let laid = m.close_anim.rows.borrow();
    let mids: Vec<f32> = g.sessions.iter().filter_map(|s| laid.get(&s.id).map(|r| r.0 + r.1 / 2.)).collect();
    (index_at(&mids, y), false)
}

/// Whether moving `moving` away leaves a window that shows `shown` with nothing, while another
/// window is open: it closes then.
fn leaves_empty(shown: &[String], moving: &[String], has_other: bool) -> bool {
    has_other && !shown.is_empty() && shown.iter().all(|s| moving.contains(s))
}

/// Whether `m` closes once `ids` move out of it.
pub fn closes(m: &MainWindow, ids: &[String]) -> bool {
    let shown: Vec<String> = m.sessions.iter().filter(|s| m.shows(&s.id)).map(|s| s.id.clone()).collect();
    debug_closes() || leaves_empty(&shown, ids, m.windows.borrow().has_other(m.id))
}

/// Dev (screenshots: Slate has one window): `MIDNA_DEBUG_ROW_DRAG=…:closes` shows the window
/// as closing (it never really closes then).
fn debug_closes() -> bool {
    crate::dev::var("MIDNA_DEBUG_ROW_DRAG").is_ok_and(|v| v.ends_with(":closes"))
}

/// The rows that move with `id`: every selected row when it's one of a multi-selection.
pub fn moving(m: &MainWindow, id: &str) -> Vec<String> {
    if m.marked.len() > 1 && m.is_marked(id) { m.marked_ids() } else { vec![id.to_string()] }
}

/// Move `ids` (terminals this window shows) to `to`. They show there, the first selected; this
/// window closes when that leaves it empty and another window is open; the receiving window's
/// toast offers Undo.
pub fn send(m: &mut MainWindow, ids: Vec<String>, to: Dest, window: &mut Window, cx: &mut Context<MainWindow>) {
    let ids: Vec<String> = ids.into_iter().filter(|id| m.shows(id)).collect();
    let Some(first) = ids.first().cloned() else { return };
    let from = m.id;
    let closed = closes(m, &ids) && !debug_closes();
    let places: Vec<(String, usize)> = ids.iter().map(|id| (id.clone(), crate::ui::row_drag::group_of(m, id).and_then(|(_, rows, _)| rows.iter().position(|r| r == id)).unwrap_or(0))).collect();
    let name = m.sessions.iter().find(|s| s.id == first).map(|s| s.name.clone()).unwrap_or_default();
    let msg = match (ids.len(), closed) {
        (1, false) => format!("{name} moved here"),
        (1, true) => format!("{name} moved here; its old window closed"),
        (n, false) => format!("{n} terminals moved here"),
        (n, true) => format!("{n} terminals moved here; their old window closed"),
    };
    let (backend, from_bounds) = (m.backend.clone(), window.bounds());
    let beside = matches!(to, Dest::New(None)).then(|| beside(from_bounds, cx)).flatten();
    m.hand_off(&ids, window, cx);
    cx.defer(move |cx| {
        let (target, to_new, at) = match to {
            Dest::Window(w, at) => (Some(w), false, at),
            Dest::New(b) => (crate::windows::open(backend.clone(), b.or(beside), cx).and_then(|h| crate::windows::id_of(h, cx)), true, None),
        };
        let Some(to) = target else { return };
        if !crate::windows::give(ids.clone(), from, to, cx) {
            return;
        }
        if let Some(i) = at {
            crate::windows::update_main(to, cx, |tm, _, cx| place(tm, &ids, i, cx));
        }
        if closed {
            crate::windows::close(from, cx);
        }
        let seq = crate::windows::remember(Moved { ids, from, from_bounds, backend, places, to, to_new, seq: 0 }, cx);
        crate::windows::update_main(to, cx, |tm, _, cx| show_toast(tm, msg, Some(seq), cx));
    });
}

/// A new window beside the one at `b`, on its right (its left when there's more room there).
fn beside(b: Bounds<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
    let d = crate::windows::area_at(b.center(), cx)?;
    let left = b.left() - d.left() > d.right() - b.right();
    let pt = if left { point(b.left(), b.top() + px(60.)) } else { point(b.right(), b.top() + px(60.)) };
    Some(crate::windows::new_rect(pt, left, d))
}

/// `ids`, just arrived in `m`, go to place `index` among their project's rows (the order saves).
fn place(m: &mut MainWindow, ids: &[String], index: usize, cx: &mut Context<MainWindow>) {
    let Some((_, rows, _)) = ids.first().and_then(|id| crate::ui::row_drag::group_of(m, id)) else { return };
    let (moving, mut new): (Vec<String>, Vec<String>) = rows.into_iter().partition(|r| ids.contains(r));
    if moving.is_empty() {
        return;
    }
    let p = index.min(new.len());
    new.splice(p..p, moving);
    crate::ui::row_drag::save_order(m, &new, cx);
}

/// Terminals just closed in `m` (`ids`, by their names in `names`): a toast says so, with no
/// Undo. When that left `m` empty while another window of its Mac is open, `m` closes too and
/// the toast shows in that window, brought forward.
pub fn closed_terminals(m: &mut MainWindow, names: &[String], cx: &mut Context<MainWindow>) {
    let Some(first) = names.first() else { return };
    let (what, its) = if names.len() == 1 { (first.clone(), "its") } else { (format!("{} terminals", names.len()), "their") };
    let empty = !m.sessions.iter().any(|s| m.shows(&s.id));
    let next = crate::windows::others(m.id, cx).first().map(|w| w.0).filter(|_| empty && m.windows.borrow().mac_has_other(m.id));
    let Some(to) = next else {
        show_toast(m, format!("{what} closed"), None, cx);
        return;
    };
    let (from, msg) = (m.id, format!("{what} closed; {its} empty window closed"));
    cx.defer(move |cx| {
        crate::windows::close(from, cx);
        crate::windows::update_main(to, cx, |tm, w, cx| {
            w.activate_window();
            show_toast(tm, msg, None, cx);
        });
    });
}

fn show_toast(m: &mut MainWindow, msg: String, undo: Option<u64>, cx: &mut Context<MainWindow>) {
    m.move_toast = Some(MoveToast { msg, at: Instant::now(), undo });
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(TOAST_FOR + Duration::from_millis(100)).await;
        let _ = this.update(cx, |m, cx| {
            if m.move_toast.as_ref().is_some_and(|t| t.at.elapsed() >= TOAST_FOR) {
                m.move_toast = None;
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}

/// The toast on screen, if any.
fn live_toast(m: &MainWindow) -> Option<MoveToast> {
    m.move_toast.clone().filter(|t| t.at.elapsed() < TOAST_FOR).or_else(|| {
        // A closed terminal's toast ("… closed") has no Undo.
        let msg = crate::dev::var("MIDNA_DEBUG_MOVE_TOAST").ok()?;
        let undo = (!msg.ends_with(" closed")).then_some(0);
        Some(MoveToast { msg, at: Instant::now(), undo })
    })
}

/// ⌘Z (Ctrl+Shift+Z off macOS, as the terminal takes Ctrl+Z) while a move's toast with Undo
/// shows: the move is undone. (Elsewhere the key goes to the terminal.)
pub fn undo_key(m: &mut MainWindow, ev: &KeyDownEvent, cx: &mut Context<MainWindow>) -> bool {
    let k = &ev.keystroke;
    let mods = k.modifiers;
    let held = if cfg!(target_os = "macos") { mods.platform && !mods.shift && !mods.control } else { mods.control && mods.shift && !mods.platform };
    if k.key != "z" || !held || mods.alt {
        return false;
    }
    let Some(seq) = live_toast(m).and_then(|t| t.undo) else { return false };
    m.move_toast = None;
    cx.defer(move |cx| undo(seq, cx));
    cx.notify();
    true
}

/// Put move `seq` back: its terminals leave the window they went to (closing it again when it
/// was opened for them and is empty now) and go back to their places in the window they left,
/// reopened where it was when it closed.
fn undo(seq: u64, cx: &mut App) {
    let Some(u) = crate::windows::take_undo(seq, cx) else { return };
    let ids = u.ids.clone();
    let mut emptied = false;
    crate::windows::update_main(u.to, cx, |tm, w, cx| {
        tm.hand_off(&ids, w, cx);
        emptied = tm.sessions.iter().filter(|s| tm.shows(&s.id)).all(|s| ids.contains(&s.id));
    });
    let back = if crate::windows::is_open(u.from, cx) {
        Some(u.from)
    } else {
        let id = crate::windows::open(u.backend.clone(), Some(u.from_bounds), cx).and_then(|h| crate::windows::id_of(h, cx));
        if let Some(id) = id {
            crate::windows::reopened(u.from, id, cx);
        }
        id
    };
    let Some(back) = back else { return };
    if !crate::windows::give(ids, back, back, cx) {
        return;
    }
    let mut places = u.places.clone();
    places.sort_by_key(|p| p.1);
    crate::windows::update_main(back, cx, |m, _, cx| {
        for (id, i) in &places {
            place(m, std::slice::from_ref(id), *i, cx);
        }
        show_toast(m, "Move undone".into(), None, cx);
    });
    if u.to_new && emptied {
        crate::windows::close(u.to, cx);
    }
}

/// The toast at the bottom of the sidebar (over its list), with Undo and ⌘Z when it has one.
pub fn toast(m: &MainWindow, t: &Theme, cx: &mut Context<MainWindow>) -> Option<AnyElement> {
    let toast = live_toast(m)?;
    Some(
        div()
            .id("move-toast")
            .absolute()
            .left(px(8.))
            .bottom(px(8.))
            .w(px(m.sidebar_width - 16.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(8.))
            .gap_y(px(2.))
            .pl(px(12.))
            .pr(px(8.))
            .pt(px(8.))
            .pb(px(6.))
            .rounded(px(8.))
            .bg(t.raised)
            .border_1()
            .border_color(t.line)
            .text_size(px(12.))
            .occlude()
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.3), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.), inset: false }])
            .child(div().w_full().child(toast.msg.clone()))
            .when_some(toast.undo, |d, seq| {
                d.child(
                    div()
                        .id("move-toast-undo")
                        .h(px(24.))
                        .px(px(8.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .text_color(t.accent)
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.accent_soft))
                        .on_click(cx.listener(move |m, _, _, cx| {
                            m.move_toast = None;
                            cx.defer(move |cx| undo(seq, cx));
                            cx.notify();
                        }))
                        .child("Undo"),
                )
                .child(div().text_color(t.dim).child(os("⌘Z", "Ctrl+Shift+Z")))
            })
            .into_any_element(),
    )
}

/// A window's name: the terminal it shows (else its first), its project and how many more it
/// has ("api — zonai +2"), or "Empty window".
fn window_label(sel: Option<(&str, Option<&str>)>, n: usize) -> String {
    let Some((name, project)) = sel else { return crate::windows::EMPTY.into() };
    let mut out = name.to_string();
    if let Some(p) = project {
        out = format!("{out} — {p}");
    }
    if n > 1 {
        out = format!("{out} +{}", n - 1);
    }
    out
}

/// What `m` is named for (`window_label`), before `windows::window_name` numbers it.
pub fn base_name(m: &MainWindow) -> String {
    let shown: Vec<&Session> = m.sessions.iter().filter(|x| m.shows(&x.id)).collect();
    let sel = m.selected_session().filter(|x| m.shows(&x.id)).or(shown.first().copied());
    let pname = |x: &Session| x.project_id.as_deref().and_then(|p| m.projects.iter().find(|q| q.id == p)).map(|p| p.name.as_str());
    window_label(sel.map(|x| (x.name.as_str(), pname(x))), shown.len())
}

/// The row menu's "Move to window" items for `s`: each other window of this Mac by its name,
/// and whether `s`'s project joins its own there or adds it.
pub fn targets(m: &MainWindow, s: &Session, cx: &App) -> Vec<(gpui_kit::EntityId, String)> {
    let project = s.project_id.as_deref().and_then(|p| m.projects.iter().find(|x| x.id == p));
    crate::windows::others(m.id, cx)
        .into_iter()
        .filter_map(|(id, e)| {
            let e = e.upgrade()?;
            let o = e.read(cx);
            let mut label = crate::windows::window_name(id, cx).unwrap_or_else(|| base_name(o));
            if let Some(p) = project {
                let joins = o.sessions.iter().any(|x| o.shows(&x.id) && x.project_id.as_deref() == Some(p.id.as_str()));
                label = format!("{label}  ({} {})", if joins { "joins" } else { "adds" }, p.name);
            }
            Some((id, label))
        })
        .collect()
}

/// This window's drop hint, if a drag is over it (or the dev preset's:
/// `MIDNA_DEBUG_DROP_HINT=<project id or name, or root>:<index>[:adds]`).
pub fn hint(m: &MainWindow) -> Option<DropHint> {
    if let Some(h) = m.windows.borrow().drop_hint.clone().filter(|h| h.window == m.id) {
        return Some(h);
    }
    let v = crate::dev::var("MIDNA_DEBUG_DROP_HINT").ok()?;
    let mut parts = v.split(':');
    let g = parts.next()?.trim();
    let group = if g == "root" { "root".to_string() } else { m.projects.iter().find(|p| p.id == g || p.name == g)?.id.clone() };
    let index = parts.next().and_then(|i| i.trim().parse().ok()).unwrap_or(0);
    let adds = parts.next().is_some_and(|a| a.trim() == "adds");
    Some(DropHint { window: m.id, group, index, adds, h: 34., since: Instant::now() - Duration::from_secs(1) })
}

/// How far the slot (and a heading sliding in) has opened, 0 to 1.
pub fn opened(h: &DropHint) -> f32 {
    if crate::ui::queue::reduce_motion() {
        return 1.;
    }
    ease(h.since.elapsed().as_secs_f32() * 1000. / SLIDE_MS)
}

/// The slot a dragged row would land in, `h` tall: a soft accent with a bar on its left. Its
/// room opens to `e` (0 to 1) of that, the rows under it easing aside, and it's drawn `dy`
/// from its place while it glides to a new one.
pub fn slot(t: &Theme, h: f32, e: f32, dy: f32) -> AnyElement {
    let box_ = div().flex_none().h(px(h)).mx(px(6.)).rounded(px(7.)).bg(t.accent.opacity(0.12)).border_l_2().border_color(t.accent);
    let box_ = if dy.abs() < 0.01 { box_ } else { box_.relative().top(px(dy)) };
    if e >= 1. {
        return box_.into_any_element();
    }
    div().flex_none().h(px(h * e)).overflow_hidden().child(box_).into_any_element()
}

/// The heading of a project the window doesn't show yet, with the slot under it: in the
/// accent, marked "new here". Its room opens to `e` of its height (the rows under it easing
/// aside) while the heading fades in from 4px up (design `.hd.new`: 160ms, ease-out).
pub fn new_group(t: &Theme, name: &str, h: f32, since: Instant, gap: f32) -> AnyElement {
    let ms = if crate::ui::queue::reduce_motion() { SLIDE_MS } else { since.elapsed().as_secs_f32() * 1000. };
    let e = ease(ms / SLIDE_MS);
    // CSS `ease-out`.
    let fade = crate::ui::setup_screen::bezier(0., 0., 0.58, 1., (ms / SLIDE_MS).min(1.));
    let tag = div().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(t.accent_soft).text_color(t.accent).text_size(px(10.5)).font_weight(FontWeight::BOLD).child("new here");
    let header = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .pt(px(8.))
        .pr(px(8.))
        .pb(px(2.))
        .pl(px(10.))
        .child(Icon::Chevron.el(10., t.accent))
        .child(super::caps_label(t, name).text_color(t.accent).min_w_0().truncate())
        .child(div().flex_1())
        .child(tag)
        .opacity(fade)
        .relative()
        .top(px(-4. * (1. - fade)));
    let room = div().flex_none().flex().flex_col().pb(px(gap)).child(header).child(slot(t, h, 1., 0.));
    if e >= 1. {
        return room.into_any_element();
    }
    div().flex_none().h(px((32. + h + gap) * e)).overflow_hidden().child(room).into_any_element()
}


#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;

    fn rows() -> Vec<(String, f32)> {
        ["a", "b", "c", "d"].iter().map(|r| (r.to_string(), 30.)).collect()
    }

    #[test]
    fn the_slot_and_the_rows_it_passes_glide_to_their_new_places() {
        let (mut g, t0) = (Glides::default(), Instant::now());
        g.aim(Some("p"), 0, &rows(), 34., t0, false);
        assert!(!g.moving(t0), "a slot that just appeared opens; nothing glides");
        // Down past b and c: they start a slot lower (where they were drawn), the slot 60 up.
        g.aim(Some("p"), 2, &rows(), 34., t0, false);
        assert_eq!((g.row("a", t0), g.row("b", t0), g.row("c", t0)), (34., 34., 0.));
        assert_eq!(g.slot(t0), -60.);
        // Eased by cubic-bezier(.2,.8,.2,1): most of the way in the first half.
        let mid = t0 + Duration::from_millis(80);
        assert!(g.row("a", mid) < 34. * 0.2 && g.row("a", mid) > 0.);
        let end = t0 + Duration::from_millis(160);
        assert!(!g.moving(end) && g.row("a", end).abs() < 0.01 && g.slot(end).abs() < 0.01);
    }

    #[test]
    fn a_glide_turned_back_starts_from_where_it_is_drawn() {
        let (mut g, t0) = (Glides::default(), Instant::now());
        g.aim(Some("p"), 1, &rows(), 34., t0, false);
        g.aim(Some("p"), 2, &rows(), 34., t0, false);
        let mid = t0 + Duration::from_millis(40);
        let (b, slot) = (g.row("b", mid), g.slot(mid));
        // Back up past b again: b goes on from where it's drawn, now a slot further up.
        g.aim(Some("p"), 1, &rows(), 34., mid, false);
        assert!((g.row("b", mid) - (b - 34.)).abs() < 1e-3);
        assert!((g.slot(mid) - (slot + 30.)).abs() < 1e-3);
    }

    #[test]
    fn another_group_or_no_slot_stops_the_glides() {
        let (mut g, t0) = (Glides::default(), Instant::now());
        g.aim(Some("p"), 0, &rows(), 34., t0, false);
        g.aim(Some("p"), 3, &rows(), 34., t0, false);
        g.aim(Some("q"), 3, &rows(), 34., t0, false);
        assert!(!g.moving(t0) && g.row("a", t0) == 0. && g.slot(t0) == 0.);
        g.aim(Some("q"), 1, &rows(), 34., t0, false);
        g.aim(None, 0, &[], 0., t0, false);
        assert!(!g.moving(t0));
    }

    #[test]
    fn the_place_is_after_every_row_whose_middle_is_above() {
        let mids = [120., 160., 200.];
        assert_eq!(index_at(&mids, 100.), 0);
        assert_eq!(index_at(&mids, 121.), 1);
        assert_eq!(index_at(&mids, 199.), 2);
        assert_eq!(index_at(&mids, 500.), 3);
        assert_eq!(index_at(&[], 300.), 0);
    }

    #[test]
    fn a_window_closes_only_when_left_empty_with_another_open() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(leaves_empty(&s(&["a"]), &s(&["a"]), true));
        assert!(leaves_empty(&s(&["a", "b"]), &s(&["b", "a"]), true));
        // The last window stays.
        assert!(!leaves_empty(&s(&["a"]), &s(&["a"]), false));
        // Something stays in it.
        assert!(!leaves_empty(&s(&["a", "b"]), &s(&["a"]), true));
        assert!(!leaves_empty(&[], &s(&["a"]), true));
    }

    #[test]
    fn another_window_is_named_by_what_it_shows() {
        assert_eq!(window_label(None, 0), "Empty window");
        assert_eq!(window_label(Some(("spike", Some("midna"))), 1), "spike — midna");
        assert_eq!(window_label(Some(("api", Some("zonai"))), 4), "api — zonai +3");
        assert_eq!(window_label(Some(("zsh", None)), 2), "zsh +1");
    }
}
