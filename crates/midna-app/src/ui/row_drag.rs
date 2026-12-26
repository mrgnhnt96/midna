//! Dragging a sidebar terminal row within its project: design A, "lift and glide", on the
//! "Drag a terminal within its project" canvas (design/tab-drag).
//!
//! Pressed, the row darkens. Moved 4px, it lifts (raised, a shadow, an outline) and follows the
//! pointer, and its neighbours glide apart (160ms) to open the gap it will land in: the row's
//! leading edge picks the place (its top going up, its bottom going down). It can't leave its
//! project: past either end it holds the furthest place, with a little give so the limit is
//! felt, and the other projects dim. Held near the list's top or bottom edge, the list scrolls.
//! Released, the order commits and the rows settle into place; Esc puts it back.
//!
//! Off the sidebar, the row floats under the pointer, over every window and the desktop, held
//! where it was grabbed (design A on the "Move terminals between windows" canvas,
//! design/window-drag; `ui::drag_overlay`). Off the window, its place in the list stays open,
//! tinted, while the drop would put it back. Over another main window of the same Mac, the row lets go of the
//! project: its gap closes and that window opens a slot at the place under the pointer
//! (`ui::window_move`). Anywhere beside the window and level with it, or against the screen's
//! left or right edge, held 250ms, a dashed outline shows where a new window opens (growing
//! away from this one on that side, `windows::new_rect`): released, the row moves there. Over
//! another Mac's window it stays: a terminal stays on its Mac. A move that leaves this window
//! empty closes it (while another is open): it dims and says so until the row is let go.
//!
//! A selected row of a multi-selection (⌘-click / ⇧-click) brings its project's other selected
//! rows: they gather under it as one block. The row menu and ⇧⌥⌘↑ / ⇧⌥⌘↓ move rows without a drag.
use crate::app::MainWindow;
use crate::theme::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How far the pointer moves before the row lifts.
const LIFT_PX: f32 = 4.;
/// Neighbours gliding apart, and rows moved from the menu or the keys.
const GLIDE_MS: f32 = 160.;
/// The rows settling into place on release.
const SETTLE_MS: f32 = 140.;
/// Esc: the row going back home.
const CANCEL_MS: f32 = 200.;
/// The dropped row's ring.
const RING_MS: f32 = 260.;
/// Within this of the list's top or bottom edge, the list scrolls under the drag.
const EDGE: f32 = 36.;
/// Beside the window, level with it, held this long: a new window.
const DWELL: Duration = Duration::from_millis(250);
/// The pointer within this of the screen's left or right edge: held there, a new window.
const PINNED: f32 = 3.;

/// A sidebar row being dragged, as GPUI's drag payload (the drag itself is `RowDrag::live`).
pub struct DraggedRow {
    pub id: String,
}

/// Where a menu item or a key moves a row within its project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Up,
    Down,
    Top,
    Bottom,
}

/// The sidebar's drag state (`MainWindow::row_drag`).
#[derive(Default)]
pub struct RowDrag {
    /// The row pressed and where (window coords), until released or lifted.
    press: Option<(String, Point<Pixels>)>,
    live: Option<Live>,
    /// Rows moving on their own: neighbours gliding apart, rows settling after a drop. For a
    /// lifted block's other rows, their gathering under the dragged one.
    glides: HashMap<String, Glide>,
    /// The dropped row's ring and since when.
    ring: Option<(String, Instant)>,
    /// Auto-scroll and the sideways dwell, while lifted.
    ticker: Option<Task<()>>,
    /// The dev preset's drag has been set up (`debug`).
    debugged: std::cell::Cell<bool>,
}

struct Glide {
    from: f32,
    to: f32,
    at: Instant,
    ms: f32,
}

impl Glide {
    fn value(&self, now: Instant) -> f32 {
        let t = if self.ms <= 0. { 1. } else { (now.saturating_duration_since(self.at).as_secs_f32() * 1000. / self.ms).min(1.) };
        self.from + (self.to - self.from) * (1. - (1. - t).powi(3))
    }

    fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at).as_secs_f32() * 1000. >= self.ms
    }
}

/// A lifted drag. Positions are in the list's content coordinates (scroll taken out), so the
/// list can scroll under a drag held near its edge.
struct Live {
    group: String,
    id: String,
    /// All the rows that move when released outside: the dragged one, or every selected one.
    out_ids: Vec<String>,
    plan: Plan,
    /// The group's top, for placing the lifted rows inside it.
    group_top: f32,
    /// In the project list (it scrolls under the drag), not the Background group.
    in_list: bool,
    press_y: f32,
    pos: Point<Pixels>,
    /// The window's size and place on screen, as of the last move.
    viewport: Size<Pixels>,
    bounds: Bounds<Pixels>,
    /// The block's move from where it started, clamped to the project.
    dy: f32,
    p: usize,
    edge: bool,
    out: bool,
    out_since: Option<Instant>,
    /// Pulled out by the left side (a new window grows to the left).
    left: bool,
    /// Where the row was grabbed, from its top-left corner, scaled to the floating row's width.
    grab: Point<Pixels>,
    /// The row floats under the pointer (`ui::drag_overlay`): off the sidebar.
    float: bool,
    /// Off the window, where a drop puts it back: its place in the list shows, tinted.
    held: bool,
    /// The dragged rows' room in the list: 1 while they'd land here, closing to 0 once they leave.
    room: Glide,
    /// The dev preset's drag (`debug`): out (true) or held out of the window (false), whatever
    /// is under the pointer.
    forced: Option<bool>,
    /// The window's theme, for the floating row drawn in a window of its own.
    theme: Theme,
    /// Another main window of the same Mac under the pointer, and the place there.
    target: Option<(EntityId, usize)>,
    /// Another Mac's window under the pointer: released there, nothing moves.
    foreign: bool,
    /// Released where it is, this window would be left empty and close.
    closes: bool,
}

