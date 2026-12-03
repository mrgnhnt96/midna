//! Dragging a project by its heading to a new place in the sidebar (design/project-drag, concept
//! C). While a project is held, every project folds to its heading so the whole order fits; the
//! held heading lifts and follows the pointer, the others glide apart to open its place, and at
//! either end of the list it holds the furthest place rather than snapping back (LESSONS L6).
//! Pinned projects always sit above the rest: a dashed line marks where they end, and dropping a
//! project above it pins it, below it unpins it. Esc puts it back. The project menu's Move items
//! do the same without dragging.
use super::caps_label;
use crate::app::{MainWindow, refresh};
use crate::icons::Icon;
use crate::theme::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

/// What a project heading's drag carries: the project's id.
pub struct DraggedProject(pub String);

/// A folded heading's height while a project is held, and the room each takes (the gap leaves
/// the pinned line's label clear of the headings either side).
pub const H: f32 = 30.;
pub const SLOT: f32 = 38.;
/// How quickly the other headings glide to their places (ms; about 160ms to settle).
const GLIDE_TAU: f32 = 45.;
/// Held this close to the list's top or bottom edge, the list scrolls that way.
const EDGE: f32 = 36.;

pub struct ProjectDrag {
    pub id: String,
    /// The projects shown when the drag began, in sidebar order, and whether each is pinned.
    pub ids: Vec<String>,
    pub pinned: Vec<bool>,
    pub from: usize,
    /// The pointer's y (window) at the start and now; the list's scroll at the start.
    y0: f32,
    pub y: f32,
    scroll0: f32,
    /// Each heading's drawn offset as it glides, and when they last moved.
    glide: RefCell<(HashMap<String, f32>, Instant)>,
}

/// Where the held project is drawn (`dy` from its own place), the place it would take (its
/// index once dropped), and whether that pins or unpins it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub dy: f32,
    pub to: usize,
    pub pin: Option<bool>,
}

fn scrolled(m: &MainWindow) -> f32 {
    -f32::from(m.sidebar_scroll.offset().y)
}

/// The projects the sidebar shows, in order, with whether each is pinned.
fn shown(m: &MainWindow) -> Vec<(String, bool)> {
    m.groups().iter().filter_map(|g| g.project).map(|p| (p.id.clone(), p.pinned)).collect()
}

/// The held heading's place for a pointer `dy` (content px, scroll included) from where it was
/// picked up. Past either end it stops, with a little give, so the limit is felt. The edge leading
/// the move decides the place: going up, its top passes a heading's middle; going down, its bottom.
pub fn layout(pinned: &[bool], from: usize, raw: f32) -> Layout {
    let n = pinned.len();
    let (lo, hi) = (-(from as f32) * SLOT, (n.saturating_sub(1) - from) as f32 * SLOT);
    let dy = if raw < lo {
        lo - ((lo - raw) * 0.05).min(3.)
    } else if raw > hi {
        hi + ((raw - hi) * 0.1).min(6.)
    } else {
        raw
    };
    let top = from as f32 * SLOT + dy;
    let mut to = 0;
    for j in (0..n).filter(|j| *j != from) {
        let mid = j as f32 * SLOT + H / 2.;
        if (j < from && top >= mid) || (j > from && top + H > mid) {
            to += 1;
        }
    }
    // Landing among the pinned ones pins it; landing past the first unpinned one unpins it.
    let others = pinned.iter().enumerate().filter(|(j, p)| **p && *j != from).count();
    let pin = match pinned[from] {
        false if to < others => Some(true),
        true if to > others => Some(false),
        _ => None,
    };
    Layout { dy, to, pin }
}

impl ProjectDrag {
    pub fn layout(&self, m: &MainWindow) -> Layout {
        layout(&self.pinned, self.from, self.y - self.y0 + scrolled(m) - self.scroll0)
    }
}

