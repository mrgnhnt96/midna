//! File paths in Claude Code's input, shown as chips (design/file-paths/screen.html): a path to
//! a file that exists folds into a chip (its icon and file name) once a space follows it, or at
//! once when midna pasted or dropped it. Claude keeps the real text; midna only draws the box's
//! rows again with each chip in place of its path ([`flow`]), and maps the cursor and clicks
//! between the two.
//!
//! One press crosses a chip (← →) or erases it (⌫ ⌦, with ⌘Z to type it back); midna sends
//! Claude as many as the path has characters. A click opens the chip's menu: a preview, the
//! name, folder, type and size, then Quick Look (space), Edit path (⌘E), Copy path (⌘C),
//! Reveal in Finder and Remove from message (⌫). Edit path shows the path as outlined text
//! until ↩ (done) or esc (cancel, which types the path back as it was). A path midna folded
//! that no longer exists shows a warning chip. Typing a complete path underlines it, with a
//! hint on Claude's bottom rule that a space folds it.
//!
//! The rows show as Claude drew them whenever something works on the real cells: a selection,
//! an erase, IME composing, scrollback, another Mac's terminal, or Codex.

use super::{LINE_H, PAD_X, PAD_Y, TerminalView};
use crate::frame::{Cell, ClientMsg, F_WIDE, RowData};
use crate::icons::Icon;
use crate::term_edit::{self, BoxChars, Pos};
use crate::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What a path in the text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// A file that exists.
    File,
    /// One midna folded before that no longer exists.
    Missing,
    No,
}

/// A path in the input text: characters `a..b`, as typed (`raw`, maybe `\`-escaped or
/// starting `~/`) and as a path.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub a: usize,
    pub b: usize,
    pub raw: String,
    pub path: PathBuf,
    pub missing: bool,
}

impl Span {
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(|| self.raw.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// The folder it's in, ending in `/`.
    pub fn folder(&self) -> String {
        self.path.parent().map_or_else(String::new, |p| {
            let p = p.to_string_lossy();
            if p.ends_with('/') { p.into_owned() } else { format!("{p}/") }
        })
    }
}

/// Characters that can end a sentence or close a bracket right after a path.
fn trailing(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\'' | '"' | '`' | '>')
}

fn starts_path(t: &[char], i: usize) -> bool {
    let first = t[i] == '/' || (t[i] == '~' && t.get(i + 1) == Some(&'/'));
    first && (i == 0 || t[i - 1].is_whitespace() || matches!(t[i - 1], '(' | '"' | '\'' | '`' | '<' | '['))
}

/// A path as the shell would read it: `\x` is `x`, and `~/` is the home folder.
pub fn unescape(raw: &str, home: &Path) -> PathBuf {
    let mut s = String::new();
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            s.extend(it.next());
        } else {
            s.push(c);
        }
    }
    match s.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(s),
    }
}

/// Spaces a path may have unescaped (`/Users/me/Flutter Engineer.docx`), and its longest length.
const MAX_GAPS: usize = 12;
const MAX_LEN: usize = 1024;