/// A group's rows split into the block that moves and the rest, with where each sat when the
/// drag began. The layout a drop lands in puts the block, gathered, at a place among the rest.
#[derive(Clone, Debug)]
struct Plan {
    moving: Vec<String>,
    others: Vec<String>,
    /// Natural top and height of each row.
    geo: HashMap<String, (f32, f32)>,
    /// The group's first row's top.
    top: f32,
    /// The block's place among the rest when the drag began.
    from: usize,
}

impl Plan {
    fn h(&self, id: &str) -> f32 {
        self.geo.get(id).map_or(0., |g| g.1)
    }

    fn block_h(&self) -> f32 {
        self.moving.iter().map(|id| self.h(id)).sum()
    }

    /// Each row's top with the block gathered at place `p` among the rest.
    fn layout(&self, p: usize) -> HashMap<String, f32> {
        let (mut out, mut y) = (HashMap::new(), self.top);
        for i in 0..=self.others.len() {
            if i == p {
                for id in &self.moving {
                    out.insert(id.clone(), y);
                    y += self.h(id);
                }
            }
            if let Some(id) = self.others.get(i) {
                out.insert(id.clone(), y);
                y += self.h(id);
            }
        }
        out
    }

    /// The block's top as the drag began (gathered at `from`).
    fn block_top(&self) -> f32 {
        self.layout(self.from).get(&self.moving[0]).copied().unwrap_or(self.top)
    }

    /// `dy` held within the project: past an end it stops, with a little give. True when it's
    /// against an end.
    fn clamp(&self, dy: f32) -> (f32, bool) {
        let b0 = self.block_top();
        let end = self.top + self.others.iter().chain(&self.moving).map(|id| self.h(id)).sum::<f32>();
        let (lo, hi) = (self.top - b0, end - self.block_h() - b0);
        if dy < lo {
            (lo - (3f32).min((lo - dy) * 0.05), true)
        } else if dy > hi {
            (hi + (6f32).min((dy - hi) * 0.1), true)
        } else {
            (dy, false)
        }
    }

    /// The place the block lands at, moved `dy` from where it began. The edge leading the move
    /// decides: going up, the block's top passes a neighbour's middle; going down, its bottom
    /// does. So a tall row reaches the first or last place as soon as it's held against that end.
    fn slot(&self, dy: f32) -> usize {
        let at = self.layout(self.from);
        let top = self.block_top() + dy;
        let bot = top + self.block_h();
        let mut p = 0;
        for (i, id) in self.others.iter().enumerate() {
            let mid = at.get(id).copied().unwrap_or(0.) + self.h(id) / 2.;
            if (i < self.from && top >= mid) || (i >= self.from && bot > mid) {
                p += 1;
            }
        }
        p
    }

    /// The group's rows in order once the block lands at `p`.
    fn order(&self, p: usize) -> Vec<String> {
        let mut ids = self.others.clone();
        let p = p.min(ids.len());
        ids.splice(p..p, self.moving.iter().cloned());
        ids
    }
}

/// `sorted`, every terminal in sidebar order, with `group`'s rows put in `new` order (in the
/// places they held).
fn reorder(sorted: &[String], new: &[String]) -> Vec<String> {
    let mut next = new.iter();
    sorted.iter().map(|id| if new.contains(id) { next.next().cloned().unwrap_or_else(|| id.clone()) } else { id.clone() }).collect()
}

/// The pointer beside the window, level with it: left of it (true) or right. Anywhere above or
/// below it is just a long reach: the row holds the furthest place.
fn beside(pos: Point<Pixels>, viewport: Size<Pixels>) -> Option<bool> {
    let (x, y) = (f32::from(pos.x), f32::from(pos.y));
    let level = (0. ..=f32::from(viewport.height)).contains(&y);
    if !level {
        None
    } else if x < 0. {
        Some(true)
    } else if x > f32::from(viewport.width) {
        Some(false)
    } else {
        None
    }
}

/// The pointer inside the window.
fn inside(pos: Point<Pixels>, viewport: Size<Pixels>) -> bool {
    let (x, y) = (f32::from(pos.x), f32::from(pos.y));
    (0. ..=f32::from(viewport.width)).contains(&x) && (0. ..=f32::from(viewport.height)).contains(&y)
}

/// How a lifted row draws (`RowDrag::lifted`).
pub struct Lifted {
    /// From the top of its group.
    pub top: f32,
    pub h: f32,
    pub edge: bool,
    pub out: bool,
    /// It floats under the pointer out of the window (`ui::drag_overlay`): here it draws only
    /// its tinted place while it would land back in it (`held`), nothing once it's out.
    pub float: bool,
    pub held: bool,
    /// Its room in the list, 0 to 1: closing once it's out.
    pub room: f32,
}

/// What floats under the pointer while a row is dragged out of its window (`ui::drag_overlay`).
#[derive(Clone, Debug, PartialEq)]
pub struct Floating {
    pub id: String,
    /// The floating row's top-left corner, on screen (in the window for the dev preset).
    pub at: Point<Pixels>,
    /// The pointer, on screen.
    pub pointer: Point<Pixels>,
    /// Where a new window would open.
    pub ghost: Option<Bounds<Pixels>>,
}

