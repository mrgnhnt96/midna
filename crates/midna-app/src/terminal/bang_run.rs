//! An agent's `! <command>` lines (canvas "Run a ! command", `design/bang-run`): Claude Code
//! asks the human to run a command themselves by printing it as `  ! <command>`, as typed in
//! its shell mode. Each such line in the agent's latest reply gets a ▶ over its two-space
//! indent; hovering bands the line and fills the ▶, and a plain click (not a drag, and not the
//! click that focuses the pane) queues `!<command>` first in this terminal as the human, the
//! way an approved `run_command` item runs, so it goes in as soon as the agent is ready. While
//! it waits the ▶ turns into the queue icon (a click cancels it); once in, a ✓ and the time.
//! Lines above the human's last prompt are old: a dim ▶ until hovered, but they run the same.
//! A `! <command>` inside a sentence (in a color of its own, as the agent marks inline code)
//! runs the same way: no ▶, hovering bands only the command, and the queued or sent state
//! tints it, with its label in the hover pill under it so it never covers the prose after it.
//! `MIDNA_FAKE_BANG` gives the fake backend's first agent such a line.
use super::queue_pill::input_box_top;
use super::{FONT_SIZE, LINE_H, PAD_X, PAD_Y, TerminalView};
use crate::frame::RowData;
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::queue::QueueStore;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long the pointer rests on a line before the hint shows.
const HINT_DELAY: Duration = Duration::from_millis(700);
/// A run that never showed in the queue counts as sent after this (it went straight in).
const UNSEEN_SENT: Duration = Duration::from_secs(2);
const HINT: &str = "Click to run · drag to select";

/// The hint pill's side padding.
const PILL_PAD: f32 = 6.;

/// One `! <command>` line on screen: rows `top..=bottom` (a long command wraps), `end` the
/// column after its last character on the bottom row.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bang {
    pub top: u16,
    pub bottom: u16,
    pub end: u16,
    pub cmd: String,
    /// In the agent's latest reply (below the human's last prompt).
    pub live: bool,
    /// One inside a sentence: its cells, `(row, from, to)` with `to` exclusive, one per row.
    /// Empty for a line of its own, which takes its whole rows.
    pub cells: Vec<(u16, u16, u16)>,
}

impl Bang {
    fn has(&self, col: i32, row: i32) -> bool {
        if self.cells.is_empty() {
            return (self.top as i32..=self.bottom as i32).contains(&row);
        }
        self.cells.iter().any(|&(r, from, to)| r as i32 == row && (from as i32..to as i32).contains(&col))
    }
}

fn chars(r: &RowData) -> Vec<char> {
    r.cells.iter().map(|c| if c.ch == '\0' { ' ' } else { c.ch }).collect()
}

/// The command's first column when the row is `  ! <command>`.
fn head(c: &[char]) -> Option<usize> {
    let ok = c.len() > 4 && c[0] == ' ' && c[1] == ' ' && c[2] == '!' && c[3] == ' ' && !c[4].is_whitespace();
    ok.then_some(4)
}

/// Columns used on a row (after its last non-blank character).
fn used(c: &[char]) -> usize {
    c.iter().rposition(|ch| !ch.is_whitespace()).map_or(0, |i| i + 1)
}

/// A row of the human's: a prompt in the transcript (`❯ …`, Codex `› …`).
fn is_prompt(c: &[char]) -> bool {
    let i = c.iter().position(|ch| !ch.is_whitespace());
    i.is_some_and(|i| midna_proto::prompts::MARKERS.contains(&c[i]) && c.get(i + 1).is_none_or(|ch| *ch == ' '))
}