/// The paths in `t` that `probe` knows: each starts with `/` or `~/` at the start of a word (or
/// after a quote or bracket). Spaces may be escaped or not, so each possible end is tried,
/// longest first, with and without trailing punctuation.
pub fn find_spans(t: &[char], home: &Path, mut probe: impl FnMut(&str, &Path) -> Probe) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    'scan: while i < t.len() {
        if !starts_path(t, i) {
            i += 1;
            continue;
        }
        let mut ends = vec![];
        let mut j = i;
        let mut whole = true;
        while j < t.len() {
            if j - i >= MAX_LEN {
                whole = false;
                break;
            }
            match t[j] {
                '\n' => break,
                '\\' => j += 1,
                c if c.is_whitespace() => {
                    ends.push(j);
                    if ends.len() >= MAX_GAPS {
                        whole = false;
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        if whole {
            ends.push(j.min(t.len()));
        }
        for &end in ends.iter().rev() {
            let mut cut = end;
            while cut > i + 1 && trailing(t[cut - 1]) {
                cut -= 1;
            }
            for e in if cut == end { vec![end] } else { vec![end, cut] } {
                if e <= i + 1 || t[e - 1] == '/' {
                    continue;
                }
                let raw: String = t[i..e].iter().collect();
                let path = unescape(&raw, home);
                match probe(&raw, &path) {
                    Probe::No => {}
                    p => {
                        out.push(Span { a: i, b: e, raw, path, missing: p == Probe::Missing });
                        i = e;
                        continue 'scan;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Whether a space comes after the path ending at `b` (past any punctuation): the owner has
/// moved on from it, so it folds.
pub fn spaced(t: &[char], b: usize) -> bool {
    let k = b + t[b.min(t.len())..].iter().take_while(|c| trailing(**c)).count();
    t.get(k).is_some_and(|c| c.is_whitespace())
}

/// How many presses of ← or → move from character `a` to `b`: one per character, but one for
/// each of Claude's own chips (`[Image #1]`) on the way.
pub fn presses(t: &[char], a: usize, b: usize) -> usize {
    let (a, b) = (a.min(b), a.max(b).min(t.len()));
    let mut n = 0;
    let mut i = a;
    while i < b {
        match (t[i] == '[').then(|| term_edit::chip_len(&t[i..])).flatten() {
            Some(len) => i += len,
            None => i += 1,
        }
        n += 1;
    }
    n
}

/// A path shown as a chip: characters `a..b`, drawn `w` cells wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub a: usize,
    pub b: usize,
    pub w: u16,
}

/// How wide a chip with this file name is, in cells (icon and padding take three), at most `max`.
pub fn chip_width(name: &str, max: usize) -> u16 {
    (name.chars().count() + 3).clamp(4, 34).min(max.max(4)) as u16
}

/// The box's text laid out again with chips: where each character goes (column, box row), one
/// past the last, and where each chip goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub at: Vec<(u16, u16)>,
    pub chips: Vec<(u16, u16)>,
    pub rows: u16,
}

enum Atom {
    Char(usize),
    Fold(usize),
}

/// Lays `chars` out the way Claude wraps its input (at spaces, `width` cells to a row, the space
/// it wraps at dropped, a word longer than a row cut), with each fold one unbreakable piece.
/// The first row's text starts at column `start`, the others at `indent`. `widths` are the
/// characters' cells.
pub fn flow(chars: &[char], widths: &[u16], folds: &[Fold], start: u16, indent: u16, width: usize) -> Flow {
    let n = chars.len();
    let width = width.max(1);
    let mut at = vec![(0, 0); n + 1];
    let mut chips = vec![(0, 0); folds.len()];
    let (mut cur, mut row) = (0usize, 0u16);
    let place = |cur: usize, row: u16| ((if row == 0 { start } else { indent }) + cur as u16, row);
    let mut i = 0;
    let mut word: Vec<Atom> = vec![];
    let atom_w = |a: &Atom| match a {
        Atom::Char(i) => widths.get(*i).copied().unwrap_or(1) as usize,
        Atom::Fold(k) => folds[*k].w as usize,
    };
    let flush = |word: &mut Vec<Atom>, cur: &mut usize, row: &mut u16, at: &mut Vec<(u16, u16)>, chips: &mut Vec<(u16, u16)>| {
        let ww: usize = word.iter().map(atom_w).sum();
        if *cur > 0 && *cur + ww > width {
            *row += 1;
            *cur = 0;
        }
        for a in word.drain(..) {
            let w = atom_w(&a);
            if *cur > 0 && *cur + w > width {
                *row += 1;
                *cur = 0;
            }
            match a {
                Atom::Char(i) => at[i] = place(*cur, *row),
                Atom::Fold(k) => {
                    chips[k] = place(*cur, *row);
                    for j in folds[k].a..folds[k].b {
                        at[j] = chips[k];
                    }
                }
            }
            *cur += w;
        }
    };
    while i < n {
        if let Some(k) = folds.iter().position(|f| f.a == i) {
            word.push(Atom::Fold(k));
            i = folds[k].b.max(i + 1);
            continue;
        }
        match chars[i] {
            '\n' => {
                flush(&mut word, &mut cur, &mut row, &mut at, &mut chips);
                at[i] = place(cur, row);
                row += 1;
                cur = 0;
            }
            ' ' => {
                flush(&mut word, &mut cur, &mut row, &mut at, &mut chips);
                if cur + 1 > width {
                    row += 1;
                    cur = 0;
                    at[i] = place(0, row);
                } else {
                    at[i] = place(cur, row);
                    cur += 1;
                }
            }
            _ => word.push(Atom::Char(i)),
        }
        i += 1;
    }
    flush(&mut word, &mut cur, &mut row, &mut at, &mut chips);
    at[n] = place(cur, row);
    Flow { at, chips, rows: row + 1 }
}

/// A chip on screen: its span, its first cell (absolute row) and its width.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub span: usize,
    pub at: Pos,
    pub w: u16,
}

/// The input box as shown: Claude's text, the paths in it, which are chips, and the rows
/// drawn in place of the box's (None when nothing folds).
#[derive(Clone, Debug)]
pub struct View {
    pub bx: BoxChars,
    pub spans: Vec<Span>,
    pub chips: Vec<Chip>,
    pub rows: Option<Vec<RowData>>,
    /// Where each character shows (absolute), and one past the last.
    pub at: Vec<Pos>,
    pub cursor: Pos,
    /// A complete path the cursor is at the end of, not yet folded.
    pub typing: Option<usize>,
    /// The path being edited, as characters.
    pub editing: Option<(usize, usize)>,
}

impl View {
    pub fn text(&self) -> Vec<char> {
        self.bx.chars.iter().map(|c| c.0).collect()
    }

    pub fn chip_ending(&self, b: usize) -> Option<&Chip> {
        self.chips.iter().find(|c| self.spans[c.span].b == b)
    }

    pub fn chip_starting(&self, a: usize) -> Option<&Chip> {
        self.chips.iter().find(|c| self.spans[c.span].a == a)
    }

    /// The real cell for a point on the shown rows (cell units), for clicks and drags.
    pub fn real(&self, x: f32, y: f32) -> (f32, f32) {
        if self.rows.is_none() || y < self.bx.top as f32 || y >= self.bx.bottom as f32 + 1. {
            return (x, y);
        }
        let (col, row) = (x.max(0.).floor() as u16, y.floor() as u16);
        let n = self.bx.chars.len();
        let on_row: Vec<usize> = (0..n).filter(|&i| self.at[i].1 == row).collect();
        let Some(&first) = on_row.first() else { return (x, y) };
        let i = on_row.iter().rev().find(|&&i| self.at[i].0 <= col).copied().unwrap_or(first);
        let past = col > self.at[i].0;
        // The character the click lands before.
        let k = if past { i + 1 } else { i };
        let cell = (k..n).find_map(|j| self.bx.chars[j].1).or_else(|| {
            (0..k).rev().find_map(|j| self.bx.chars[j].1.map(|(x, y)| (x + 1, y)))
        });
        match cell {
            Some((cx, cy)) => (cx as f32 + x.fract(), cy as f32 + y.fract()),
            None => (x, y),
        }
    }

    /// The cells characters `a..b` show on, a run per row: (row, first col, end col).
    pub fn runs(&self, a: usize, b: usize, widths: impl Fn(usize) -> u16) -> Vec<(u16, u16, u16)> {
        let mut out: Vec<(u16, u16, u16)> = vec![];
        for i in a..b.min(self.bx.chars.len()) {
            let (x, y) = self.at[i];
            let w = widths(i);
            match out.last_mut() {
                Some(r) if r.0 == y && x <= r.2 + 1 => r.2 = r.2.max(x + w),
                _ => out.push((y, x, x + w)),
            }
        }
        out
    }
}

/// A character's cells on screen.
fn cell_width(grid: &[RowData], at: Option<Pos>) -> u16 {
    at.and_then(|(x, y)| grid.get(y as usize)?.cells.get(x as usize)).map_or(1, |c| if c.flags & F_WIDE != 0 { 2 } else { 1 })
}

/// The box's rows drawn with the text laid out as `flow` says: Claude's cells moved to their
/// new places, blanks where chips go (they're drawn over), blank rows where it ends sooner.
pub fn draw_rows(grid: &[RowData], bx: &BoxChars, fl: &Flow, folds: &[Fold]) -> Vec<RowData> {
    let mut rows: Vec<RowData> = (bx.top..=bx.bottom)
        .map(|y| {
            let mut r = grid[y as usize].clone();
            let blank = r.cells.last().map_or(Cell { ch: ' ', fg: [0; 3], bg: [0; 3], flags: 0 }, |c| Cell { ch: ' ', flags: 0, ..*c });
            let keep = if y == bx.top { bx.start } else { term_edit::AGENT_INDENT } as usize;
            for c in r.cells.iter_mut().skip(keep) {
                *c = blank;
            }
            r.extras.retain(|e| (e.0 as usize) < keep);
            r
        })
        .collect();
    let folded = |i: usize| folds.iter().any(|f| f.a <= i && i < f.b);
    for (i, (_, src)) in bx.chars.iter().enumerate() {
        let (Some((sx, sy)), false) = (*src, folded(i)) else { continue };
        let (dx, dy) = fl.at[i];
        let (Some(from), Some(to)) = (grid.get(sy as usize), rows.get_mut(dy as usize)) else { continue };
        let w = cell_width(grid, *src) as usize;
        for k in 0..w {
            if let (Some(c), Some(d)) = (from.cells.get(sx as usize + k), to.cells.get_mut(dx as usize + k)) {
                *d = *c;
            }
        }
        if let Some(e) = from.extras.iter().find(|e| e.0 == sx) {
            to.extras.push((dx, e.1.clone()));
        }
    }
    rows
}

/// Builds the view of the box around `cursor`, with `probe` telling paths apart. `fold` says
/// which span folds; `editing` is the range being edited, which never does.
pub fn view(grid: &[RowData], cursor: Pos, home: &Path, probe: impl FnMut(&str, &Path) -> Probe, fold: impl Fn(&Span, &[char]) -> bool, editing: Option<(usize, usize)>) -> Option<View> {
    let bx = term_edit::box_chars(grid, cursor)?;
    let text: Vec<char> = bx.chars.iter().map(|c| c.0).collect();
    let spans = find_spans(&text, home, probe);
    let c = bx.cursor;
    let overlaps_edit = |s: &Span| editing.is_some_and(|(a, b)| s.a < b.max(a + 1) && a < s.b);
    let width = bx.width;
    let mut folds = vec![];
    let mut which = vec![];
    for (k, s) in spans.iter().enumerate() {
        if overlaps_edit(s) || (s.a < c && c < s.b) || !(fold(s, &text) || spaced(&text, s.b)) {
            continue;
        }
        folds.push(Fold { a: s.a, b: s.b, w: chip_width(&s.name(), width) });
        which.push(k);
    }
    let typing = spans.iter().position(|s| s.b == c && !s.missing && !overlaps_edit(s) && !which.iter().any(|&k| spans[k].b == c));
    let ident = |bx: &BoxChars| {
        let n = bx.chars.len();
        let mut at: Vec<Pos> = vec![(0, 0); n + 1];
        let mut last = (bx.start, bx.top);
        for i in 0..=n {
            at[i] = match bx.chars.get(i).and_then(|c| c.1) {
                Some(p) => p,
                None if i == bx.cursor => cursor,
                None => last,
            };
            last = (at[i].0 + 1, at[i].1);
        }
        at
    };
    if folds.is_empty() {
        let at = ident(&bx);
        return Some(View { bx, spans, chips: vec![], rows: None, at, cursor, typing, editing });
    }
    let widths: Vec<u16> = bx.chars.iter().map(|c| cell_width(grid, c.1)).collect();
    let fl = flow(&text, &widths, &folds, bx.start, term_edit::AGENT_INDENT, width);
    if fl.rows > bx.bottom - bx.top + 1 {
        let at = ident(&bx);
        return Some(View { bx, spans, chips: vec![], rows: None, at, cursor, typing, editing });
    }
    let rows = draw_rows(grid, &bx, &fl, &folds);
    let at: Vec<Pos> = fl.at.iter().map(|&(x, y)| (x, bx.top + y)).collect();
    let chips = which.iter().zip(&fl.chips).zip(&folds).map(|((&span, &(x, y)), f)| Chip { span, at: (x, bx.top + y), w: f.w }).collect();
    let cur = at[c.min(at.len() - 1)];
    Some(View { bx, spans, chips, rows: Some(rows), at, cursor: cur, typing, editing })
}

/// What the chip menu can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    QuickLook,
    Edit,
    Copy,
    Reveal,
    Remove,
}

impl Act {
    fn label(self) -> &'static str {
        match self {
            Act::QuickLook => "Quick Look",
            Act::Edit => "Edit path",
            Act::Copy => "Copy path",
            Act::Reveal => "Reveal in Finder",
            Act::Remove => "Remove from message",
        }
    }

    fn keys(self) -> &'static str {
        match self {
            Act::QuickLook => "space",
            Act::Edit => "⌘E",
            Act::Copy => "⌘C",
            Act::Reveal => "",
            Act::Remove => "⌫",
        }
    }
}

/// The menu's items: the last one is Remove, under a divider.
pub fn acts(missing: bool) -> &'static [Act] {
    if missing { &[Act::Edit, Act::Copy, Act::Remove] } else { &[Act::QuickLook, Act::Edit, Act::Copy, Act::Reveal, Act::Remove] }
}

/// A file's size as the Finder writes it: `48 KB`, `1.2 MB`.
pub fn size_text(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} bytes");
    }
    let mut v = n as f64 / 1000.;
    let mut u = 0;
    while v >= 1000. && u < UNITS.len() - 1 {
        v /= 1000.;
        u += 1;
    }
    if v < 10. && u > 0 { format!("{v:.1} {}", UNITS[u]) } else { format!("{v:.0} {}", UNITS[u]) }
}