impl RowDrag {
    /// A row is lifted: the list's rows don't hover or select.
    pub fn dragging(&self) -> bool {
        self.live.is_some()
    }

    pub fn pressed(&self, id: &str) -> bool {
        self.live.is_none() && self.press.as_ref().is_some_and(|p| p.0 == id)
    }

    /// Another project than the one dragged in: dimmed.
    pub fn away(&self, group: &str) -> bool {
        self.live.as_ref().is_some_and(|l| l.group != group && !l.out)
    }

    /// The project dragged in.
    pub fn home(&self, group: &str) -> bool {
        self.live.as_ref().is_some_and(|l| l.group == group && !l.out)
    }

    /// `id` is lifted: where it draws, over its group.
    pub fn lifted(&self, id: &str) -> Option<Lifted> {
        let l = self.live.as_ref()?;
        let (top, h) = *l.plan.geo.get(id).filter(|_| l.plan.moving.iter().any(|m| m == id))?;
        let now = Instant::now();
        let gather = self.glides.get(id).map_or(0., |g| g.value(now));
        let held = l.held;
        // Held out of the window, its tinted place is where it would land.
        let top = if held { l.plan.layout(l.p).get(id).copied().unwrap_or(top) - l.group_top } else { top - l.group_top + l.dy + gather };
        Some(Lifted { top, h, edge: l.edge, out: l.out, float: l.float, held, room: l.room.value(now) })
    }

    /// What floats under the pointer, while the row is out of its window.
    pub fn floating(&self, cx: &App) -> Option<Floating> {
        let l = self.live.as_ref().filter(|l| l.float)?;
        // The dev preset's drag stands the window in for the screen.
        let (screen, area) = match l.forced {
            Some(_) => (l.pos, Some(Bounds::new(point(px(0.), px(0.)), l.viewport))),
            None => (l.bounds.origin + l.pos, crate::windows::area_at(l.bounds.origin + l.pos, cx)),
        };
        let ghost = area.filter(|_| l.out && l.target.is_none() && !l.foreign).map(|a| crate::windows::new_rect(screen, l.left, a));
        Some(Floating { id: l.id.clone(), at: screen - l.grab, pointer: screen, ghost })
    }

    /// The dragged window's theme.
    pub fn theme(&self) -> Option<&Theme> {
        self.live.as_ref().map(|l| &l.theme)
    }

    /// The dragged-from window's top-left corner on screen, which `Floating` is placed from.
    pub fn origin(&self) -> Option<Point<Pixels>> {
        self.live.as_ref().map(|l| l.bounds.origin)
    }

    /// The dev preset's drag: its layer draws in the window, for screenshots (`ui::drag_overlay`).
    pub fn forced(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.forced.is_some())
    }

    /// Released where it is, the rows leave this window empty and it closes: it dims and says so.
    pub fn closes(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.closes)
    }

    /// How far `id` sits from its place: gliding apart for a drag, or settling after one.
    pub fn offset(&self, id: &str) -> f32 {
        self.glides.get(id).map_or(0., |g| g.value(Instant::now()))
    }

    pub fn ring(&self, id: &str) -> bool {
        self.ring.as_ref().is_some_and(|(r, at)| r == id && at.elapsed().as_secs_f32() * 1000. < RING_MS)
    }

    /// Something is moving: the sidebar draws again next frame.
    pub fn animating(&self) -> bool {
        let now = Instant::now();
        self.glides.values().any(|g| !g.done(now)) || self.live.as_ref().is_some_and(|l| !l.room.done(now)) || self.ring.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs_f32() * 1000. < RING_MS)
    }

    fn aim(&mut self, id: &str, to: f32, ms: f32, now: Instant) {
        let from = self.glides.get(id).map_or(0., |g| g.value(now));
        if self.glides.get(id).is_some_and(|g| (g.to - to).abs() < 0.5) {
            return;
        }
        let ms = if crate::ui::queue::reduce_motion() { 0. } else { ms };
        self.glides.insert(id.to_string(), Glide { from, to, at: now, ms });
    }

    /// Rows go from where they show (`from`) to their place (offset 0).
    fn settle(&mut self, from: HashMap<String, f32>, ms: f32) {
        let now = Instant::now();
        let ms = if crate::ui::queue::reduce_motion() { 0. } else { ms };
        self.glides.clear();
        for (id, v) in from.into_iter().filter(|(_, v)| v.abs() >= 0.5) {
            self.glides.insert(id, Glide { from: v, to: 0., at: now, ms });
        }
    }
}

/// A row's group: its key (`ui::sidebar`) and rows in order, and whether they're laid out
/// (a folded project shows only its selected row).
pub(crate) fn group_of(m: &MainWindow, id: &str) -> Option<(String, Vec<String>, bool)> {
    for g in m.groups() {
        if g.sessions.iter().any(|s| s.id == id) {
            let key = g.project.map_or_else(|| "root".to_string(), |p| p.id.clone());
            let open = !m.collapsed.contains(&key);
            return Some((key, g.sessions.iter().map(|s| s.id.clone()).collect(), open));
        }
    }
    let bg = m.background_sessions();
    bg.iter().any(|s| s.id == id).then(|| (crate::ui::sidebar::BACKGROUND.to_string(), bg.iter().map(|s| s.id.clone()).collect(), m.background_open))
}

/// The rows that move with `id` within its group: its group's selected rows when it's one of a
/// multi-selection, else just it.
fn block(m: &MainWindow, id: &str, rows: &[String]) -> Vec<String> {
    if m.marked.len() > 1 && m.is_marked(id) { rows.iter().filter(|r| m.is_marked(r)).cloned().collect() } else { vec![id.to_string()] }
}