/// The `! <command>` lines above the agent's input box. A command goes on in the next row when
/// its row is filled to near the right edge and the next row is indented text in the
/// command's own color (the agent wrapped it).
pub(super) fn find(grid: &[RowData]) -> Vec<Bang> {
    let rows: Vec<Vec<char>> = grid.iter().map(chars).collect();
    let texts: Vec<String> = rows.iter().map(|c| c.iter().collect()).collect();
    let bottom = input_box_top(&texts).unwrap_or(rows.len());
    let mut out = vec![];
    let (mut y, mut x) = (0, 0);
    while y < bottom {
        let Some(at) = head(&rows[y]).filter(|_| x == 0) else {
            match (x..rows[y].len()).find_map(|i| inline(grid, &rows, y, i, bottom)) {
                Some(b) => {
                    (y, x) = (b.bottom as usize, b.end as usize);
                    out.push(b);
                }
                None => (y, x) = (y + 1, 0),
            }
            continue;
        };
        let fg = grid[y].cells[at].fg;
        let mut cmd: String = rows[y][at..used(&rows[y])].iter().collect();
        let mut last = y;
        while last + 1 < bottom {
            let (prev, next) = (&rows[last], &rows[last + 1]);
            // The terminal wrapped it at the right edge: the next row goes straight on.
            if grid[last].wrapped {
                cmd.extend(&next[..used(next)]);
                last += 1;
                continue;
            }
            let Some(lead) = next.iter().position(|c| !c.is_whitespace()) else { break };
            let wrapped = used(prev) + 8 >= prev.len();
            if !wrapped || lead < 2 || head(next).is_some() || grid[last + 1].cells[lead].fg != fg {
                break;
            }
            // Filled to the edge: cut mid-word. Else the agent broke it at a space.
            if used(prev) < prev.len() {
                cmd.push(' ');
            }
            cmd.extend(&next[lead..used(next)]);
            last += 1;
        }
        out.push(Bang { top: y as u16, bottom: last as u16, end: used(&rows[last]) as u16, cmd, live: true, cells: vec![] });
        y = last + 1;
    }
    if let Some(p) = (0..bottom).rev().find(|&i| is_prompt(&rows[i])) {
        for b in &mut out {
            b.live = b.top as usize > p;
        }
    }
    out
}

/// A `! <command>` that starts at column `x` of row `y`, inside a sentence: the `!` and the
/// command share a color the text before them doesn't have. It runs on while that color does
/// (spaces between included), and into the next row when it reaches its row's end and the
/// terminal or the agent wrapped it there.
fn inline(grid: &[RowData], rows: &[Vec<char>], y: usize, x: usize, bottom: usize) -> Option<Bang> {
    let (c, g) = (&rows[y], &grid[y].cells);
    if c[x] != '!' || c.get(x + 1) != Some(&' ') || !c.get(x + 2).is_some_and(|ch| !ch.is_whitespace()) {
        return None;
    }
    let fg = g[x].fg;
    let before = (0..x).rev().find(|&i| !c[i].is_whitespace())?;
    if g[x + 2].fg != fg || g[before].fg == fg {
        return None;
    }
    // The column after the last character in `fg` from `from` on, before another color.
    let run = |r: usize, from: usize| {
        let mut end = from;
        for (i, (ch, cell)) in rows[r].iter().zip(&grid[r].cells).enumerate().skip(from) {
            if ch.is_whitespace() {
                continue;
            }
            if cell.fg != fg {
                break;
            }
            end = i + 1;
        }
        end
    };
    let mut end = run(y, x + 2);
    let mut cmd: String = c[x + 2..end].iter().collect();
    let mut cells = vec![(y as u16, x as u16, end as u16)];
    let mut last = y;
    while last + 1 < bottom && end >= used(&rows[last]) {
        let (prev, next) = (&rows[last], &rows[last + 1]);
        let from = if grid[last].wrapped {
            0
        } else {
            let Some(lead) = next.iter().position(|c| !c.is_whitespace()) else { break };
            if used(prev) + 8 < prev.len() || lead < 2 {
                break;
            }
            if used(prev) < prev.len() {
                cmd.push(' ');
            }
            lead
        };
        if next[from].is_whitespace() || grid[last + 1].cells[from].fg != fg {
            break;
        }
        end = run(last + 1, from);
        cmd.extend(&next[from..end]);
        last += 1;
        cells.push((last as u16, from as u16, end as u16));
    }
    Some(Bang { top: y as u16, bottom: last as u16, end: end as u16, cmd, live: true, cells })
}