/// What the menu shows about a file, loaded in the background when it opens.
#[derive(Clone, Debug, Default)]
pub(super) struct Meta {
    kind: Option<String>,
    size: Option<u64>,
    thumb: Option<PathBuf>,
}

fn load_meta(path: &Path) -> Meta {
    let size = std::fs::metadata(path).ok().map(|m| m.len());
    let kind = std::process::Command::new("/usr/bin/mdls")
        .args(["-name", "kMDItemKind", "-raw"])
        .arg(path)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|k| !k.is_empty() && k != "(null)");
    let dir = std::env::temp_dir().join("midna-path-chips").join(format!("{:x}", fxhash(&path.to_string_lossy())));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", "200", "-o"])
        .arg(&dir)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let thumb = path.file_name().map(|n| dir.join(format!("{}.png", n.to_string_lossy()))).filter(|p| p.is_file());
    Meta { kind, size, thumb }
}

fn fxhash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The open menu: which path, and the selected item.
pub(super) struct Menu {
    raw: String,
    sel: usize,
}

/// Edit path: the path's first character and how much text follows it, so its end can move
/// as the owner types; and the path as it was, for esc.
pub(super) struct Edit {
    a: usize,
    after: usize,
    original: String,
    /// Since when the cursor has been off the path (or the box gone): the edit ends after
    /// [`LEAVE_FOR`], so a frame Claude is still drawing doesn't end it.
    left: Option<Instant>,
}

/// How long the cursor stays off the path being edited before the edit ends.
pub(super) const LEAVE_FOR: Duration = Duration::from_millis(300);

/// A chip ⌫ just erased: ⌘Z types it back where it was.
pub(super) struct Removed {
    raw: String,
    name: String,
    a: usize,
    at: Instant,
}

/// How long ⌘Z can type back a removed chip (and its hint shows).
const UNDO_FOR: Duration = Duration::from_secs(8);
/// How long a file's existence is trusted before it's checked again.
const STAT_FOR: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct PathChips {
    /// The box as last drawn.
    pub view: Option<View>,
    stat: HashMap<String, (Instant, bool)>,
    /// Paths that have folded, so a missing one still shows (as a warning).
    seen: HashSet<String>,
    /// Paths midna pasted or dropped, or an edit finished: they fold with no space after them.
    fold: HashSet<String>,
    menu: Option<Menu>,
    edit: Option<Edit>,
    removed: Option<Removed>,
    meta: HashMap<PathBuf, Option<Meta>>,
    /// What the box shows once Claude has the keys midna just sent for a chip (its text and
    /// cursor), and when they went.
    expect: Option<(Vec<char>, usize, Instant)>,
    /// ← → ⌫ ⌦ pressed before it shows that: they act on it once it does, in order.
    queued: VecDeque<Keystroke>,
    /// The cursor just left the path being edited: a render after [`LEAVE_FOR`] ends the edit.
    pub(super) wake: bool,
}