/// The list's scroll, down from the top (0 for the Background group, which doesn't scroll
/// under a drag).
fn scrolled(m: &MainWindow, in_list: bool) -> f32 {
    if in_list { -f32::from(m.sidebar_scroll.offset().y) } else { 0. }
}

/// `id`'s group planned for a move: where each row sits now (from the last layout, less any
/// glide), in content coordinates. None while a row isn't laid out (a folded group).
fn plan(m: &MainWindow, id: &str) -> Option<(String, Plan, f32, bool)> {
    let (key, rows, open) = group_of(m, id)?;
    let moving = block(m, id, &rows);
    let in_list = key != crate::ui::sidebar::BACKGROUND;
    let shown: Vec<String> = if open { rows.clone() } else { moving.clone() };
    let down = scrolled(m, in_list);
    let laid = m.close_anim.rows.borrow();
    let mut geo = HashMap::new();
    for r in &shown {
        let (y, h) = *laid.get(r)?;
        geo.insert(r.clone(), (y + down - m.row_drag.offset(r), h));
    }
    let group_top = laid.get(&crate::ui::close_anim::group_key(&key)).map(|g| g.0 + down)?;
    drop(laid);
    let others: Vec<String> = shown.iter().filter(|r| !moving.contains(r)).cloned().collect();
    let at = rows.iter().position(|r| r == id)?;
    let from = others.iter().filter(|o| rows.iter().position(|r| r == *o).is_some_and(|i| i < at)).count();
    let top = shown.iter().filter_map(|r| geo.get(r)).map(|g| g.0).fold(f32::MAX, f32::min);
    Some((key, Plan { moving, others, geo, top, from }, group_top, in_list))
}

/// Left button down on a row: it may become a drag.
pub fn press(m: &mut MainWindow, id: &str, pos: Point<Pixels>, cx: &mut Context<MainWindow>) {
    if m.row_drag.live.is_none() {
        m.row_drag.press = Some((id.to_string(), pos));
        cx.notify();
    }
}

/// The pointer moved with a row held (GPUI's drag of `DraggedRow`, anywhere, even outside the
/// window): lift once it's 4px from the press, then follow it.
pub fn moved(m: &mut MainWindow, ev: &DragMoveEvent<DraggedRow>, window: &mut Window, cx: &mut Context<MainWindow>) {
    let pos = ev.event.position;
    if m.row_drag.live.is_none() {
        let Some((id, at)) = m.row_drag.press.clone() else { return };
        let (dx, dy) = (f32::from(pos.x - at.x), f32::from(pos.y - at.y));
        if dx.hypot(dy) < LIFT_PX || ev.drag(cx).id != id {
            return;
        }
        if !lift(m, &id, at, window, cx) {
            m.row_drag.press = None;
            return;
        }
    }
    if let Some(l) = m.row_drag.live.as_mut() {
        l.pos = pos;
        l.viewport = window.viewport_size();
        l.bounds = window.bounds();
    }
    layout(m, cx);
}

fn lift(m: &mut MainWindow, id: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<MainWindow>) -> bool {
    let Some((group, plan, group_top, in_list)) = plan(m, id) else { return false };
    let out_ids = crate::ui::window_move::moving(m, id);
    let press_y = f32::from(at.y) + scrolled(m, in_list);
    // A block's other rows gather under the dragged one.
    let gathered = plan.layout(plan.from);
    let now = Instant::now();
    m.row_drag.glides.retain(|r, _| !plan.moving.contains(r));
    for r in plan.moving.iter().filter(|r| *r != id) {
        let to = gathered.get(r).copied().unwrap_or(0.) - plan.geo.get(r).map_or(0., |g| g.0);
        m.row_drag.glides.insert(r.clone(), Glide { from: 0., to, at: now, ms: if crate::ui::queue::reduce_motion() { 0. } else { GLIDE_MS } });
    }
    // The dragged row itself follows the pointer from where it sits in the block.
    let own = gathered.get(id).copied().unwrap_or(0.) - plan.geo.get(id).map_or(0., |g| g.0);
    if own.abs() >= 0.5 {
        m.row_drag.glides.insert(id.to_string(), Glide { from: own, to: own, at: now, ms: 0. });
    }
    m.row_drag.press = None;
    // Grabbed here on the row: the floating row (narrower than the sidebar) holds it at the same spot.
    let row_top = plan.geo.get(id).map_or(press_y, |g| g.0);
    let k = crate::ui::drag_overlay::FLOAT_W / m.sidebar_width.max(1.);
    let grab = point(px(f32::from(at.x).max(0.) * k), px(press_y - row_top));
    m.row_drag.live = Some(Live {
        group,
        id: id.to_string(),
        out_ids,
        plan,
        group_top,
        in_list,
        press_y,
        pos: at,
        viewport: window.viewport_size(),
        bounds: window.bounds(),
        dy: 0.,
        p: 0,
        edge: false,
        out: false,
        out_since: None,
        left: false,
        grab,
        float: false,
        held: false,
        room: Glide { from: 1., to: 1., at: now, ms: 0. },
        forced: None,
        theme: crate::theme::of(window, cx).clone(),
        target: None,
        foreign: false,
        closes: false,
    });
    if let Some(l) = m.row_drag.live.as_mut() {
        l.p = l.plan.from;
    }
    crate::ui::fold_peek::close(m, cx);
    m.row_drag.ticker = Some(cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(Duration::from_millis(16)).await;
        let Ok(more) = this.update(cx, tick) else { return };
        if !more {
            return;
        }
    }));
    true
}