/// A run this view started: the queued message, once `queue.add` answers.
struct Pending {
    id: Option<String>,
    seen: bool,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Runs {
    pub found: Vec<Bang>,
    /// The line under the pointer.
    hover: Option<usize>,
    hover_since: Option<Instant>,
    /// A left press on a line that may run on release (the pane already had focus).
    press: Option<usize>,
    /// The line the right-click menu is about.
    pub menu: Option<usize>,
    pending: HashMap<String, Pending>,
    /// Commands sent from here, with the time they went in.
    sent: HashMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Live,
    Hover,
    Queued,
    Sent,
    Old,
}

/// The menu's first item for its line.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum MenuRun {
    Run,
    Again,
    Cancel,
}

impl MenuRun {
    pub(super) fn item(self) -> (&'static str, &'static str) {
        match self {
            MenuRun::Run => ("bang_run", "Run in This Terminal"),
            MenuRun::Again => ("bang_run", "Run Again"),
            MenuRun::Cancel => ("bang_cancel", "Cancel Queued Run"),
        }
    }
}

/// What to paint for one line.
pub(super) struct Mark {
    /// An inline command's cells (`Bang::cells`): no ▶, and the band covers only these.
    cells: Vec<(u16, u16, u16)>,
    top: u16,
    bottom: u16,
    end: u16,
    band: Option<Hsla>,
    chip: Hsla,
    icon: Icon,
    icon_color: Hsla,
    label: Option<(String, Hsla)>,
    /// The label is the hint: a small pill in the UI font on this background, painted only
    /// when it fits before the pane's right edge.
    pill: Option<(Hsla, SharedString)>,
}

impl Runs {
    fn hit(&self, col: i32, row: i32) -> Option<usize> {
        self.found.iter().position(|b| b.has(col, row))
    }

    fn look(&self, i: usize, queued: &[String]) -> Look {
        let b = &self.found[i];
        if self.sent.contains_key(&b.cmd) {
            return Look::Sent;
        }
        if let Some(p) = self.pending.get(&b.cmd) {
            return if p.id.as_ref().is_some_and(|id| queued.contains(id)) || !p.seen && p.at.elapsed() < UNSEEN_SENT { Look::Queued } else { Look::Sent };
        }
        match (self.hover == Some(i) || self.menu == Some(i), b.live) {
            (true, _) => Look::Hover,
            (false, true) => Look::Live,
            (false, false) => Look::Old,
        }
    }

    /// Runs that left the queue are sent; note the time.
    fn settle(&mut self, queued: &[String]) {
        for p in self.pending.values_mut() {
            p.seen |= p.id.as_ref().is_some_and(|id| queued.contains(id));
        }
        let done: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| !p.id.as_ref().is_some_and(|id| queued.contains(id)) && (p.seen || p.at.elapsed() >= UNSEEN_SENT))
            .map(|(c, _)| c.clone())
            .collect();
        for c in done {
            self.pending.remove(&c);
            self.sent.insert(c, crate::ui::screen_kit::clock_short(&midna_proto::time::now_rfc3339()));
        }
    }
}

impl TerminalView {
    pub(super) fn scan_bangs(&mut self) {
        self.bangs.found = if self.is_agent() { find(&self.grid) } else { vec![] };
        let n = self.bangs.found.len();
        for i in [&mut self.bangs.hover, &mut self.bangs.press, &mut self.bangs.menu] {
            if i.is_some_and(|i| i >= n) {
                *i = None;
            }
        }
    }