/// How long midna waits for Claude to show what a chip's keys did before it acts on the box
/// as it is.
const CATCH_UP: Duration = Duration::from_millis(600);

/// The text with characters `a..b` replaced by `with`.
fn spliced(t: &[char], a: usize, b: usize, with: &str) -> Vec<char> {
    t[..a].iter().copied().chain(with.chars()).chain(t[b..].iter().copied()).collect()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

impl TerminalView {
    /// Whether chips show here now: Claude Code on this Mac, at the live screen, with nothing
    /// working on the real cells. Only on macOS: [`find_spans`] reads `/` paths, and the menu
    /// uses Quick Look and Finder. Elsewhere a path stays the text it is.
    fn chips_on(&self) -> bool {
        cfg!(target_os = "macos")
            && self.agent_kind() == Some("claude")
            && self.backend.mac().is_none()
            && self.live_cursor().is_some()
            && self.ext.selection.is_empty()
            && self.kbd_sel.is_none()
            && self.long_sel.is_none()
            && self.erasing.is_none()
            && self.marked.is_none()
    }

    /// The box as it shows now ([`view`]).
    pub(super) fn chip_view(&mut self) -> Option<View> {
        if !self.chips_on() {
            return None;
        }
        let cursor = self.live_cursor()?;
        let grid = self.grid.clone();
        let pc = &mut self.path_chips;
        if pc.stat.len() > 4096 {
            pc.stat.clear();
        }
        let now = Instant::now();
        let (stat, seen, fold) = (&mut pc.stat, &pc.seen, &pc.fold);
        let probe = |raw: &str, path: &Path| {
            let ok = match stat.get(raw) {
                Some((t, ok)) if now.duration_since(*t) < STAT_FOR => *ok,
                _ => {
                    let ok = path.is_file();
                    stat.insert(raw.to_string(), (now, ok));
                    ok
                }
            };
            if ok {
                Probe::File
            } else if seen.contains(raw) {
                Probe::Missing
            } else {
                Probe::No
            }
        };
        let editing = pc.edit.as_ref().map(|e| (e.a, e.after));
        let bx_len = term_edit::box_chars(&grid, cursor).map(|b| b.chars.len());
        let editing = editing.and_then(|(a, after)| Some((a, bx_len?.checked_sub(after)?)));
        let v = view(&grid, cursor, &home(), probe, |s, _| fold.contains(&s.raw), editing.filter(|&(a, e)| a <= e));
        if let Some(v) = &v {
            for c in &v.chips {
                let s = &v.spans[c.span];
                if !s.missing {
                    pc.seen.insert(s.raw.clone());
                }
            }
        }
        // The edit ends once the cursor has left the path (or the box has gone) for a moment.
        let off = match (&v, editing) {
            (Some(v), Some((a, e))) => a > e || v.bx.cursor < a || v.bx.cursor > e,
            _ => true,
        };
        if let Some(ed) = pc.edit.as_mut() {
            match ed.left {
                _ if !off => ed.left = None,
                None => {
                    ed.left = Some(now);
                    pc.wake = true;
                }
                Some(t) if now.duration_since(t) >= LEAVE_FOR => {
                    pc.edit = None;
                    if let (Some(v), Some((a, e))) = (&v, editing) {
                        pc.fold.insert(v.text()[a.min(e)..e].iter().collect());
                    }
                }
                Some(_) => {}
            }
        }
        v
    }

    /// A pasted or dropped path folds even with nothing after it.
    pub(super) fn chip_pasted(&mut self, text: &str) {
        let t = text.trim();
        if (t.starts_with('/') || t.starts_with("~/")) && !t.contains('\n') && t.len() < MAX_LEN {
            self.path_chips.fold.insert(t.to_string());
        }
    }

    fn chip_presses(&mut self, key: &'static str, n: usize) {
        for _ in 0..n {
            self.arrow(key);
        }
        self.typed();
    }

    /// Types `text` into Claude as keys (a paste of an image's path would turn into an image).
    fn chip_type(&mut self, text: &str) {
        self.send(text.as_bytes());
    }

    /// Expects the box to show `text` with the cursor at `cursor` once Claude has the keys
    /// just sent.
    fn chip_expect(&mut self, text: Vec<char>, cursor: usize) {
        self.path_chips.expect = Some((text, cursor, Instant::now()));
    }

    /// Whether Claude has yet to show what the last chip's keys did (`v`: the box now).
    fn chip_waiting(&mut self, v: Option<&View>) -> bool {
        let Some((t, c, at)) = &self.path_chips.expect else { return false };
        if at.elapsed() >= CATCH_UP || v.is_some_and(|v| v.bx.cursor == *c && v.text() == *t) {
            self.path_chips.expect = None;
            return false;
        }
        true
    }

    /// Plays the keys held for Claude to catch up, while it has.
    pub(super) fn chip_pump(&mut self, cx: &mut Context<Self>) {
        while !self.path_chips.queued.is_empty() {
            let v = self.chip_view();
            if self.chip_waiting(v.as_ref()) {
                return;
            }
            let Some(ks) = self.path_chips.queued.pop_front() else { return };
            let handled = v.is_some_and(|v| self.chip_key_now(&ks, &v, cx));
            if !handled && let Some(k) = super::key_msg_now(&ks, false) {
                self.deliver(ClientMsg::Key(k));
            }
        }
    }

    /// Sends the held keys as they are, ahead of a key that isn't a chip's.
    fn chip_flush(&mut self) {
        for ks in std::mem::take(&mut self.path_chips.queued) {
            if let Some(k) = super::key_msg_now(&ks, false) {
                self.deliver(ClientMsg::Key(k));
            }
        }
    }

    /// Keys for the chips: the menu's, then Edit path's ↩ and esc, then ← → ⌫ ⌦ ⌘E ⌘Z at a
    /// chip. True when handled. A ← → ⌫ ⌦ pressed before Claude shows what the last one did
    /// waits for it, so it acts where the cursor will be.
    pub(super) fn path_chip_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.path_chips.menu.is_some() {
            return self.chip_menu_key(ks, cx);
        }
        let m = &ks.modifiers;
        let plain = !m.platform && !m.control && !m.alt && !m.shift && !m.function;
        let cmd = m.platform && !m.control && !m.alt && !m.shift;
        let held = plain && matches!(ks.key.as_str(), "left" | "right" | "backspace" | "delete");
        if held && (!self.path_chips.queued.is_empty() || self.path_chips.expect.is_some()) {
            let v = self.chip_view();
            if !self.path_chips.queued.is_empty() || self.chip_waiting(v.as_ref()) {
                self.path_chips.queued.push_back(ks.clone());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(CATCH_UP).await;
                    let _ = this.update(cx, |t, cx| t.chip_pump(cx));
                })
                .detach();
                self.chip_pump(cx);
                return true;
            }
        }
        self.chip_flush();
        if !(plain || cmd) {
            return false;
        }
        let Some(v) = self.chip_view() else { return false };
        if self.chip_waiting(Some(&v)) {
            return false;
        }
        self.chip_key_now(ks, &v, cx)
    }

    /// A shortcut the app binds that the chips take when it's theirs: ⌘E at a chip or in its
    /// menu (otherwise it edits the images added), ⌘C in a chip's menu.
    pub(super) fn chip_shortcut(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        self.find.is_none() && Keystroke::parse(key).is_ok_and(|ks| self.path_chip_key(&ks, cx))
    }

    /// A key at the box `v`, which shows what every earlier key did.
    fn chip_key_now(&mut self, ks: &Keystroke, v: &View, cx: &mut Context<Self>) -> bool {
        let m = &ks.modifiers;
        let plain = !m.platform && !m.control && !m.alt && !m.shift && !m.function;
        let text = v.text();
        if let Some((a, e)) = v.editing {
            return match ks.key.as_str() {
                "enter" if plain => {
                    let now: String = v.text()[a..e].iter().collect();
                    self.path_chips.fold.insert(now);
                    self.path_chips.edit = None;
                    cx.notify();
                    true
                }
                "escape" if plain => {
                    let Some(ed) = self.path_chips.edit.take() else { return false };
                    let c = v.bx.cursor;
                    self.chip_presses("right", e.saturating_sub(c));
                    self.chip_presses("backspace", e - a);
                    self.chip_type(&ed.original);
                    self.chip_expect(spliced(&text, a, e, &ed.original), a + ed.original.chars().count());
                    self.path_chips.fold.insert(ed.original);
                    cx.notify();
                    true
                }
                _ => false,
            };
        }
        let c = v.bx.cursor;
        let ending = v.chip_ending(c).map(|ch| v.spans[ch.span].clone());
        let starting = v.chip_starting(c).map(|ch| v.spans[ch.span].clone());
        match (ks.key.as_str(), plain, ending, starting) {
            ("left", true, Some(s), _) => {
                self.chip_presses("left", s.b - s.a);
                self.chip_expect(text, s.a);
            }
            ("right", true, _, Some(s)) => {
                self.chip_presses("right", s.b - s.a);
                self.chip_expect(text, s.b);
            }
            ("backspace", true, Some(s), _) => self.chip_remove(s, v, cx),
            ("delete", true, _, Some(s)) => {
                self.chip_presses("delete", s.b - s.a);
                self.chip_expect(spliced(&text, s.a, s.b, ""), s.a);
                self.chip_removed(&s, cx);
            }
            ("e", false, e, s) if e.is_some() || s.is_some() => self.chip_edit(e.or(s).unwrap(), v, cx),
            ("z", false, ..) => {
                let Some(r) = self.path_chips.removed.as_ref().filter(|r| r.a == c && r.at.elapsed() < UNDO_FOR) else { return false };
                let raw = r.raw.clone();
                self.path_chips.removed = None;
                self.path_chips.fold.insert(raw.clone());
                self.chip_type(&raw);
                self.chip_expect(spliced(&text, c, c, &raw), c + raw.chars().count());
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Moves the cursor to the end of `s` and erases it.
    fn chip_remove(&mut self, s: Span, v: &View, cx: &mut Context<Self>) {
        self.chip_move_to(s.b, v);
        self.chip_presses("backspace", s.b - s.a);
        self.chip_expect(spliced(&v.text(), s.a, s.b, ""), s.a);
        self.chip_removed(&s, cx);
    }

    fn chip_removed(&mut self, s: &Span, cx: &mut Context<Self>) {
        self.path_chips.removed = Some(Removed { raw: s.raw.clone(), name: s.name(), a: s.a, at: Instant::now() });
        self.redo.clear();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Arrows from the cursor to character `to`.
    fn chip_move_to(&mut self, to: usize, v: &View) {
        let (c, t) = (v.bx.cursor, v.text());
        let n = presses(&t, c, to);
        self.chip_presses(if to < c { "left" } else { "right" }, n);
    }

    /// Edit path: the cursor goes to the path's end and it shows as outlined text.
    fn chip_edit(&mut self, s: Span, v: &View, cx: &mut Context<Self>) {
        self.chip_move_to(s.b, v);
        self.chip_expect(v.text(), s.b);
        self.path_chips.fold.remove(&s.raw);
        self.path_chips.edit = Some(Edit { a: s.a, after: v.bx.chars.len() - s.b, original: s.raw, left: None });
        cx.notify();
    }

    /// The menu of the chip for `raw`, opened by a click on it.
    fn chip_menu_open(&mut self, raw: String, path: PathBuf, missing: bool, cx: &mut Context<Self>) {
        self.link_menu_close(cx);
        if self.path_chips.menu.as_ref().is_some_and(|m| m.raw == raw) {
            self.path_chips.menu = None;
            cx.notify();
            return;
        }
        self.path_chips.menu = Some(Menu { raw, sel: 0 });
        if !missing && !self.path_chips.meta.contains_key(&path) {
            self.path_chips.meta.insert(path.clone(), None);
            cx.spawn(async move |this, cx| {
                let p = path.clone();
                let meta = cx.background_executor().spawn(async move { load_meta(&p) }).await;
                let _ = this.update(cx, |t, cx| {
                    t.path_chips.meta.insert(path, Some(meta));
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn chip_menu_close(&mut self, cx: &mut Context<Self>) {
        if self.path_chips.menu.take().is_some() {
            cx.notify();
        }
    }

    /// The open menu's chip, from the box as last drawn.
    fn chip_menu_span(&self) -> Option<(Span, View)> {
        let m = self.path_chips.menu.as_ref()?;
        let v = self.path_chips.view.clone()?;
        let s = v.chips.iter().map(|c| &v.spans[c.span]).find(|s| s.raw == m.raw)?.clone();
        Some((s, v))
    }

    fn chip_menu_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some((s, _)) = self.chip_menu_span() else {
            self.chip_menu_close(cx);
            return false;
        };
        let items = acts(s.missing);
        let n = items.len();
        let Some(m) = self.path_chips.menu.as_mut() else { return false };
        let mods = &ks.modifiers;
        let plain = !mods.platform && !mods.control && !mods.alt && !mods.shift;
        let cmd = mods.platform && !mods.control && !mods.alt && !mods.shift;
        let act = match ks.key.as_str() {
            "up" if plain => {
                m.sel = (m.sel + n - 1) % n;
                None
            }
            "tab" if mods.shift && !mods.platform => {
                m.sel = (m.sel + n - 1) % n;
                None
            }
            "down" | "tab" if plain => {
                m.sel = (m.sel + 1) % n;
                None
            }
            "enter" if plain => Some(items[m.sel]),
            "escape" => {
                self.chip_menu_close(cx);
                return true;
            }
            "space" if plain && !s.missing => Some(Act::QuickLook),
            "e" if cmd => Some(Act::Edit),
            "c" if cmd => Some(Act::Copy),
            "backspace" | "delete" if plain => Some(Act::Remove),
            _ => {
                self.chip_menu_close(cx);
                return false;
            }
        };
        if let Some(a) = act {
            self.chip_menu_run(a, cx);
        }
        cx.notify();
        true
    }

    fn chip_menu_run(&mut self, act: Act, cx: &mut Context<Self>) {
        let Some((s, _)) = self.chip_menu_span() else { return self.chip_menu_close(cx) };
        self.path_chips.menu = None;
        let debug = crate::dev::var_os("MIDNA_DEBUG_TERM").is_some();
        match act {
            Act::QuickLook => {
                if debug {
                    eprintln!("midna-app debug-term: pathchip quicklook {}", s.path.display());
                } else {
                    let _ = std::process::Command::new("/usr/bin/qlmanage").arg("-p").arg(&s.path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
                }
            }
            Act::Copy => {
                let text = s.path.to_string_lossy().into_owned();
                if debug {
                    eprintln!("midna-app debug-term: pathchip copied {text}");
                } else {
                    crate::clipboard::write_text(cx, text);
                }
                crate::sounds::play("copied");
            }
            Act::Reveal => {
                if !debug {
                    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&s.path).spawn();
                }
            }
            // The keys go from the box as it is now, which the menu may have sat over a while.
            Act::Edit | Act::Remove => {
                let Some(v) = self.chip_view() else { return };
                let Some(s) = v.chips.iter().map(|c| &v.spans[c.span]).find(|x| x.raw == s.raw).cloned() else { return };
                if act == Act::Edit {
                    self.chip_edit(s, &v, cx);
                } else {
                    self.chip_remove(s, &v, cx);
                }
            }
        }
        cx.notify();
    }

    /// The chips, the cursor at a chip's left edge, the typing underline or edit outline, and
    /// the hint on Claude's bottom rule, drawn over the canvas (`tuck`: how far it's shifted up).
    pub(super) fn render_path_chips(&mut self, theme: &Theme, tuck: f32, cursor_shown: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(v) = self.path_chips.view.clone() else {
            self.path_chips.menu = None;
            return vec![];
        };
        let cw = self.cell_w;
        let mut out = vec![];
        let x_of = |col: u16| PAD_X + cw * col as f32;
        let y_of = |row: u16| PAD_Y + LINE_H * row as f32 - tuck;
        let open = self.path_chips.menu.as_ref().map(|m| m.raw.clone());
        let widths = |i: usize| cell_width(&self.grid, v.bx.chars.get(i).and_then(|c| c.1));
        // The typed path's dotted underline, or the edited path's outline.
        if let Some(k) = v.typing {
            let s = &v.spans[k];
            for (row, a, b) in v.runs(s.a, s.b, widths) {
                let dots = (((b - a) as f32 * cw) / 4.).floor() as usize;
                let mut line = div().absolute().left(px(x_of(a))).top(px(y_of(row) + LINE_H - 3.)).h(px(1.5)).flex().gap(px(2.));
                for _ in 0..dots {
                    line = line.child(div().w(px(2.)).h(px(1.5)).bg(theme.work.opacity(0.8)));
                }
                out.push(line.into_any_element());
            }
        }
        if let Some((a, e)) = v.editing {
            for (row, x0, x1) in v.runs(a, e, widths) {
                out.push(
                    div()
                        .absolute()
                        .left(px(x_of(x0) - 3.))
                        .top(px(y_of(row) + 1.))
                        .w(px(cw * (x1 - x0) as f32 + 6.))
                        .h(px(LINE_H - 2.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(theme.work.opacity(0.55))
                        .bg(theme.work.opacity(0.13))
                        .into_any_element(),
                );
            }
        }
        let mut menu_at = None;
        for (i, ch) in v.chips.iter().enumerate() {
            let s = v.spans[ch.span].clone();
            let tint = if s.missing { theme.need } else { theme.work };
            let is_open = open.as_deref() == Some(&s.raw);
            let (x, y) = (x_of(ch.at.0) + 1., y_of(ch.at.1) + 1.);
            let w = cw * ch.w as f32 - 2.;
            if is_open {
                menu_at = Some((s.clone(), x, y, w));
            }
            let (raw, path, missing) = (s.raw.clone(), s.path.clone(), s.missing);
            let hover_bg = theme.raised.blend(tint.opacity(0.22));
            let ring = if missing { theme.need } else { theme.accent };
            out.push(
                div()
                    .id(("path-chip", i))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(LINE_H - 2.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .pl(px(5.))
                    .pr(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(tint.opacity(if s.missing { 0.6 } else { 0.55 }))
                    .bg(theme.raised.blend(tint.opacity(if s.missing { 0.12 } else { 0.13 })))
                    .hover(move |d| d.bg(hover_bg))
                    .when(is_open, |d| d.shadow(vec![BoxShadow { color: ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false }]))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if s.missing { theme.need } else { theme.fg })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |t, _, window, cx| {
                        cx.stop_propagation();
                        t.focus.focus(window, cx);
                        t.chip_menu_open(raw.clone(), path.clone(), missing, cx);
                    }))
                    .child(if s.missing { Icon::Warning.el(12., tint) } else { Icon::File.el(12., tint) })
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(s.name()))
                    .into_any_element(),
            );
            // The cursor before a chip: a bar at its left edge.
            if cursor_shown && v.cursor == ch.at && v.bx.cursor == s.a {
                out.push(div().absolute().left(px(x - 2.)).top(px(y + 1.)).w(px(1.5)).h(px(LINE_H - 4.)).bg(theme.fg.opacity(0.8)).into_any_element());
            }
        }
        if open.is_some() && menu_at.is_none() {
            self.path_chips.menu = None;
        }
        out.extend(self.render_chip_hint(theme, &v, y_of(v.bx.bottom + 1), cx));
        out.extend(menu_at.and_then(|(s, x, y, w)| self.render_chip_menu(theme, &s, x, y, w, cx)));
        out
    }

    /// The hint on Claude's bottom rule: what a space does, Edit path's keys, or Undo.
    fn render_chip_hint(&self, theme: &Theme, v: &View, y: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pill = || {
            div()
                .absolute()
                .right(px(PAD_X))
                .top(px(y + 1.))
                .h(px(LINE_H - 2.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(theme.line)
                .bg(theme.raised)
                .text_size(px(11.))
                .text_color(theme.dim)
                .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.18), offset: point(px(0.), px(4.)), blur_radius: px(12.), spread_radius: px(0.), inset: false }])
        };
        let b = |s: String| div().font_weight(FontWeight::SEMIBOLD).text_color(theme.fg).child(s);
        if v.editing.is_some() {
            return Some(pill().child("Editing path · ↩ done · esc cancel").into_any_element());
        }
        if let Some(r) = self.path_chips.removed.as_ref().filter(|r| r.at.elapsed() < UNDO_FOR && r.a == v.bx.cursor) {
            return Some(
                pill()
                    .pl(px(9.))
                    .pr(px(3.))
                    .gap(px(8.))
                    .child(div().flex().gap(px(4.)).child("Removed").child(b(r.name.clone())))
                    .child(
                        div()
                            .id("path-chip-undo")
                            .px(px(6.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_color(theme.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(|d| d.bg(theme.accent.opacity(0.15)))
                            .on_mouse_down(MouseButton::Left, cx.listener(|t, _, window, cx| {
                                cx.stop_propagation();
                                t.focus.focus(window, cx);
                                if let Some(r) = t.path_chips.removed.take() {
                                    t.path_chips.fold.insert(r.raw.clone());
                                    t.chip_type(&r.raw);
                                    cx.notify();
                                }
                            }))
                            .child("Undo ⌘Z"),
                    )
                    .into_any_element(),
            );
        }
        let s = &v.spans[v.typing?];
        Some(pill().child(Icon::File.el(11., theme.work)).child("A space folds").child(b(s.name())).child("into a chip").into_any_element())
    }

    fn render_chip_menu(&self, theme: &Theme, s: &Span, x: f32, y: f32, w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.path_chips.menu.as_ref()?;
        let bounds = self.bounds.get()?;
        let origin = bounds.origin;
        let tuck = if self.hides_top_row() { LINE_H } else { 0. };
        // `x`, `y` are in the pane; the canvas's bounds sit `tuck` above it.
        let (wx, wy) = (origin.x + px(x), origin.y + px(y + tuck));
        // Above the chip or below it, whichever has room; the preview only where it fits.
        let up = f32::from(wy) - 8.;
        let down = f32::from(origin.y + bounds.size.height) - f32::from(wy) - LINE_H;
        let above = up >= 330. || up > down;
        let thumb = (if above { up } else { down }) >= 330.;
        let meta = self.path_chips.meta.get(&s.path).cloned().flatten();
        let mut info = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
        if s.missing {
            info = info
                .child(div().flex().gap(px(4.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(div().text_color(theme.need).child("File not found")).child(div().text_color(theme.fg).child(format!("· {}", s.name()))))
                .child(div().text_size(px(11.)).font_family(theme.mono_font.clone()).text_color(theme.dim).child(s.folder()))
                .child(div().mt(px(2.)).text_size(px(12.)).text_color(theme.dim).child("It was moved or deleted after you added it. Claude would get a path that doesn’t exist."));
        } else {
            let mut facts = vec![];
            if let Some(k) = meta.as_ref().and_then(|m| m.kind.clone()) {
                facts.push(k);
            }
            if let Some(n) = meta.as_ref().and_then(|m| m.size).or_else(|| std::fs::metadata(&s.path).ok().map(|m| m.len())) {
                facts.push(size_text(n));
            }
            info = info
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.fg).child(s.name()))
                .child(div().text_size(px(11.)).font_family(theme.mono_font.clone()).text_color(theme.dim).child(s.folder()))
                .when(!facts.is_empty(), |d| d.child(div().mt(px(2.)).text_size(px(12.)).text_color(theme.dim).child(facts.join(" · "))));
        }
        let preview = (thumb && !s.missing).then(|| {
            let inner = match meta.as_ref().and_then(|m| m.thumb.clone()) {
                Some(p) => img(p).w(px(74.)).h(px(96.)).into_any_element(),
                None => Icon::File.el(24., theme.work).into_any_element(),
            };
            div()
                .id("path-chip-thumb")
                .flex_none()
                .w(px(76.))
                .h(px(98.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(theme.line)
                .bg(theme.panel)
                .overflow_hidden()
                .cursor_pointer()
                .hover(|d| d.border_color(theme.accent))
                .tooltip(crate::ui::header::tip("Quick Look (space)"))
                .on_click(cx.listener(|t, _, _, cx| t.chip_menu_run(Act::QuickLook, cx)))
                .child(inner)
        });
        let head = div().flex().items_start().gap(px(12.)).p(px(8.)).children(preview).child(info);
        let mut menu = div()
            .id("path-chip-menu")
            .occlude()
            .w(px(360.))
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme.line)
            .bg(theme.raised)
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.35), offset: point(px(0.), px(10.)), blur_radius: px(30.), spread_radius: px(0.), inset: false }])
            .on_mouse_down_out(cx.listener(|t, _, _, cx| t.chip_menu_close(cx)))
            .child(head)
            .child(div().h(px(1.)).mb(px(4.)).bg(theme.line));
        let items = acts(s.missing);
        for (i, act) in items.iter().copied().enumerate() {
            let on = i == m.sel;
            let danger = act == Act::Remove;
            if danger {
                menu = menu.child(div().h(px(1.)).my(px(4.)).bg(theme.line));
            }
            menu = menu.child(
                div()
                    .id(("path-chip-item", i))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .text_color(if danger { theme.need } else { theme.fg })
                    .when(on, |d| d.bg(theme.accent.opacity(0.18)))
                    .on_mouse_move(cx.listener(move |t, _, _, cx| {
                        if let Some(m) = t.path_chips.menu.as_mut()
                            && m.sel != i
                        {
                            m.sel = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |t, _, _, cx| t.chip_menu_run(act, cx)))
                    .child(div().flex_1().child(act.label()))
                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).font_family(theme.mono_font.clone()).text_color(theme.dim).child(act.keys())),
            );
        }
        let at = if above { point(wx, wy - px(6.)) } else { point(wx, wy + px(LINE_H + 4.)) };
        let _ = w;
        Some(deferred(anchored().anchor(if above { Anchor::BottomLeft } else { Anchor::TopLeft }).position(at).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui's `test` comes in with `super::*`; these are plain tests.
    use core::prelude::v1::test;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn spans(s: &str, files: &[&str]) -> Vec<(usize, usize, String)> {
        let home = Path::new("/Users/me");
        find_spans(&chars(s), home, |_, p| if files.iter().any(|f| Path::new(f) == p) { Probe::File } else { Probe::No })
            .into_iter()
            .map(|s| (s.a, s.b, s.raw))
            .collect()
    }

    #[test]
    fn finds_paths_with_escaped_and_plain_spaces() {
        let f = "/Users/me/Flutter Engineer.docx";
        assert_eq!(spans("look at /Users/me/Flutter\\ Engineer.docx please", &[f]), vec![(8, 40, "/Users/me/Flutter\\ Engineer.docx".into())]);
        assert_eq!(spans("look at /Users/me/Flutter Engineer.docx please", &[f]), vec![(8, 39, f.into())]);
        assert_eq!(spans("~/Flutter Engineer.docx", &[f]), vec![(0, 23, "~/Flutter Engineer.docx".into())]);
        assert_eq!(spans("~/notes.md, then", &["/Users/me/notes.md"]), vec![(0, 10, "~/notes.md".into())]);
    }

    #[test]
    fn takes_the_shortest_file_after_the_longest_misses() {
        assert_eq!(spans("/tmp/a.txt and /tmp/b.txt", &["/tmp/a.txt", "/tmp/b.txt"]), vec![(0, 10, "/tmp/a.txt".into()), (15, 25, "/tmp/b.txt".into())]);
    }

    #[test]
    fn needs_a_path_to_start_a_word() {
        assert_eq!(spans("src/tmp/a.txt", &["/tmp/a.txt"]), vec![]);
        assert_eq!(spans("(/tmp/a.txt)", &["/tmp/a.txt"]), vec![(1, 11, "/tmp/a.txt".into())]);
        assert_eq!(spans("/tmp/", &["/tmp/"]), vec![]);
    }

    #[test]
    fn a_space_after_a_path_folds_it() {
        let t = chars("/a.txt, b /c.txt");
        assert!(spaced(&t, 6));
        assert!(!spaced(&t, 16));
        assert!(!spaced(&chars("/a.txt."), 6));
    }

    #[test]
    fn presses_count_claudes_chips_once() {
        let t = chars("[Image #1] /a.txt");
        assert_eq!(presses(&t, 0, 17), 8);
        assert_eq!(presses(&t, 17, 11), 6);
    }

    #[test]
    fn flow_puts_a_chip_in_place_of_its_path() {
        let t = chars("see /tmp/long/path/report.docx now");
        let w = vec![1; t.len()];
        let f = Fold { a: 4, b: 30, w: 14 };
        let fl = flow(&t, &w, &[f], 2, 2, 40);
        assert_eq!(fl.rows, 1);
        assert_eq!(fl.chips, vec![(6, 0)]);
        assert_eq!(fl.at[3], (5, 0));
        assert_eq!(fl.at[10], (6, 0));
        assert_eq!(fl.at[30], (20, 0));
        assert_eq!(fl.at[31], (21, 0));
        assert_eq!(fl.at[t.len()], (24, 0));
    }

    #[test]
    fn flow_wraps_at_spaces_and_drops_the_space() {
        let t = chars("aaaa bbbb cccc");
        let w = vec![1; t.len()];
        let fl = flow(&t, &w, &[], 2, 2, 9);
        assert_eq!(fl.rows, 2);
        assert_eq!(fl.at[5], (7, 0));
        assert_eq!(fl.at[10], (2, 1));
        let fl = flow(&chars("ab\ncd"), &[1; 5], &[], 2, 2, 9);
        assert_eq!((fl.rows, fl.at[3]), (2, (2, 1)));
    }

    #[test]
    fn flow_moves_a_chip_that_doesnt_fit_to_the_next_row() {
        let t = chars("words here /x/y.txt");
        let f = Fold { a: 11, b: 19, w: 8 };
        let fl = flow(&t, &[1; 19], &[f], 2, 2, 14);
        assert_eq!(fl.chips, vec![(2, 1)]);
    }

    #[test]
    fn spliced_is_what_claude_shows_after_a_chips_keys() {
        let t: Vec<char> = "see /a/b.txt now".chars().collect();
        assert_eq!(spliced(&t, 4, 12, "").iter().collect::<String>(), "see  now");
        assert_eq!(spliced(&t, 4, 4, "~/x ").iter().collect::<String>(), "see ~/x /a/b.txt now");
    }

    #[test]
    fn sizes_read_like_the_finder() {
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(48_000), "48 KB");
        assert_eq!(size_text(1_234_567), "1.2 MB");
    }

    fn row(s: &str, cols: usize) -> RowData {
        let cells = format!("{s:<cols$}").chars().map(|ch| Cell { ch, fg: [0; 3], bg: [0; 3], flags: 0 }).collect();
        RowData { cells, extras: vec![], ..Default::default() }
    }

    /// Claude's box with `lines` in it, 40 columns wide (it wraps at 36).
    fn screen(lines: &[&str]) -> Vec<RowData> {
        let rule = "─".repeat(40);
        let mut g = vec![row("output", 40), row(&rule, 40)];
        for (i, l) in lines.iter().enumerate() {
            g.push(row(&format!("{}{l}", if i == 0 { "❯ " } else { "  " }), 40));
        }
        g.push(row(&rule, 40));
        g
    }

    fn probe_for(files: &'static [&'static str]) -> impl FnMut(&str, &Path) -> Probe {
        move |_, p| if files.iter().any(|f| Path::new(f) == p) { Probe::File } else { Probe::No }
    }

    #[test]
    fn view_folds_a_spaced_path_and_keeps_the_rows() {
        let g = screen(&["read /tmp/some/long/folder/notes.md", "and tell me"]);
        let v = view(&g, (13, 3), Path::new("/h"), probe_for(&["/tmp/some/long/folder/notes.md"]), |_, _| false, None).unwrap();
        assert_eq!(v.chips.len(), 1);
        assert_eq!(v.chips[0].at, (7, 2));
        let rows = v.rows.as_ref().unwrap();
        assert_eq!(rows.len(), 2);
        let text: String = rows[0].cells.iter().map(|c| c.ch).collect();
        assert!(text.starts_with("❯ read "), "{text}");
        assert!(text.contains("and tell me"), "{text}");
        // The cursor after "and tell me" moved up with the text.
        assert_eq!(v.cursor.1, 2);
    }

    #[test]
    fn view_leaves_the_path_being_typed() {
        let g = screen(&["read /tmp/a.txt"]);
        let v = view(&g, (17, 2), Path::new("/h"), probe_for(&["/tmp/a.txt"]), |_, _| false, None).unwrap();
        assert!(v.chips.is_empty());
        assert_eq!(v.typing, Some(0));
        // Pasted: it folds with nothing after it.
        let v = view(&g, (17, 2), Path::new("/h"), probe_for(&["/tmp/a.txt"]), |s, _| s.raw == "/tmp/a.txt", None).unwrap();
        assert_eq!(v.chips.len(), 1);
        assert_eq!(v.typing, None);
        assert!(v.chip_ending(15).is_some());
    }

    #[test]
    fn view_never_folds_the_path_being_edited() {
        let g = screen(&["read /tmp/a.txt now"]);
        let v = view(&g, (17, 2), Path::new("/h"), probe_for(&["/tmp/a.txt"]), |_, _| false, Some((5, 15))).unwrap();
        assert!(v.chips.is_empty());
        assert_eq!(v.typing, None);
        assert_eq!(v.runs(5, 15, |_| 1), vec![(2, 7, 17)]);
    }

    #[test]
    fn clicks_map_back_to_claudes_cells() {
        let g = screen(&["read /tmp/some/long/folder/notes.md", "and tell me"]);
        let v = view(&g, (13, 3), Path::new("/h"), probe_for(&["/tmp/some/long/folder/notes.md"]), |_, _| false, None).unwrap();
        // "and" now follows the chip on the first row; a click on its "a" lands on Claude's.
        let a = v.at[36];
        assert_eq!(v.bx.chars[36].0, 'a');
        let (x, y) = v.real(a.0 as f32 + 0.25, a.1 as f32 + 0.5);
        assert_eq!((x, y), (2.25, 3.5));
        // Rows outside the box stay where they are.
        assert_eq!(v.real(3.0, 0.5), (3.0, 0.5));
    }
}