/// Each frame while lifted: scroll the list when held near its edge, and catch the end of the
/// sideways dwell. False once the drag is over.
fn tick(m: &mut MainWindow, cx: &mut Context<MainWindow>) -> bool {
    let Some(l) = m.row_drag.live.as_ref() else { return false };
    let mut again = l.out_since.is_some() && !l.out;
    if l.in_list && !l.out {
        let b = m.sidebar_scroll.bounds();
        let y = f32::from(l.pos.y);
        let (top, bottom) = (f32::from(b.top()), f32::from(b.bottom()));
        let v = if y < top + EDGE { -(14f32).min((top + EDGE - y) / 4.) } else if y > bottom - EDGE { (14f32).min((y - bottom + EDGE) / 4.) } else { 0. };
        if v != 0. {
            let off = m.sidebar_scroll.offset();
            let max = f32::from(m.sidebar_scroll.max_offset().y);
            let next = (f32::from(off.y) - v).clamp(-max, 0.);
            if (next - f32::from(off.y)).abs() > 0.01 {
                m.sidebar_scroll.set_offset(point(off.x, px(next)));
                again = true;
            }
        }
    }
    if again {
        layout(m, cx);
    }
    true
}

/// The pointer (global coordinates) against the left (true) or right edge of `display`.
fn pinned(screen: Point<Pixels>, display: Bounds<Pixels>) -> Option<bool> {
    let x = f32::from(screen.x);
    if x - f32::from(display.left()) <= PINNED {
        Some(true)
    } else if f32::from(display.right()) - x <= PINNED {
        Some(false)
    } else {
        None
    }
}

/// Places everything for the pointer where it is: the block, the gap it opens, the edge, and
/// where it goes out of the window (another window, or a new one after the dwell).
fn layout(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let down = m.row_drag.live.as_ref().map_or(0., |l| scrolled(m, l.in_list));
    let me = m.id;
    let Some((screen, bounds, group, out_ids)) = m.row_drag.live.as_ref().map(|l| (l.bounds.origin + l.pos, l.bounds, l.group.clone(), l.out_ids.clone())) else { return };
    let raw = crate::windows::window_at(screen, me, bounds, cx);
    let over = raw.filter(|w| *w != me);
    let same = over.filter(|w| crate::windows::same_mac(me, *w, cx));
    let target = same.and_then(|w| crate::windows::aim(w, &group, screen, cx).map(|a| (w, a)));
    // Wayland says neither where the window is nor, so, whether the pointer is at the screen's edge.
    let placed = !cfg!(target_os = "linux") || cx.compositor_name() != "Wayland";
    let edge_side = placed.then(|| crate::windows::display_at(screen, cx)).flatten().and_then(|d| pinned(screen, d));
    let leaves = crate::ui::window_move::closes(m, &out_ids);
    let sidebar_w = if m.sidebar_collapsed { crate::ui::sidebar::RAIL_WIDTH } else { m.sidebar_width };
    let Some(l) = m.row_drag.live.as_mut() else { return };
    let now = Instant::now();
    let (dy, edge) = l.plan.clamp(f32::from(l.pos.y) + down - l.press_y);
    // Over this window, only the screen's edge pulls it out; off it, anywhere beside it, level.
    let (over, same, target) = if l.forced.is_some() { (None, None, None) } else { (over, same, target) };
    let side = if l.forced.is_some() {
        Some(l.left)
    } else if raw == Some(me) {
        edge_side
    } else if over.is_none() {
        beside(l.pos, l.viewport).or(edge_side)
    } else {
        None
    };
    match side {
        None => l.out_since = None,
        Some(left) if l.out_since.is_none() => {
            l.out_since = Some(now);
            l.left = left;
        }
        Some(_) => {}
    }
    let out = target.is_some() || l.out_since.is_some_and(|at| now.duration_since(at) >= DWELL);
    let out = l.forced.unwrap_or(out);
    l.out = out;
    let in_window = l.forced.is_none() && inside(l.pos, l.viewport);
    l.float = out || !in_window || f32::from(l.pos.x) > sidebar_w;
    l.held = !out && !in_window;
    let room = if out { 0. } else { 1. };
    if (l.room.to - room).abs() > 0.01 {
        let ms = if crate::ui::queue::reduce_motion() { 0. } else { GLIDE_MS };
        l.room = Glide { from: l.room.value(now), to: room, at: now, ms };
    }
    l.target = target.map(|(w, (i, _))| (w, i));
    l.foreign = over.is_some() && same.is_none();
    l.closes = out && leaves;
    // Off the window, it keeps the place it had.
    if !out && in_window {
        l.dy = dy;
    }
    l.edge = edge && !out;
    l.p = if out { l.plan.from } else { l.plan.slot(l.dy) };
    let at = l.plan.layout(l.p);
    let aims: Vec<(String, f32)> = l.plan.others.iter().map(|o| (o.clone(), at.get(o).copied().unwrap_or(0.) - l.plan.geo.get(o).map_or(0., |g| g.0))).collect();
    let h = l.plan.h(&l.id);
    for (id, to) in aims {
        m.row_drag.aim(&id, to, GLIDE_MS, now);
    }
    // The window under the pointer opens a slot where the row would land.
    let hint = target.map(|(window, (index, adds))| crate::windows::DropHint { window, group, index, adds, h, since: now });
    crate::windows::set_drop_hint(hint, cx);
    crate::ui::drag_overlay::sync(m, cx);
    cx.notify();
}