    /// The ids of this terminal's queued messages.
    fn queued_ids(&self, cx: &App) -> Vec<String> {
        let store = cx.try_global::<QueueStore>();
        store.and_then(|s| s.queues.get(&self.session_id)).map(|(_, items)| items.iter().map(|m| m.id.clone()).collect()).unwrap_or_default()
    }

    /// Pointer over the grid (no button held), at `(col, row)`: which line it's on.
    pub(super) fn bang_hover(&mut self, cell: Option<(i32, i32)>, cx: &mut Context<Self>) {
        let at = cell.and_then(|(c, r)| self.bangs.hit(c, r));
        if self.bangs.hover == at {
            return;
        }
        self.bangs.hover = at;
        self.bangs.hover_since = at.map(|_| Instant::now());
        if at.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HINT_DELAY).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    /// The pointing hand: a click here runs (or cancels) the line.
    pub(super) fn bang_clickable(&self, cx: &App) -> bool {
        let q = self.queued_ids(cx);
        self.bangs.hover.is_some_and(|i| matches!(self.bangs.look(i, &q), Look::Hover | Look::Queued))
    }

    /// A left press: remember the line if a click there should act. `had_focus`: the pane was
    /// focused in an active window before the press, so the click isn't only to focus it.
    pub(super) fn bang_press(&mut self, (col, row): (i32, i32), had_focus: bool, cx: &App) {
        let q = self.queued_ids(cx);
        self.bangs.press = self.bangs.hit(col, row).filter(|&i| had_focus && matches!(self.bangs.look(i, &q), Look::Live | Look::Old | Look::Hover | Look::Queued));
    }

    /// A plain click released on the pressed line: run it, or cancel it while queued. True when
    /// it acted (the click doesn't go on to the agent).
    pub(super) fn bang_click(&mut self, (col, row): (i32, i32), clicked: bool, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.bangs.press.take() else { return false };
        if !clicked || self.bangs.hit(col, row) != Some(i) {
            return false;
        }
        let q = self.queued_ids(cx);
        let cmd = self.bangs.found[i].cmd.clone();
        if self.bangs.look(i, &q) == Look::Queued {
            self.bang_cancel(&cmd, cx);
        } else {
            self.bang_send(cmd, true, cx);
        }
        true
    }