/// A move of a held project heading: the first one picks it up.
pub fn moved(m: &mut MainWindow, id: &str, y: Pixels, cx: &mut Context<MainWindow>) {
    let y = f32::from(y);
    if m.project_drag.as_ref().is_none_or(|d| d.id != id) {
        let list = shown(m);
        let Some(from) = list.iter().position(|(p, _)| p == id) else { return };
        m.menu = crate::app::Menu::None;
        m.project_drag = Some(ProjectDrag {
            id: id.to_string(),
            ids: list.iter().map(|(p, _)| p.clone()).collect(),
            pinned: list.iter().map(|(_, p)| *p).collect(),
            from,
            y0: y,
            y,
            scroll0: scrolled(m),
            glide: RefCell::new((HashMap::new(), Instant::now())),
        });
    }
    if let Some(d) = m.project_drag.as_mut() {
        d.y = y;
    }
    cx.notify();
}

/// Let go: the project takes its new place (pinned or unpinned on the way).
pub fn end(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let Some(d) = m.project_drag.take() else { return };
    let l = d.layout(m);
    if l.to != d.from || l.pin.is_some() {
        let mut order = d.ids.clone();
        let id = order.remove(d.from);
        order.insert(l.to, id.clone());
        apply(m, order, &id, l.pin, cx);
    }
    cx.notify();
}

/// Esc while a project is held puts it back.
pub fn escape(m: &mut MainWindow, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<MainWindow>) -> bool {
    if ev.keystroke.key != "escape" || m.project_drag.is_none() {
        return false;
    }
    m.project_drag = None;
    cx.stop_active_drag(window);
    cx.notify();
    true
}

/// Puts the shown projects in `order` (and pins or unpins `id`), pinned ones first. The sidebar
/// changes now; the daemon is told after.
pub fn apply(m: &mut MainWindow, order: Vec<String>, id: &str, pin: Option<bool>, cx: &mut Context<MainWindow>) {
    if let (Some(v), Some(p)) = (pin, m.projects.iter_mut().find(|p| p.id == id)) {
        p.pinned = v;
    }
    let pinned = |pid: &String| m.projects.iter().any(|p| &p.id == pid && p.pinned);
    let (mut ids, rest): (Vec<String>, Vec<String>) = order.into_iter().partition(|p| pinned(p));
    ids.extend(rest);
    // As the daemon does: the listed projects take the places they held, in this order.
    m.projects.sort_by_key(|p| p.order);
    let places: Vec<usize> = m.projects.iter().enumerate().filter(|(_, p)| ids.contains(&p.id)).map(|(i, _)| i).collect();
    let mut moved = m.projects.clone();
    for (slot, pid) in places.iter().zip(&ids) {
        if let Some(p) = m.projects.iter().find(|p| &p.id == pid) {
            moved[*slot] = p.clone();
        }
    }
    for (n, p) in moved.iter_mut().enumerate() {
        p.order = n as u32;
    }
    moved.sort_by_key(|p| (!p.pinned, p.order));
    m.projects = moved;
    let reorder = move |m: &mut MainWindow, cx: &mut Context<MainWindow>| {
        m.rpc("project.reorder", serde_json::json!({ "ids": ids }), cx, |m, _, _, cx| m.request_refresh(refresh::PROJECTS, cx));
    };
    match pin {
        Some(v) => {
            let name = m.projects.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
            m.toast(format!("{} {name}", if v { "Pinned" } else { "Unpinned" }), cx);
            m.rpc("project.update", serde_json::json!({ "id": id, "pinned": v }), cx, move |m, _, _, cx| reorder(m, cx));
        }
        None => reorder(m, cx),
    }
    cx.notify();
}

/// The project menu's moves, within the project's own run (pinned or not).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Up,
    Down,
    Top,
    Bottom,
}

/// Where `id` would go for `mv`, among `list` (id, pinned); None when it's already there.
pub fn target(list: &[(String, bool)], id: &str, mv: Move) -> Option<usize> {
    let i = list.iter().position(|(p, _)| p == id)?;
    let pinned = list[i].1;
    let lo = list.iter().position(|(_, p)| *p == pinned)?;
    let hi = list.iter().rposition(|(_, p)| *p == pinned)?;
    let to = match mv {
        Move::Up => i.checked_sub(1).filter(|j| *j >= lo)?,
        Move::Down => Some(i + 1).filter(|j| *j <= hi)?,
        Move::Top => lo,
        Move::Bottom => hi,
    };
    (to != i).then_some(to)
}