/// How the dev preset's drag sits (`debug_preset`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Preset {
    /// In its project, moved.
    In,
    /// Out of the window, where a drop puts it back (its place held).
    Held,
    /// Pulled out the right, past the dwell: a new window.
    Out,
}

/// Dev (screenshots: Slate can't hold a button down):
/// `MIDNA_DEBUG_ROW_DRAG=<n>:<dy>[:out|:held]` lifts the sidebar's `n`th row (from 0, in
/// sidebar order) once it's laid out, moved `dy` points. `out` pulls it out the window's right
/// side past the dwell, `held` holds it out of the window where a drop puts it back. The window
/// stands in for the screen: the floating row and the new window's outline draw in it.
fn debug_preset() -> Option<(usize, f32, Preset)> {
    let v = crate::dev::var("MIDNA_DEBUG_ROW_DRAG").ok()?;
    let mut parts = v.split(':');
    let n = parts.next()?.trim().parse().ok()?;
    let dy = parts.next().map_or(Some(0.), |d| d.trim().parse().ok())?;
    let how = match parts.next().map(str::trim) {
        Some("out") => Preset::Out,
        Some("held") => Preset::Held,
        _ => Preset::In,
    };
    Some((n, dy, how))
}

/// Sets up the dev preset's drag (`debug_preset`) once its row has been laid out.
pub fn debug(m: &MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    let Some((n, dy, how)) = debug_preset().filter(|_| !m.row_drag.debugged.get()) else { return };
    let Some(id) = m.ordered_sessions().get(n).map(|s| s.id.clone()) else { return };
    let Some((y, h)) = m.close_anim.rows.borrow().get(&id).copied() else { return };
    m.row_drag.debugged.set(true);
    cx.defer_in(window, move |m, window, cx| {
        let at = point(px(60.), px(y + h / 2.));
        if !lift(m, &id, at, window, cx) {
            return;
        }
        if let Some(l) = m.row_drag.live.as_mut() {
            let w = f32::from(l.viewport.width);
            // Out of the sidebar, over the pane: left of the window's middle when out, so the
            // new window's outline has room to its right.
            l.pos = match how {
                Preset::In => at + point(px(0.), px(dy)),
                Preset::Held => point(px(w * 0.62), at.y + px(dy)),
                Preset::Out => point(px(w * 0.36), at.y + px(dy)),
            };
            l.forced = (how != Preset::In).then_some(how == Preset::Out);
            l.left = false;
        }
        layout(m, cx);
    });
}

/// Esc while lifted: the rows go back where they were.
pub fn escape(m: &mut MainWindow, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<MainWindow>) -> bool {
    if ev.keystroke.key != "escape" || m.row_drag.live.is_none() {
        return false;
    }
    finish(m, None, window, cx);
    cx.stop_active_drag(window);
    true
}

/// The left button came up, anywhere: a lifted drag lands.
pub fn release(m: &mut MainWindow, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<MainWindow>) {
    if m.row_drag.press.take().is_some() {
        cx.notify();
    }
    if let Some(l) = m.row_drag.live.as_mut() {
        l.pos = pos;
    }
    if m.row_drag.live.is_some() {
        finish(m, Some(pos), window, cx);
    }
}

/// The drag is over: `pos` is where it was released, None when Esc cancelled it.
fn finish(m: &mut MainWindow, pos: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<MainWindow>) {
    let Some(l) = m.row_drag.live.take() else { return };
    m.row_drag.ticker = None;
    crate::ui::drag_overlay::sync(m, cx);
    crate::windows::set_drop_hint(None, cx);
    let now = Instant::now();
    // Where each row shows now, from the top of the content.
    let shown: HashMap<String, f32> = l
        .plan
        .geo
        .iter()
        .map(|(id, (top, _))| {
            let moving = l.plan.moving.contains(id);
            let off = m.row_drag.glides.get(id).map_or(0., |g| g.value(now));
            (id.clone(), top + off + if moving { l.dy } else { 0. })
        })
        .collect();
    let commit = pos.is_some() && !l.out;
    if pos.is_some() {
        go_out(m, &l, window, cx);
    }
    let rows = if commit { l.plan.layout(l.p) } else { l.plan.geo.iter().map(|(id, g)| (id.clone(), g.0)).collect() };
    let from: HashMap<String, f32> = shown.iter().map(|(id, y)| (id.clone(), y - rows.get(id).copied().unwrap_or(*y))).collect();
    m.row_drag.settle(from, if pos.is_none() { CANCEL_MS } else { SETTLE_MS });
    if commit {
        let gathered = l.plan.layout(l.plan.from) != l.plan.geo.iter().map(|(id, g)| (id.clone(), g.0)).collect::<HashMap<_, _>>();
        if l.p != l.plan.from || gathered {
            save_order(m, &l.plan.order(l.p), cx);
        }
        m.row_drag.ring = Some((l.id.clone(), now));
        if l.in_list {
            keep_in_view(m, &l.plan, l.p, &l.id);
        }
    }
    cx.notify();
}

/// Puts `group`'s rows in that order, keeping every other terminal where it is, and saves it.
pub(crate) fn save_order(m: &mut MainWindow, group: &[String], cx: &mut Context<MainWindow>) {
    let shown: Vec<String> = m.ordered_sessions().iter().chain(m.background_sessions().iter()).map(|s| s.id.clone()).collect();
    let (mut sorted, mut seen) = (vec![], std::collections::HashSet::new());
    // Terminals the sidebar doesn't show (another Mac's, hidden ones) keep their place after.
    for id in shown.iter().chain(&m.order) {
        if seen.insert(id.clone()) {
            sorted.push(id.clone());
        }
    }
    m.order = reorder(&sorted, group);
    crate::ui::statusbar::save_state(m);
    cx.notify();
}