    /// Queue `!<cmd>` first in this terminal: Enter after it (`run`), or only into the input.
    pub(super) fn bang_send(&mut self, cmd: String, run: bool, cx: &mut Context<Self>) {
        let params = json!({ "session": self.session_id, "text": format!("!{cmd}"), "enter": run, "position": 0 });
        if run {
            self.bangs.sent.remove(&cmd);
            self.bangs.pending.insert(cmd.clone(), Pending { id: None, seen: false, at: Instant::now() });
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { backend.call("queue.add", params) }).await;
            let _ = this.update(cx, |t, cx| {
                match r.ok().and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string)) {
                    Some(id) => {
                        if let Some(p) = t.bangs.pending.get_mut(&cmd) {
                            p.id = Some(id);
                        }
                    }
                    None => {
                        t.bangs.pending.remove(&cmd);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn bang_cancel(&mut self, cmd: &str, cx: &mut Context<Self>) {
        let Some(id) = self.bangs.pending.remove(cmd).and_then(|p| p.id) else { return };
        let (backend, params) = (self.backend.clone(), json!({ "session": self.session_id, "id": id }));
        cx.background_executor().spawn(async move { backend.call("queue.remove", params) }).detach();
        cx.notify();
    }

    /// A right-click on a line opens the menu about it. True when it did.
    pub(super) fn bang_menu(&mut self, pos: Point<Pixels>, x: f32, y: f32, cx: &mut Context<Self>) -> bool {
        let Some(i) = (x >= 0. && y >= 0.).then(|| self.bangs.hit(x.floor() as i32, y.floor() as i32)).flatten() else { return false };
        self.bangs.menu = Some(i);
        self.link_menu.menu = None;
        self.menu = Some(pos);
        cx.notify();
        true
    }

    /// The menu's items for its line: run (again), into the input only, copy.
    pub(super) fn bang_menu_action(&mut self, what: &str, cx: &mut Context<Self>) {
        let Some((cmd, _)) = self.bang_menu_line(cx) else { return };
        self.bangs.menu = None;
        match what {
            "bang_run" => self.bang_send(cmd, true, cx),
            "bang_cancel" => self.bang_cancel(&cmd, cx),
            "bang_input" => self.bang_send(cmd, false, cx),
            "bang_copy" => Self::to_clipboard(cmd, cx),
            _ => {}
        }
    }

    /// The menu's line: its command, and what its first item does.
    pub(super) fn bang_menu_line(&self, cx: &App) -> Option<(String, MenuRun)> {
        let i = self.bangs.menu?;
        let b = self.bangs.found.get(i)?;
        let run = match self.bangs.look(i, &self.queued_ids(cx)) {
            Look::Queued => MenuRun::Cancel,
            Look::Sent => MenuRun::Again,
            _ => MenuRun::Run,
        };
        Some((b.cmd.clone(), run))
    }

    /// What to paint for each line, this frame.
    pub(super) fn bang_marks(&mut self, t: &Theme, cx: &App) -> Vec<Mark> {
        let q = self.queued_ids(cx);
        self.bangs.settle(&q);
        let hint = self.bangs.hover_since.is_some_and(|s| s.elapsed() >= HINT_DELAY);
        let cols = self.cols as usize;
        (0..self.bangs.found.len())
            .map(|i| {
                let b = &self.bangs.found[i];
                let look = self.bangs.look(i, &q);
                let inline = !b.cells.is_empty();
                let hovered = self.bangs.hover == Some(i) && self.bangs.menu.is_none();
                let label = match look {
                    Look::Sent => self.bangs.sent.get(&b.cmd).map(|at| (format!("sent {at}"), t.ok)),
                    Look::Queued => Some(("queued · click to cancel".to_string(), t.work)),
                    Look::Hover if hint && self.bangs.menu.is_none() => Some((HINT.to_string(), t.dim)),
                    _ => None,
                }
                .filter(|(s, _)| look == Look::Hover || (if inline { hovered } else { b.end as usize + 2 + s.chars().count() <= cols }));
                // An inline command's label floats over the prose after it, so it's always the pill.
                let pill = (look == Look::Hover || inline).then(|| (t.raised, t.ui_font.clone()));
                let (band, chip, icon, icon_color) = match look {
                    Look::Live => (None, t.accent.opacity(0.14), Icon::PlayFill, t.accent),
                    Look::Hover => (Some(t.accent.opacity(0.10)), t.accent, Icon::PlayFill, t.accent_fg),
                    Look::Queued => (Some(t.work.opacity(0.12)), t.work.opacity(0.16), Icon::Queue, t.work),
                    Look::Sent => (b.live.then(|| t.ok.opacity(0.10)), t.ok.opacity(0.0), Icon::Check, t.ok),
                    Look::Old => (None, t.dim.opacity(0.12), Icon::PlayFill, t.dim),
                };
                let band = match look {
                    Look::Hover if inline => Some(t.accent.opacity(0.18)),
                    Look::Queued if inline => Some(t.work.opacity(0.16)),
                    _ => band,
                };
                Mark { cells: b.cells.clone(), top: b.top, bottom: b.bottom, end: b.end, band, chip, icon, icon_color, label, pill }
            })
            .collect()
    }
}

/// The bands, under the text (painted before the grid).
pub(super) fn paint_under(marks: &[Mark], bounds: Bounds<Pixels>, cw: f32, window: &mut Window) {
    let ox = f32::from(bounds.origin.x) + PAD_X;
    let oy = f32::from(bounds.origin.y) + PAD_Y;
    let w = f32::from(bounds.size.width) - 2. * PAD_X;
    for m in marks {
        let Some(c) = m.band else { continue };
        if !m.cells.is_empty() {
            for &(r, from, to) in &m.cells {
                let at = point(px(ox + cw * from as f32 - 2.), px(oy + LINE_H * r as f32));
                window.paint_quad(fill(Bounds::new(at, size(px(cw * (to - from) as f32 + 4.), px(LINE_H))), c).corner_radii(px(3.)));
            }
            continue;
        }
        let h = LINE_H * (m.bottom - m.top + 1) as f32;
        window.paint_quad(fill(Bounds::new(point(px(ox), px(oy + LINE_H * m.top as f32)), size(px(w), px(h))), c).corner_radii(px(2.)));
    }
}

/// The ▶ (or queue icon, or ✓) over columns 0–1, and the label after the command. An inline
/// command gets no ▶, only its pill.
pub(super) fn paint_over(marks: &[Mark], bounds: Bounds<Pixels>, cw: f32, family: &SharedString, window: &mut Window, cx: &mut App) {
    let ox = f32::from(bounds.origin.x) + PAD_X;
    let oy = f32::from(bounds.origin.y) + PAD_Y;
    let right = f32::from(bounds.origin.x + bounds.size.width) - PAD_X;
    for m in marks {
        if m.cells.is_empty() {
            let y = oy + LINE_H * m.top as f32;
            let chip = Bounds::new(point(px(ox + 1.), px(y + 1.)), size(px(2. * cw - 2.), px(LINE_H - 2.)));
            window.paint_quad(fill(chip, m.chip).corner_radii(px(3.)));
            let s = (LINE_H * 0.5).round();
            let o = point(px(ox + cw - s / 2.), px(y + (LINE_H - s) / 2.));
            let _ = window.paint_svg(Bounds::new(o, size(px(s), px(s))), m.icon.path().into(), None, TransformationMatrix::unit(), m.icon_color, cx);
        }
        let Some((text, color)) = &m.label else { continue };
        let mut x = ox + cw * (m.end + 2) as f32;
        let mut y = oy + LINE_H * m.bottom as f32;
        let (family, fs) = match &m.pill {
            Some((_, ui)) => (ui, (FONT_SIZE * 0.85).round()),
            None => (family, FONT_SIZE),
        };
        let mut f = font(family.clone());
        if m.pill.is_some() {
            f.weight = FontWeight::MEDIUM;
        }
        let run = TextRun { len: text.len(), font: f, color: *color, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(SharedString::from(text.clone()), px(fs), &[run], None);
        let Some((bg, _)) = &m.pill else {
            let _ = line.paint(point(px(x), px(y)), px(LINE_H), TextAlign::Left, None, window, cx);
            continue;
        };
        let w = f32::from(line.width) + 2. * PILL_PAD;
        // An inline command has prose after it: its pill goes on the row under its start.
        if let Some(&(_, from, _)) = m.cells.last() {
            (x, y) = ((ox + cw * from as f32).min(right - w).max(ox), y + LINE_H);
        } else if x + w > right {
            continue;
        }
        let h = (fs * 1.3).round() + 2.;
        window.paint_quad(fill(Bounds::new(point(px(x), px(y + (LINE_H - h) / 2.)), size(px(w), px(h))), *bg).corner_radii(px(4.)));
        let _ = line.paint(point(px(x + PILL_PAD), px(y)), px(LINE_H), TextAlign::Left, None, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Bang, Look, Pending, Runs, find};
    use std::time::{Duration, Instant};
    use crate::frame::{Cell, RowData};

    const CMD: [u8; 3] = [180, 150, 230];
    const TEXT: [u8; 3] = [220, 220, 220];

    /// A row `cols` wide: `s` in `TEXT`, from column `from` on in `fg`.
    fn row(s: &str, cols: usize, from: usize, fg: [u8; 3]) -> RowData {
        let mut cells: Vec<Cell> = s.chars().enumerate().map(|(i, ch)| Cell { ch, fg: if i >= from { fg } else { TEXT }, ..Default::default() }).collect();
        cells.resize(cols, Cell { ch: ' ', ..Default::default() });
        RowData { cells, ..Default::default() }
    }

    fn text(s: &str) -> RowData {
        row(s, 60, 0, TEXT)
    }

    fn bang(s: &str) -> RowData {
        row(s, 60, 2, CMD)
    }

    fn input_box() -> Vec<RowData> {
        let rule = "─".repeat(60);
        vec![text(&rule), text("❯ "), text(&rule)]
    }

    #[test]
    fn finds_a_bang_line_in_the_reply() {
        let mut g = vec![text("  To publish, run this in this terminal:"), text(""), bang("  ! gh pr merge 12 --squash"), text(""), text("  Then tell me.")];
        g.extend(input_box());
        let f = find(&g);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].top, f[0].bottom, f[0].end), (2, 2, 27));
        assert_eq!(f[0].cmd, "gh pr merge 12 --squash");
        assert!(f[0].live);
    }

    #[test]
    fn not_other_lines_or_the_input_box() {
        let mut g = vec![text("  !important: read this"), text("! ls at the edge"), text("    ! ls deeper"), text("  ! "), text("  ⎿  ! ls")];
        g.extend(input_box());
        g.push(text("  ! below the box"));
        assert!(find(&g).is_empty());
    }

    #[test]
    fn a_wrapped_command_is_one_line() {
        // Broken at a space: the rows join with one.
        let first = "  ! for t in T735 T827 T701; do node ~/hooks/ledger.mjs $t";
        assert!((53..60).contains(&first.chars().count()));
        let mut g = vec![bang(first), row("    --any-project; done", 60, 4, CMD), text(""), text("  Or add an allow rule.")];
        g.extend(input_box());
        let f = find(&g);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].top, f[0].bottom, f[0].end), (0, 1, 23));
        assert_eq!(f[0].cmd, "for t in T735 T827 T701; do node ~/hooks/ledger.mjs $t --any-project; done");