/// Which moves `id` can make (for its menu).
pub fn moves(m: &MainWindow, id: &str) -> Vec<Move> {
    let list = shown(m);
    [Move::Up, Move::Down, Move::Top, Move::Bottom].into_iter().filter(|mv| target(&list, id, *mv).is_some()).collect()
}

pub fn move_project(m: &mut MainWindow, id: &str, mv: Move, cx: &mut Context<MainWindow>) {
    let list = shown(m);
    let Some(to) = target(&list, id, mv) else { return };
    let mut order: Vec<String> = list.into_iter().map(|(p, _)| p).collect();
    let from = order.iter().position(|p| p == id).unwrap_or_default();
    let p = order.remove(from);
    order.insert(to, p);
    apply(m, order, id, None, cx);
}

/// While a project is held: every project as its folded heading, the held one lifted over them.
/// `gap`: the room under the list of headings.
pub fn deck(m: &MainWindow, t: &Theme, gap: f32, window: &mut Window) -> Option<AnyElement> {
    let d = m.project_drag.as_ref()?;
    let l = d.layout(m);
    let n = d.ids.len();
    // Held near the list's top or bottom edge: scroll that way.
    let list = m.sidebar_scroll.bounds();
    let v = if d.y < f32::from(list.top()) + EDGE {
        -((f32::from(list.top()) + EDGE - d.y) / 4.).min(14.)
    } else if d.y > f32::from(list.bottom()) - EDGE {
        ((d.y - f32::from(list.bottom()) + EDGE) / 4.).min(14.)
    } else {
        0.
    };
    if v != 0. {
        let max = f32::from(m.sidebar_scroll.max_offset().y);
        let at = (scrolled(m) + v).clamp(0., max.max(0.));
        if at != scrolled(m) {
            m.sidebar_scroll.set_offset(point(px(0.), px(-at)));
            window.request_animation_frame();
        }
    }
    let groups = m.groups();
    let info = |id: &str| {
        let g = groups.iter().find(|g| g.project.is_some_and(|p| p.id == id));
        let name = g.map(|g| g.name.clone()).unwrap_or_default();
        (name, g.map_or(0, |g| g.sessions.len()), m.needs_in_project(Some(id)))
    };
    // The others glide toward their places; the held one follows the pointer exactly.
    let mut glide = d.glide.borrow_mut();
    let (offs, last) = &mut *glide;
    let k = 1. - (-(last.elapsed().as_secs_f32() * 1000.) / GLIDE_TAU).exp();
    *last = Instant::now();
    let mut moving = false;
    let mut step = |key: &str, want: f32| -> f32 {
        let o = offs.entry(key.to_string()).or_insert(want);
        *o += (want - *o) * k;
        if (want - *o).abs() > 0.5 {
            moving = true;
        } else {
            *o = want;
        }
        *o
    };
    let dark = t.mode == ThemeMode::Dark;
    let heading = |j: usize, off: f32, held: bool| -> Div {
        let (name, count, needs) = info(&d.ids[j]);
        div()
            .absolute()
            .left(px(6.))
            .right(px(6.))
            .top(px(j as f32 * SLOT + off))
            .h(px(H))
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(4.))
            .pr(px(10.))
            .rounded(px(8.))
            .child(Icon::Chevron.el(10., t.dim).with_transformation(Transformation::rotate(radians(-std::f32::consts::FRAC_PI_2))))
            .child(caps_label(t, &name).min_w_0().truncate().when(held, |d| d.text_color(t.fg)))
            .when(d.pinned[j], |d| d.child(Icon::PushPin.el(11., t.dim)))
            .when_some(l.pin.filter(|_| held), |d, v| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .rounded(px(9.))
                        .bg(t.accent_soft)
                        .text_color(t.accent)
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if v { "Pin" } else { "Unpin" }),
                )
            })
            .child(div().flex_1())
            .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.dim).child(count.to_string()))
            .when(needs > 0, |d| {
                d.child(
                    div()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(5.))
                        .rounded(px(9.))
                        .bg(t.need)
                        .text_color(t.badge_fg)
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(needs.to_string()),
                )
            })
            .when(held, |d| {
                d.bg(t.raised)
                    .border_1()
                    .border_color(if l.pin.is_some() { t.accent } else if dark { t.dim } else { t.line })
                    .shadow(vec![BoxShadow { color: hsla(0., 0., 0., if dark { 0.5 } else { 0.18 }), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.), inset: false }])
            })
    };
    let mut deck = div().relative().flex_none().h(px(n as f32 * SLOT)).mb(px(gap));
    for j in (0..n).filter(|j| *j != d.from) {
        let want = if j > d.from && j <= l.to { -SLOT } else if j < d.from && j >= l.to { SLOT } else { 0. };
        let off = step(&d.ids[j], want);
        deck = deck.child(heading(j, off, false));
    }
    // Where the pinned ones will end once it's dropped.
    let after = d.pinned.iter().filter(|p| **p).count() + usize::from(l.pin == Some(true)) - usize::from(l.pin == Some(false));
    if after > 0 && after < n {
        let y = step("@line", after as f32 * SLOT - (SLOT - H) / 2.);
        deck = deck
            .child(div().absolute().left(px(10.)).right(px(10.)).top(px(y)).h(px(0.)).border_t_1().border_dashed().border_color(t.dim))
            .child(
                div()
                    .absolute()
                    .right(px(10.))
                    .top(px(y - 5.))
                    .pl(px(6.))
                    .bg(t.panel)
                    .text_size(px(9.))
                    .line_height(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.dim)
                    .child("PINNED"),
            );
    }
    deck = deck.child(heading(d.from, l.dy, true));
    if moving {
        window.request_animation_frame();
    }
    Some(deck.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Move, SLOT, layout, target};

    // midna*, dotfiles*, taskboard*, zonai, drops-app, api-gateway
    const P: [bool; 6] = [true, true, true, false, false, false];

    #[test]
    fn a_heading_takes_the_place_its_leading_edge_reaches() {
        assert_eq!(layout(&P, 4, 0.).to, 4);
        // Up: its top passes zonai's middle (SLOT - H/2 = 23px up).
        assert_eq!(layout(&P, 4, -22.).to, 4);
        assert_eq!(layout(&P, 4, -24.).to, 3);
        // Down: its bottom passes api-gateway's middle.
        assert_eq!(layout(&P, 4, 22.).to, 4);
        assert_eq!(layout(&P, 4, 24.).to, 5);
    }

    #[test]
    fn past_the_ends_it_holds_the_furthest_place() {
        let l = layout(&P, 4, -5000.);
        assert_eq!(l.to, 0);
        assert!(l.dy >= -4. * SLOT - 3. && l.dy < -4. * SLOT, "a little give: {}", l.dy);
        let l = layout(&P, 1, 5000.);
        assert_eq!(l.to, 5);
        assert!(l.dy <= 4. * SLOT + 6., "{}", l.dy);
    }

    #[test]
    fn crossing_the_pinned_line_pins_or_unpins() {
        // drops-app up among the pinned: pins.
        assert_eq!(layout(&P, 4, -2. * SLOT).pin, Some(true));
        // Just below the last pinned: stays unpinned.
        assert_eq!(layout(&P, 4, -1. * SLOT).pin, None);
        // midna down to the last pinned place: still pinned; past zonai: unpinned.
        assert_eq!(layout(&P, 0, 2. * SLOT).pin, None);
        assert_eq!(layout(&P, 0, 3. * SLOT).pin, Some(false));
    }

    #[test]
    fn menu_moves_stay_in_their_run() {
        let list: Vec<(String, bool)> = ["midna", "dotfiles", "taskboard", "zonai", "drops-app"].iter().zip(P).map(|(n, p)| (n.to_string(), p)).collect();
        assert_eq!(target(&list, "taskboard", Move::Down), None);
        assert_eq!(target(&list, "zonai", Move::Up), None);
        assert_eq!(target(&list, "zonai", Move::Down), Some(4));
        assert_eq!(target(&list, "drops-app", Move::Top), Some(3));
        assert_eq!(target(&list, "dotfiles", Move::Top), Some(0));
        assert_eq!(target(&list, "midna", Move::Bottom), Some(2));
        assert_eq!(target(&list, "midna", Move::Top), None);
    }
}