/// The dropped (or moved) row, scrolled into view when it landed outside it.
fn keep_in_view(m: &MainWindow, plan: &Plan, p: usize, id: &str) {
    let at = plan.layout(p);
    let (Some(top), h) = (at.get(id).copied(), plan.h(id)) else { return };
    let b = m.sidebar_scroll.bounds();
    let off = f32::from(m.sidebar_scroll.offset().y);
    let max = f32::from(m.sidebar_scroll.max_offset().y);
    // On screen at `top + off`.
    let (y, lo, hi) = (top + off, f32::from(b.top()), f32::from(b.bottom()));
    let next = if y < lo { off + (lo - y) } else if y + h > hi { off - (y + h - hi) } else { return };
    m.sidebar_scroll.set_offset(point(m.sidebar_scroll.offset().x, px(next.clamp(-max, 0.))));
}

/// Released out of the window: the rows move to the window under the pointer, at the place
/// it showed, or to a new window there. Over another Mac's window they stay: a terminal stays
/// on its Mac.
fn go_out(m: &mut MainWindow, l: &Live, window: &mut Window, cx: &mut Context<MainWindow>) {
    use crate::ui::window_move::{Dest, send};
    if l.foreign {
        return m.toast(crate::ui::sidebar::REFUSE_OTHER_MAC.to_string(), cx);
    }
    if !l.out {
        return;
    }
    let ids = l.out_ids.clone();
    let background = l.group == crate::ui::sidebar::BACKGROUND;
    if let Some((w, index)) = l.target {
        return send(m, ids, Dest::Window(w, (!background).then_some(index)), window, cx);
    }
    let screen = l.bounds.origin + l.pos;
    // Where the outline showed it.
    let rect = crate::windows::area_at(screen, cx).map(|a| crate::windows::new_rect(screen, l.left, a));
    let rect = rect.unwrap_or_else(|| Bounds::new(screen - point(px(80.), px(20.)), l.bounds.size));
    send(m, ids, Dest::New(Some(rect)), window, cx);
}

/// Moves `id` (with the rest of its multi-selection in its group) up, down, to the top or to
/// the bottom of its project: the row menu and ⇧⌥⌘↑ / ⇧⌥⌘↓. The rows glide to their new places.
pub fn step(m: &mut MainWindow, id: &str, to: Step, cx: &mut Context<MainWindow>) {
    if m.row_drag.live.is_some() {
        return;
    }
    let Some((_, rows, _)) = group_of(m, id) else { return };
    let moving = block(m, id, &rows);
    let others: Vec<String> = rows.iter().filter(|r| !moving.contains(r)).cloned().collect();
    let at = rows.iter().position(|r| r == id).unwrap_or(0);
    let from = others.iter().filter(|o| rows.iter().position(|r| r == *o).is_some_and(|i| i < at)).count();
    let p = match to {
        Step::Up => from.saturating_sub(1),
        Step::Down => (from + 1).min(others.len()),
        Step::Top => 0,
        Step::Bottom => others.len(),
    };
    let mut new = others.clone();
    new.splice(p..p, moving.iter().cloned());
    if new == rows {
        return;
    }
    // Glide from where they were laid out, when they all were.
    if let Some((key, plan, _, in_list)) = plan(m, id).filter(|(_, pl, _, _)| pl.others.len() == others.len()) {
        let _ = key;
        let land = plan.layout(p);
        let from: HashMap<String, f32> = plan.geo.iter().map(|(r, (top, _))| (r.clone(), top + m.row_drag.offset(r) - land.get(r).copied().unwrap_or(*top))).collect();
        m.row_drag.settle(from, GLIDE_MS);
        if in_list {
            keep_in_view(m, &plan, p, id);
        }
    }
    save_order(m, &new, cx);
}

/// ⇧⌥⌘↑ / ⇧⌥⌘↓: the terminal on screen (with the rest of a multi-selection) moves.
pub fn step_selected(m: &mut MainWindow, to: Step, cx: &mut Context<MainWindow>) {
    if let Some(id) = m.selected.clone() {
        step(m, &id, to, cx);
    }
}

/// Whether `id` can move `to` (the row menu shows only the moves that do something).
pub fn can_step(m: &MainWindow, id: &str, to: Step) -> bool {
    let Some((_, rows, _)) = group_of(m, id) else { return false };
    let moving = block(m, id, &rows);
    let first = rows.iter().position(|r| moving.contains(r));
    let last = rows.iter().rposition(|r| moving.contains(r));
    let contiguous = first.zip(last).is_some_and(|(a, b)| b + 1 - a == moving.len());
    match to {
        Step::Up | Step::Top => first.is_some_and(|a| a > 0) || !contiguous,
        Step::Down | Step::Bottom => last.is_some_and(|b| b + 1 < rows.len()) || !contiguous,
    }
}