        // Filled to the edge: cut mid-word, joined without a space.
        let full = "  ! cat /Users/someone/Library/Application/Support/xx/long";
        let n = full.chars().count();
        let g = vec![row(full, n, 2, CMD), row("  -file.txt", n, 2, CMD)];
        assert_eq!(find(&g)[0].cmd, "cat /Users/someone/Library/Application/Support/xx/long-file.txt");
    }

    #[test]
    fn a_line_the_terminal_wrapped_goes_on_in_the_next_row() {
        let mut first = row("  ! gh pr merge 12 --squash --delete-br", 39, 2, CMD);
        first.wrapped = true;
        let g = vec![first, row("anch && git pull", 39, 0, CMD)];
        let f = find(&g);
        assert_eq!((f[0].bottom, f[0].end), (1, 16));
        assert_eq!(f[0].cmd, "gh pr merge 12 --squash --delete-branch && git pull");
    }

    #[test]
    fn a_short_line_or_other_colored_text_doesnt_continue_it() {
        let g = vec![bang("  ! ls -la"), row("    more prose in the command color", 60, 4, CMD)];
        assert_eq!(find(&g)[0].bottom, 0);
        let long = "  ! for t in T735 T827 T701; do node ~/hooks/ledger.mjs $t";
        let g = vec![bang(long), text("    prose after it in the text color")];
        assert_eq!(find(&g)[0].bottom, 0);
    }

    #[test]
    fn lines_above_the_last_prompt_are_old() {
        let mut g = vec![bang("  ! git push"), text(""), text("❯ ok, pushed. now what?"), text(""), bang("  ! gh pr create --fill")];
        g.extend(input_box());
        let f = find(&g);
        assert_eq!(f.iter().map(|b| (b.cmd.as_str(), b.live)).collect::<Vec<_>>(), vec![("git push", false), ("gh pr create --fill", true)]);
    }

    /// A row of prose with `code` in `CMD` after `pre`, then `post` in `TEXT`.
    fn prose(pre: &str, code: &str, post: &str, cols: usize) -> RowData {
        let mut r = row(&format!("{pre}{code}{post}"), cols, 0, TEXT);
        let n = pre.chars().count();
        for c in &mut r.cells[n..n + code.chars().count()] {
            c.fg = CMD;
        }
        r
    }

    #[test]
    fn a_command_inside_a_sentence() {
        let mut g = vec![prose("  - Run them yourself: ", "! for t in T1 T2; do tb task delete $t; done", ", and decline it.", 90)];
        g.push(prose("  Or type ", "! kill 2705", " here, or `", 60));
        g.push(prose("  Or allow ", "tb task delete", " instead.", 60));
        g.extend(input_box());
        let f = find(&g);
        assert_eq!(f.iter().map(|b| b.cmd.as_str()).collect::<Vec<_>>(), vec!["for t in T1 T2; do tb task delete $t; done", "kill 2705"]);
        assert_eq!(f[0].cells, vec![(0, 23, 67)]);
        assert_eq!((f[1].top, f[1].end), (1, 21));
        assert!(f[1].has(12, 1) && !f[1].has(9, 1) && !f[1].has(21, 1) && !f[1].has(12, 0));
    }

    #[test]
    fn not_a_bang_in_the_text_color_or_at_a_rows_start() {
        // "Done! Now" in one color, and a `!` the line's own color starts.
        let g = vec![text("  Done! Now run it."), prose("", "! ls -la", " is old", 60), prose("    ", "! ls", "", 60)];
        assert!(find(&g).is_empty());
    }

    #[test]
    fn an_inline_command_wrapped_onto_the_next_row() {
        let first = prose("  - Run them yourself: ", "! for t in T1091 T1092 T1093", "", 52);
        assert!(super::used(&super::chars(&first)) + 8 >= 52);
        let next = prose("    ", "T1094; do tb task delete $t; done", ", and decline.", 52);
        let f = find(&[first, next]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].cmd, "for t in T1091 T1092 T1093 T1094; do tb task delete $t; done");
        assert_eq!(f[0].cells, vec![(0, 23, 51), (1, 4, 37)]);
    }

    #[test]
    fn a_run_is_queued_until_it_leaves_the_queue_then_sent() {
        let b = |cmd: &str, live| Bang { top: 0, bottom: 0, end: 9, cmd: cmd.into(), live, cells: vec![] };
        let mut r = Runs { found: vec![b("ls", true), b("pwd", false)], ..Default::default() };
        assert_eq!((r.look(0, &[]), r.look(1, &[])), (Look::Live, Look::Old));
        r.hover = Some(0);
        assert_eq!(r.look(0, &[]), Look::Hover);
        // An old line lights up and runs on a click too.
        r.hover = Some(1);
        assert_eq!(r.look(1, &[]), Look::Hover);
        r.hover = None;

        r.pending.insert("ls".into(), Pending { id: Some("q_1".into()), seen: false, at: Instant::now() });
        let q = vec!["q_1".to_string()];
        r.settle(&q);
        assert_eq!(r.look(0, &q), Look::Queued);
        r.settle(&[]);
        assert_eq!(r.look(0, &[]), Look::Sent);
        assert!(r.sent.contains_key("ls") && r.pending.is_empty());

        // One that went straight in, never seen in the queue: sent once the grace is up.
        r.pending.insert("pwd".into(), Pending { id: Some("q_2".into()), seen: false, at: Instant::now() - Duration::from_secs(3) });
        r.settle(&[]);
        assert_eq!(r.look(1, &[]), Look::Sent);
    }
}