/// The lifted look on a row (`d`): raised, a shadow and an outline (the dim color in dark,
/// which reads against the panel; dim too while held against an end), dashed in the accent
/// and a little faded when pulled out the side. The outline takes 1px of the row's padding.
pub fn lift_style(d: Stateful<Div>, t: &Theme, l: &Lifted) -> Stateful<Div> {
    let dark = t.mode == ThemeMode::Dark;
    let bg = if dark { mix(t.raised, t.fg, 0.08) } else { t.raised };
    let line = if l.out { t.accent } else if l.edge || dark { t.dim } else { t.line };
    let a = if dark { 0.5 } else { 0.18 };
    d.rounded(px(8.))
        .bg(bg)
        .border_1()
        .border_color(line)
        .when(l.out, |d| d.border_dashed().opacity(0.85))
        .shadow(vec![
            BoxShadow { color: hsla(0., 0., 0., a), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.), inset: false },
            BoxShadow { color: hsla(0., 0., 0., a * 0.8), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
        ])
}

fn mix(a: Hsla, b: Hsla, k: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba { r: a.r + (b.r - a.r) * k, g: a.g + (b.g - a.g) * k, b: a.b + (b.b - a.b) * k, a: a.a }.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;

    /// Rows a..e, 40px tall from y=100, with `moving` lifted.
    fn plan(moving: &[&str]) -> Plan {
        let all = ["a", "b", "c", "d", "e"];
        let geo = all.iter().enumerate().map(|(i, id)| (id.to_string(), (100. + 40. * i as f32, 40.))).collect();
        let others: Vec<String> = all.iter().filter(|r| !moving.contains(r)).map(|r| r.to_string()).collect();
        let first = all.iter().position(|r| *r == moving[0]).unwrap();
        let from = others.iter().filter(|o| all.iter().position(|r| r == &o.as_str()).unwrap() < first).count();
        Plan { moving: moving.iter().map(|r| r.to_string()).collect(), others, geo, top: 100., from }
    }

    #[test]
    fn the_leading_edge_picks_the_place() {
        let p = plan(&["c"]);
        assert_eq!(p.slot(0.), 2);
        // Going up, its top has to pass b's middle (at 160): c's top is at 180 - 19.
        assert_eq!(p.slot(-19.), 2);
        assert_eq!(p.slot(-21.), 1);
        // Going down, its bottom passes d's middle (at 240): c's bottom is at 220 + 21.
        assert_eq!(p.slot(19.), 2);
        assert_eq!(p.slot(21.), 3);
        assert_eq!(p.slot(200.), 4);
        assert_eq!(p.slot(-200.), 0);
    }

    #[test]
    fn past_the_project_it_holds_the_furthest_place_with_a_little_give() {
        let p = plan(&["c"]);
        assert_eq!(p.clamp(-80.), (-80., false));
        let (dy, edge) = p.clamp(-500.);
        assert!(edge && (-83. ..-80.).contains(&dy), "{dy}");
        let (dy, edge) = p.clamp(500.);
        assert!(edge && (80. ..=86.).contains(&dy), "{dy}");
        assert_eq!(p.slot(p.clamp(-500.).0), 0);
        assert_eq!(p.slot(p.clamp(500.).0), 4);
    }

    #[test]
    fn a_block_gathers_and_lands_together() {
        let p = plan(&["b", "d"]);
        assert_eq!(p.from, 1);
        let at = p.layout(p.from);
        assert_eq!((at["a"], at["b"], at["d"], at["c"], at["e"]), (100., 140., 180., 220., 260.));
        assert_eq!(p.order(0), ["b", "d", "a", "c", "e"]);
        assert_eq!(p.order(3), ["a", "c", "e", "b", "d"]);
        assert_eq!(p.slot(-500.), 0);
        assert_eq!(p.slot(500.), 3);
    }

    #[test]
    fn anywhere_beside_the_window_and_level_with_it_pulls_out_on_that_side() {
        let vp = size(px(800.), px(600.));
        assert_eq!(beside(point(px(-1.), px(300.)), vp), Some(true));
        assert_eq!(beside(point(px(-500.), px(0.)), vp), Some(true));
        assert_eq!(beside(point(px(801.), px(10.)), vp), Some(false));
        assert_eq!(beside(point(px(400.), px(300.)), vp), None, "over the window");
        assert_eq!(beside(point(px(-200.), px(-10.)), vp), None, "above it: a long reach");
        assert_eq!(beside(point(px(900.), px(601.)), vp), None, "below it");
        assert!(inside(point(px(0.), px(600.)), vp));
        assert!(!inside(point(px(-1.), px(300.)), vp));
    }

    #[test]
    fn the_pointer_is_pinned_only_against_the_left_or_right_edge() {
        let d = Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)));
        assert_eq!(pinned(point(px(0.), px(400.)), d), Some(true));
        assert_eq!(pinned(point(px(3.), px(400.)), d), Some(true));
        assert_eq!(pinned(point(px(1439.), px(400.)), d), Some(false));
        assert_eq!(pinned(point(px(5.), px(400.)), d), None);
        assert_eq!(pinned(point(px(700.), px(0.)), d), None);
    }

    #[test]
    fn a_group_reorders_in_the_places_it_held() {
        let sorted: Vec<String> = ["x", "a", "y", "b", "c"].iter().map(|s| s.to_string()).collect();
        let new: Vec<String> = ["c", "a", "b"].iter().map(|s| s.to_string()).collect();
        assert_eq!(reorder(&sorted, &new), ["x", "c", "y", "a", "b"]);
    }

    #[test]
    fn a_glide_eases_to_its_end() {
        let at = Instant::now();
        let g = Glide { from: 40., to: 0., at, ms: 160. };
        assert_eq!(g.value(at), 40.);
        assert!(g.value(at + Duration::from_millis(80)) < 20.);
        assert_eq!(g.value(at + Duration::from_millis(200)), 0.);
        assert!(g.done(at + Duration::from_millis(160)));
    }
}
