//! Needs-you inbox: every waiting item in one scrolling list, grouped by what it asks of you
//! (Decide, Answer, Fix, Not sent, Notes), oldest first in each group. The open row answers in
//! place: a question's options and a reply field, an approval's request and its buttons, right
//! under its title. A decided row turns into a one-line receipt where it was; a decision that can
//! be taken back (deny, dismiss, keep…) waits `HOLD` before it reaches midnad, so ⌘Z or Undo can
//! still take it back. Replaces the terminal pane (the sidebar stays). Data is
//! `MainWindow::needs` (`needs_you.list`, refreshed on `needs_you.*` events).
//!
//! Design: design/needs-you/HANDOFF.md.
use crate::actions::{Kind, glyph_keys, overlay, overlay_context};
use crate::app::{MainWindow, Overlay, Screen};
use crate::commands;
use crate::model::*;
use crate::theme::Theme;
use crate::ui::a11y::Node as _;
use crate::ui::text_input::{FieldChanged, TextField};
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::nearby::ShareKind;
use midna_proto::wording::os;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a decision that can be undone waits before it is sent.
const HOLD: Duration = Duration::from_secs(6);
/// ⌘↩ and ⌘⌫ do nothing this long after a decision, so a double press can't decide the next row.
const QUIET: Duration = Duration::from_millis(500);
/// The list's widest.
const MAX_W: f32 = 860.;
/// The body's text column (the design's 72ch at 13px).
const BODY_W: f32 = 600.;
/// How many lines of screen a permission prompt's "last terminal lines" shows.
const TAIL: usize = 8;

/// The inbox's sections, in the order they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Group {
    Decide,
    Answer,
    Fix,
    NotSent,
    Notes,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Group::Decide => "Decide",
            Group::Answer => "Answer",
            Group::Fix => "Fix",
            Group::NotSent => "Not sent",
            Group::Notes => "Notes",
        }
    }

    fn why(self) -> &'static str {
        match self {
            Group::Decide => "approve or deny",
            Group::Answer => "an agent is waiting on you",
            Group::Fix => "something stopped",
            Group::NotSent => "the agent moved on",
            Group::Notes => "nothing to decide",
        }
    }

    /// Counted in the header: Notes and Not sent rows wait on nobody.
    fn counts(self) -> bool {
        matches!(self, Group::Decide | Group::Answer | Group::Fix)
    }
}

/// What an item asks, which decides its body and its buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// An agent's question with options (`question` set): answered with `session.answer_question`.
    Ask,
    /// An agent stopped on you: answered by typing into its terminal (`session.input`).
    Blocked,
    Perm,
    Policy,
    Setting,
    Pair,
    Share,
    Run,
    Rule,
    /// A webhook session waiting on your gate.
    Start,
    Exit,
    Secret,
    Note,
    Other,
}

fn shape(n: &NeedsYou) -> Shape {
    if n.setting.is_some() {
        return Shape::Setting;
    }
    if super::nearby::pairing_of(n).is_some() {
        return Shape::Pair;
    }
    if super::share::offer_of(n).is_some() {
        return Shape::Share;
    }
    match n.kind {
        NeedsYouKind::Note => return Shape::Note,
        NeedsYouKind::Failed => return Shape::Exit,
        NeedsYouKind::SecretNeeded => return Shape::Secret,
        NeedsYouKind::RunCommand => return Shape::Run,
        NeedsYouKind::RuleRemoval => return Shape::Rule,
        NeedsYouKind::TriggerWaiting => return Shape::Start,
        _ => {}
    }
    if n.question.is_some() && n.approval.is_none() {
        return Shape::Ask;
    }
    match n.kind {
        NeedsYouKind::Blocked => Shape::Blocked,
        NeedsYouKind::PermissionPrompt => Shape::Perm,
        NeedsYouKind::Approval => Shape::Policy,
        NeedsYouKind::Other if n.approval.is_some() => Shape::Policy,
        _ => Shape::Other,
    }
}

fn group_of(s: Shape, not_sent: bool) -> Group {
    match s {
        Shape::Ask | Shape::Blocked if not_sent => Group::NotSent,
        Shape::Ask | Shape::Blocked => Group::Answer,
        Shape::Note | Shape::Other => Group::Notes,
        Shape::Exit | Shape::Secret => Group::Fix,
        _ => Group::Decide,
    }
}

/// Opens before it can be decided: its closed row says Review, and ⌘↩ / ⌘⌫ act only once focus
/// is inside its body.
fn review(s: Shape) -> bool {
    matches!(s, Shape::Policy | Shape::Perm | Shape::Setting | Shape::Pair | Shape::Run | Shape::Rule | Shape::Start)
}

/// Answered with approve / deny. A question dialog comes in as a permission prompt but is
/// answered with one of its options.
fn approves(n: &NeedsYou) -> bool {
    if n.question.is_some() && n.approval.is_none() {
        return false;
    }
    matches!(n.kind, NeedsYouKind::Approval | NeedsYouKind::PermissionPrompt | NeedsYouKind::TriggerWaiting) || (n.approval.is_some() && n.kind == NeedsYouKind::Other)
}

/// One line of the inbox: an item, or approvals asking the same thing from several terminals.
#[derive(Clone)]
struct Row {
    /// Its first item's id.
    key: String,
    items: Vec<NeedsYou>,
    shape: Shape,
    group: Group,
    at: i64,
}

impl Row {
    fn n(&self) -> &NeedsYou {
        &self.items[0]
    }
}

/// A decided row, shown in its place as one line.
struct Receipt {
    key: String,
    ids: Vec<String>,
    group: Group,
    at: i64,
    /// The line, in runs (true: bold).
    text: Vec<(String, bool)>,
    session: Option<String>,
    /// Not sent yet: Undo takes it back.
    hold: Option<Hold>,
}

struct Hold {
    items: Vec<NeedsYou>,
    then: Then,
    due: Instant,
}

enum Then {
    Resolve(Resolution),
    /// "Send when it asks again": queue the answer, then close the item.
    Queue { session: String, text: String },
}

pub struct Stack {
    pub focus: FocusHandle,
    /// Inside the open row's body or its buttons (the title row is `focus`).
    body: FocusHandle,
    /// The open row's key.
    open: Option<String>,
    /// The approve-scope menu (⌘⇧↩).
    pub menu: bool,
    /// The right-click menu: its row and where.
    row_menu: Option<(String, Point<Pixels>)>,
    /// The item a clicked notification opened ("from your notification").
    pub(crate) clicked: Option<String>,
    scroll: ScrollHandle,
    /// Bring this row's top into view once it has been laid out open (frames waited).
    fit: Option<(String, u8)>,
    /// Resolved here but maybe still in a `needs_you.list` fetched before the resolve landed.
    gone: HashMap<String, Instant>,
    /// Setting changes you edited before saving, by item (setting_change.rs).
    pub(super) edits: HashMap<String, Value>,
    /// The setting change showing its current value instead of the ask.
    pub(super) current: Option<String>,
    /// Pairing cards whose "Also let … drive this Mac" box is ticked, by item.
    drive: HashSet<String>,
    /// Pair as my Mac with that box ticked: macOS's Touch ID or password check, by item.
    drive_check: Option<(String, DriveCheck)>,
    /// The open row's action bar is stuck to the pane's bottom edge (the row runs past it):
    /// the row's left edge and width in the list, from the last frame.
    stuck: Option<(Pixels, Pixels)>,
    /// The open row's reply field.
    reply: Entity<TextField>,
    /// What was typed in each row's reply field, by row.
    notes: HashMap<String, String>,
    /// Each row's picked option.
    picks: HashMap<String, usize>,
    /// Blocked rows showing the agent's message as written instead of as options.
    raw: HashSet<String>,
    /// Items unticked in a row of several terminals.
    unticked: HashSet<String>,
    /// Permission rows showing their last terminal lines.
    tail: HashSet<String>,
    /// Rows whose answer didn't go in: the agent had left its prompt.
    not_sent: HashSet<String>,
    receipts: Vec<Receipt>,
    quiet_until: Option<Instant>,
    /// The last waiting row was decided during this visit.
    last_done: bool,
}

enum DriveCheck {
    /// The prompt is up (dropping it takes the prompt down).
    Asking(#[allow(dead_code)] crate::local_auth::Asking),
    /// The prompt went away: nothing was confirmed, and Pair as my Mac asks again.
    Cancelled,
    /// macOS said no (its own words).
    Failed(String),
}

impl Stack {
    pub fn new(cx: &mut App) -> Stack {
        Stack {
            focus: cx.focus_handle(),
            body: cx.focus_handle(),
            open: None,
            menu: false,
            row_menu: None,
            clicked: None,
            scroll: ScrollHandle::new(),
            fit: None,
            gone: HashMap::new(),
            edits: HashMap::new(),
            current: None,
            drive: HashSet::new(),
            drive_check: None,
            stuck: None,
            reply: cx.new(|cx| {
                let mut f = TextField::new(cx, false, "Other…").named("ny-reply", "Reply");
                f.wrap = true;
                f
            }),
            notes: HashMap::new(),
            picks: HashMap::new(),
            raw: HashSet::new(),
            unticked: HashSet::new(),
            tail: HashSet::new(),
            not_sent: HashSet::new(),
            receipts: vec![],
            quiet_until: None,
            last_done: false,
        }
    }
}

/// Keeps each row's note as it is typed, and the primary button's label with it.
pub fn wire(s: &Stack, cx: &mut Context<MainWindow>) {
    cx.subscribe(&s.reply, |m, field, _: &FieldChanged, cx| {
        if let Some(k) = m.stack.open.clone() {
            let text = field.read(cx).text().to_string();
            m.stack.notes.insert(k, text);
        }
        cx.notify();
    })
    .detach();
}

/// Called when the inbox opens: a new visit, on its first row.
pub fn on_open(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let s = &mut m.stack;
    s.menu = false;
    s.row_menu = None;
    s.clicked = None;
    s.gone.clear();
    s.drive.clear();
    s.drive_check = None;
    s.last_done = false;
    s.quiet_until = None;
    s.tail.clear();
    let first = rows(m).first().map(|r| r.key.clone());
    set_open(m, first, cx);
    // dev: screenshot the approve dropdown
    if crate::dev::var("MIDNA_DEBUG_APPROVE_MENU").is_ok() {
        let key = rows(m).into_iter().find(|r| r.n().is_approval()).map(|r| r.key);
        set_open(m, key, cx);
        m.stack.menu = true;
    }
}

/// Called when the inbox closes: decisions still held go out, receipts clear.
pub fn on_close(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let holds: Vec<Hold> = m.stack.receipts.drain(..).filter_map(|r| r.hold).collect();
    for h in holds {
        commit(m, h, cx);
    }
    m.stack.row_menu = None;
    m.stack.menu = false;
    m.stack.last_done = false;
    m.stack.clicked = None;
}

/// After a refresh: items whose decision is held here stay out of the list until it is sent.
pub fn drop_held(m: &mut MainWindow) {
    let held: HashSet<&str> = m.stack.receipts.iter().filter_map(|r| r.hold.as_ref()).flat_map(|h| h.items.iter().map(|n| n.id.as_str())).collect();
    if !held.is_empty() {
        m.needs.retain(|n| !held.contains(n.id.as_str()));
    }
}

/// The key two approvals share when they ask for the same thing.
fn same_key(n: &NeedsYou) -> String {
    match &n.approval {
        Some(a) if !a.action.value.is_empty() => format!("{}:{}", a.action.kind, a.action.value),
        _ => format!("{:?}:{}:{}", n.kind, n.title, n.detail),
    }
}

/// Every row still waiting, by group, oldest first. Permission prompts and approvals that ask
/// the same thing (`bulk_safe`) from several terminals are one row.
fn rows(m: &MainWindow) -> Vec<Row> {
    let s = &m.stack;
    let hidden = |id: &str| s.gone.contains_key(id) || s.receipts.iter().any(|r| r.ids.iter().any(|x| x == id));
    let mut needs: Vec<&NeedsYou> = m.needs.iter().filter(|n| !hidden(&n.id)).collect();
    needs.sort_by_key(|n| parse_rfc3339(&n.created_at).unwrap_or(i64::MAX));
    let mut out: Vec<Row> = vec![];
    let mut merged: HashMap<String, usize> = HashMap::new();
    for n in needs {
        let sh = shape(n);
        if matches!(sh, Shape::Perm | Shape::Policy) && n.bulk_safe && n.is_approval() {
            let k = format!("{sh:?}:{}", same_key(n));
            if let Some(&i) = merged.get(&k) {
                out[i].items.push(n.clone());
                continue;
            }
            merged.insert(k, out.len());
        }
        let at = parse_rfc3339(&n.created_at).unwrap_or(i64::MAX);
        out.push(Row { key: n.id.clone(), items: vec![n.clone()], shape: sh, group: group_of(sh, s.not_sent.contains(&n.id)), at });
    }
    out.sort_by_key(|r| (r.group, r.at));
    out
}

fn row_of(m: &MainWindow, key: &str) -> Option<Row> {
    rows(m).into_iter().find(|r| r.key == key)
}

fn open_row(m: &MainWindow) -> Option<Row> {
    m.stack.open.as_deref().and_then(|k| row_of(m, k))
}

/// The inbox as shown: rows and receipts, each in its group, in order.
enum Line {
    Row(Row),
    Receipt(usize),
}

fn lines(m: &MainWindow) -> Vec<(Group, Line)> {
    let mut v: Vec<(Group, i64, Line)> = rows(m).into_iter().map(|r| (r.group, r.at, Line::Row(r))).collect();
    for (i, r) in m.stack.receipts.iter().enumerate() {
        v.push((r.group, r.at, Line::Receipt(i)));
    }
    v.sort_by_key(|(g, at, _)| (*g, *at));
    v.into_iter().map(|(g, _, l)| (g, l)).collect()
}

/// Where a row sits among the list's children (group headers count).
fn element_index(m: &MainWindow, key: &str) -> Option<usize> {
    let mut i = 0;
    let mut last: Option<Group> = None;
    for (g, l) in lines(m) {
        if last != Some(g) {
            last = Some(g);
            i += 1;
        }
        if let Line::Row(r) = &l
            && r.key == key
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// A Blocked item that reads as a question: options in its text, or a title ending in "?".
fn asks(n: &NeedsYou) -> bool {
    parse_letters(&n.detail).is_some() || n.title.trim_end().ends_with('?')
}

struct Meta {
    label: String,
    color: Hsla,
}

fn meta(m: &MainWindow, t: &Theme, r: &Row) -> Meta {
    let n = r.n();
    let (label, color) = match r.shape {
        Shape::Ask => ("Question".to_string(), t.need),
        Shape::Blocked if asks(n) => ("Question".into(), t.need),
        Shape::Blocked => ("Blocked".into(), t.need),
        Shape::Perm => ("Permission prompt".into(), t.need),
        Shape::Policy => ("Policy approval".into(), t.need),
        Shape::Setting => ("Setting change".into(), t.need),
        Shape::Pair => ("Pairing".into(), t.need),
        Shape::Share => ("Nearby share".into(), t.need),
        Shape::Run => ("Run command".into(), t.need),
        Shape::Rule => ("Rule removal".into(), t.need),
        Shape::Start => ("Webhook session".into(), t.need),
        Shape::Exit => (session_of(m, n).and_then(|s| s.status.exit_code).map_or("Failed exit".into(), |c| format!("Exited {c}")), t.err),
        Shape::Secret => ("Secret needed".into(), t.need),
        Shape::Note => ("Note".into(), t.dim),
        Shape::Other => ("Needs you".into(), t.need),
    };
    let color = if r.group == Group::NotSent { t.dim } else { color };
    Meta { label, color }
}

/// The Mac where `n` has to be approved, in another Mac's window (`mac`, its name): an item
/// that Mac's daemon marks `local_only` (a share, a pairing, a protection removed) can't be
/// approved over the link. Deny and dismiss still work. None: approve it here.
fn decide_at<'a>(mac: Option<&'a str>, n: &NeedsYou) -> Option<&'a str> {
    mac.filter(|_| n.local_only)
}

/// The name of the Mac this window drives; None in this Mac's own windows.
fn that_mac(m: &MainWindow) -> Option<String> {
    m.backend.mac().map(|x| x.name.clone())
}

fn session_of<'a>(m: &'a MainWindow, n: &NeedsYou) -> Option<&'a Session> {
    n.session_id.as_ref().and_then(|sid| m.sessions.iter().find(|s| &s.id == sid))
}

fn project_name(m: &MainWindow, pid: Option<&str>) -> String {
    pid.and_then(|p| m.projects.iter().find(|x| x.id == p)).map(|p| p.name.clone()).unwrap_or_else(|| "Root".into())
}

/// Its terminal's name, else its project.
fn terminal_of(m: &MainWindow, n: &NeedsYou) -> String {
    // a pairing or a share comes from another Mac, not from a terminal or project here
    if super::nearby::pairing_of(n).is_some() || super::share::offer_of(n).is_some() {
        return "Nearby".into();
    }
    match session_of(m, n) {
        Some(s) => match crate::windows::name_note(m, s) {
            Some(w) => format!("{} ({w})", s.name),
            None => s.name.clone(),
        },
        None => project_name(m, n.project_id.as_deref()),
    }
}

fn where_of(m: &MainWindow, n: &NeedsYou) -> String {
    if super::nearby::pairing_of(n).is_some() || super::share::offer_of(n).is_some() {
        return "Nearby".into();
    }
    match session_of(m, n) {
        Some(s) => match crate::windows::name_note(m, s) {
            Some(w) => format!("{} › {} ({w})", project_name(m, s.project_id.as_deref()), s.name),
            None => format!("{} › {}", project_name(m, s.project_id.as_deref()), s.name),
        },
        None => project_name(m, n.project_id.as_deref()),
    }
}

/// A row's where: its terminal, or "midna · 2 terminals" for a row of several.
fn row_where(m: &MainWindow, r: &Row) -> String {
    if r.items.len() < 2 {
        return where_of(m, r.n());
    }
    let projects: HashSet<String> = r.items.iter().map(|n| project_name(m, session_of(m, n).and_then(|s| s.project_id.as_deref()).or(n.project_id.as_deref()))).collect();
    match projects.len() {
        1 => format!("{} · {} terminals", projects.into_iter().next().unwrap_or_default(), r.items.len()),
        _ => format!("{} terminals", r.items.len()),
    }
}

/// Items of a row of several that are ticked (all, at first).
fn ticked(m: &MainWindow, r: &Row) -> Vec<String> {
    r.items.iter().filter(|n| !m.stack.unticked.contains(&n.id)).map(|n| n.id.clone()).collect()
}

/// An agent's "trust this folder?" startup dialog (midnad's trust.rs titles its item
/// `Trust this folder? <cwd>`, and its notification says the same). Its buttons say Trust and
/// Don't trust, not Approve and Deny.
pub fn is_trust(title: &str) -> bool {
    title.trim_start().starts_with("Trust this folder?")
}

/// More than a notification shows: its request is longer than one line, or its question takes
/// more screen than `TAIL` lines. A notification click opens the terminal instead.
pub fn too_long(n: &NeedsYou) -> bool {
    // a run request is answered here, never in its terminal
    if n.setting.is_some() || n.kind == NeedsYouKind::RunCommand {
        return false;
    }
    let request = n.approval.as_ref().map(|a| a.action.value.as_str()).unwrap_or("");
    let excerpt = n.screen_excerpt.as_ref().map(|e| e.iter().filter(|l| !l.trim().is_empty()).count()).unwrap_or(0);
    request.contains('\n') || request.chars().count() > 160 || n.detail.chars().count() > 280 || n.detail.lines().count() > 4 || excerpt > TAIL
}

// ------------------------------------------------------------------ options

/// One option to pick: its key (A, 1…), label and description.
#[derive(Clone, Debug, PartialEq)]
struct Opt {
    key: String,
    label: String,
    desc: String,
}

/// An agent's message that lists its options as `A: … B: … C: …` (or `A) …`): the text before
/// them and the options. None unless there are at least two, lettered from A.
fn parse_letters(text: &str) -> Option<(String, Vec<Opt>)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut starts: Vec<(usize, usize)> = vec![]; // (letter's byte index, text's byte index)
    let mut want = 'A';
    let mut i = 0;
    while i + 2 < chars.len() && want <= 'H' {
        let (at, c) = chars[i];
        let before_ok = i == 0 || { let p = chars[i - 1].1; p.is_whitespace() || p == '(' };
        if c == want && before_ok && matches!(chars[i + 1].1, ':' | ')') && chars[i + 2].1 == ' ' {
            starts.push((at, chars[i + 2].0 + 1));
            want = (want as u8 + 1) as char;
            i += 3;
            continue;
        }
        i += 1;
    }
    if starts.len() < 2 {
        return None;
    }
    let intro = text[..starts[0].0].trim().trim_end_matches('(').trim().to_string();
    let mut opts = vec![];
    for (k, &(letter_at, from)) in starts.iter().enumerate() {
        let to = starts.get(k + 1).map_or(text.len(), |s| s.0);
        let body = text[from..to].trim().trim_end_matches(['(', ',', ';']).trim();
        let body = body.strip_suffix(" or").unwrap_or(body).trim();
        let (label, desc) = match body.find(", ").or_else(|| body.find(" — ")).or_else(|| body.find(". ")) {
            Some(cut) => (body[..cut].trim(), body[cut..].trim_start_matches([',', '—', '.', ' ']).trim().trim_end_matches('.')),
            None => (body.trim_end_matches('.'), ""),
        };
        if label.is_empty() {
            return None;
        }
        let mut d = desc.to_string();
        if let Some(c) = d.chars().next() {
            d = c.to_uppercase().collect::<String>() + &d[c.len_utf8()..];
        }
        opts.push(Opt { key: text[letter_at..letter_at + 1].to_string(), label: label.to_string(), desc: d });
    }
    Some((intro, opts))
}

/// A row's options: a question's, numbered as in its terminal, or a Blocked message's letters.
fn options(m: &MainWindow, r: &Row) -> Vec<Opt> {
    let n = r.n();
    match r.shape {
        Shape::Ask => match &n.question {
            Some(q) if q.count() == 1 => q.options.iter().enumerate().map(|(i, o)| Opt { key: (i + 1).to_string(), label: o.label.clone(), desc: o.description.clone() }).collect(),
            _ => vec![],
        },
        Shape::Blocked if !m.stack.raw.contains(&r.key) => parse_letters(&n.detail).map(|(_, o)| o).unwrap_or_default(),
        _ => vec![],
    }
}

fn note_of(m: &MainWindow, key: &str) -> String {
    m.stack.notes.get(key).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// A question row can be sent: something is picked or typed.
fn can_send(m: &MainWindow, r: &Row) -> bool {
    if r.shape == Shape::Ask && r.n().question.as_ref().is_some_and(|q| q.count() > 1) {
        return false;
    }
    m.stack.picks.contains_key(&r.key) || !note_of(m, &r.key).is_empty()
}

/// What the open row's primary button says.
fn primary_label(m: &MainWindow, r: &Row) -> String {
    let n = r.n();
    if m.stack.not_sent.contains(&r.key) {
        return "Open terminal".into();
    }
    match r.shape {
        Shape::Ask | Shape::Blocked => {
            let note = !note_of(m, &r.key).is_empty();
            match m.stack.picks.get(&r.key).and_then(|&p| options(m, r).get(p).cloned()) {
                Some(o) if r.shape == Shape::Blocked => format!("Send {}{}", o.key, if note { " + note" } else { "" }),
                Some(_) => "Send".into(),
                None if note => "Send reply".into(),
                None => "Send".into(),
            }
        }
        Shape::Perm if is_trust(&n.title) => "Trust".into(),
        Shape::Perm | Shape::Policy if r.items.len() > 1 => match ticked(m, r).len() {
            2 => "Approve both once".into(),
            1 => "Approve 1 once".into(),
            0 => "Approve once".into(),
            k => format!("Approve {k} once"),
        },
        Shape::Perm | Shape::Policy | Shape::Other if approves(n) => "Approve".into(),
        Shape::Setting => "Save change".into(),
        Shape::Pair => "Pair as a contact".into(),
        Shape::Share => match super::share::offer_of(n).map(|o| o.kind) {
            Some(ShareKind::Message) => "Mark read",
            Some(ShareKind::Snippet) => "Keep in inbox",
            Some(ShareKind::Link) => "Open",
            Some(ShareKind::File) => "Save",
            Some(ShareKind::Tab) => "Open tab",
            Some(ShareKind::Object) => "Apply",
            Some(ShareKind::Agent) => "Resume",
            Some(ShareKind::AgentStart) => "Start agent",
            Some(ShareKind::AgentAsk) => "Queue prompt",
            Some(ShareKind::FileRequest) => "Send file",
            None => "Accept",
        }
        .into(),
        Shape::Run => "Run".into(),
        Shape::Rule => "Remove rule".into(),
        Shape::Start => "Start".into(),
        Shape::Exit => "Restart".into(),
        Shape::Secret => "Open Triggers".into(),
        Shape::Note => "Got it".into(),
        Shape::Perm | Shape::Policy | Shape::Other => "Dismiss".into(),
    }
}

/// What the open row's ⌘⌫ button says, if it has one.
fn secondary_label(r: &Row) -> Option<&'static str> {
    Some(match r.shape {
        Shape::Perm if is_trust(&r.n().title) => "Don't trust",
        Shape::Policy | Shape::Perm | Shape::Run | Shape::Start => "Deny",
        Shape::Setting => "Keep current",
        Shape::Pair => "Codes differ",
        Shape::Share => "Decline",
        Shape::Rule => "Keep rule",
        Shape::Exit | Shape::Secret => "Dismiss",
        Shape::Other if approves(r.n()) => "Deny",
        _ => return None,
    })
}

/// A closed row's button: its label, a dim glyph before it, and whether it acts at once.
fn row_button(m: &MainWindow, r: &Row) -> (Option<&'static str>, &'static str, bool) {
    let n = r.n();
    let here = decide_at(that_mac(m).as_deref(), n).is_none();
    match r.shape {
        Shape::Ask | Shape::Blocked => (None, "Answer", false),
        Shape::Exit => (Some("↻"), "Restart", true),
        Shape::Share if here => (Some("↵"), "Accept", true),
        Shape::Note => (Some("↵"), "Got it", true),
        Shape::Secret => (None, "Open Triggers ›", true),
        _ => (None, "Review", false),
    }
}

// ------------------------------------------------------------------ opening rows

/// Open row `key` (None: close it), carrying its note into the reply field.
fn set_open(m: &mut MainWindow, key: Option<String>, cx: &mut Context<MainWindow>) {
    m.stack.menu = false;
    m.stack.row_menu = None;
    let row = key.as_deref().and_then(|k| row_of(m, k));
    m.stack.open = key.clone();
    let note = key.as_deref().and_then(|k| m.stack.notes.get(k)).cloned().unwrap_or_default();
    let placeholder = match row.as_ref().map(|r| r.shape) {
        Some(Shape::Ask) => "Other…",
        Some(Shape::Blocked) if row.as_ref().is_some_and(|r| !options(m, r).is_empty()) => "e.g. B, but keep it short",
        _ => "Reply…",
    };
    m.stack.reply.update(cx, |f, cx| {
        f.placeholder = placeholder.into();
        f.set_text(&note, cx);
    });
    cx.notify();
}

/// Open `key` from outside the row (sidebar, ⌘J, after a send): its top comes into view if it
/// doesn't fit. Focus goes to its title row.
fn open_and_fit(m: &mut MainWindow, key: Option<String>, w: &mut Window, cx: &mut Context<MainWindow>) {
    m.stack.fit = key.clone().map(|k| (k, 0));
    set_open(m, key, cx);
    m.stack.focus.focus(w, cx);
}

/// A row's title clicked: open it, or close it if it's open.
fn toggle(m: &mut MainWindow, key: String, w: &mut Window, cx: &mut Context<MainWindow>) {
    let next = (m.stack.open.as_deref() != Some(key.as_str())).then_some(key);
    set_open(m, next, cx);
    m.stack.focus.focus(w, cx);
}

/// ⌘J inside the inbox: open the next row (wraps).
pub fn skip(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let keys: Vec<String> = rows(m).into_iter().map(|r| r.key).collect();
    if keys.is_empty() {
        return;
    }
    let i = m.stack.open.as_ref().and_then(|k| keys.iter().position(|x| x == k)).map_or(0, |i| (i + 1) % keys.len());
    m.stack.fit = Some((keys[i].clone(), 0));
    set_open(m, Some(keys[i].clone()), cx);
}

/// ↑ / ↓ on title rows: the row above or below opens (stops at the ends).
fn step(m: &mut MainWindow, down: bool, w: &mut Window, cx: &mut Context<MainWindow>) {
    let keys: Vec<String> = rows(m).into_iter().map(|r| r.key).collect();
    if keys.is_empty() {
        return;
    }
    let i = match m.stack.open.as_ref().and_then(|k| keys.iter().position(|x| x == k)) {
        Some(i) if down => (i + 1).min(keys.len() - 1),
        Some(i) => i.saturating_sub(1),
        None => 0,
    };
    open_and_fit(m, Some(keys[i].clone()), w, cx);
}

/// ⌘J with the inbox closed: open it on the row of the terminal in front, if it has one;
/// otherwise on the newest row.
pub fn open_newest(m: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    m.set_overlay(Overlay::NeedsYou, window, cx);
    if m.stack.menu {
        return;
    }
    let key = first_to_open(rows(m), m.selected.as_deref());
    if key.is_some() {
        open_and_fit(m, key, window, cx);
    }
}

/// Whether the terminal in front has something waiting in the inbox.
pub fn has_selected(m: &MainWindow) -> bool {
    let Some(sel) = m.selected.as_deref() else { return false };
    rows(m).iter().any(|r| r.items.iter().any(|n| n.session_id.as_deref() == Some(sel)))
}

/// The row ⌘J opens: the selected terminal's (its newest, if it has several), else the newest.
fn first_to_open(rows: Vec<Row>, selected: Option<&str>) -> Option<String> {
    let newest = |r: &Row| r.items.iter().map(|n| parse_rfc3339(&n.created_at).unwrap_or(0)).max().unwrap_or(0);
    let mine = |r: &Row| selected.is_some() && r.items.iter().any(|n| n.session_id.as_deref() == selected);
    rows.into_iter().max_by_key(|r| (mine(r), newest(r))).map(|r| r.key)
}

/// Open the inbox on item `id` (a clicked notification or sidebar row), keeping it open if it
/// already is.
pub fn show(m: &mut MainWindow, id: String, window: &mut Window, cx: &mut Context<MainWindow>) {
    if m.overlay != Overlay::NeedsYou {
        m.set_overlay(Overlay::NeedsYou, window, cx);
    }
    m.stack.clicked = Some(id.clone());
    let key = rows(m).into_iter().find(|r| r.items.iter().any(|n| n.id == id)).map(|r| r.key).unwrap_or(id);
    open_and_fit(m, Some(key), window, cx);
}

/// Dev (`MIDNA_DEBUG_SCREEN=needs:<id>+drive`): tick that pairing card's drive box.
pub fn debug_tick_drive(m: &mut MainWindow, id: &str, cx: &mut Context<MainWindow>) {
    m.stack.drive.insert(id.to_string());
    cx.notify();
}

/// Dev (`MIDNA_DEBUG_SCREEN=needs-failed:<id>`): that question's answer didn't go in, with its
/// second option picked.
pub fn debug_not_sent(m: &mut MainWindow, id: &str, cx: &mut Context<MainWindow>) {
    m.stack.not_sent.insert(id.to_string());
    m.stack.picks.insert(id.to_string(), 1);
    m.stack.fit = Some((id.to_string(), 0));
    set_open(m, Some(id.to_string()), cx);
}

// ------------------------------------------------------------------ deciding

/// What a key or button does to a row.
#[derive(Clone)]
enum Act {
    Open,
    Primary,
    Secondary,
    Scope(ApprovalScope),
    Always,
    Term,
    Copy,
    Queue,
    Discard,
    Done,
}

fn act(m: &mut MainWindow, key: &str, a: Act, w: &mut Window, cx: &mut Context<MainWindow>) {
    m.stack.row_menu = None;
    let Some(r) = row_of(m, key) else { return cx.notify() };
    match a {
        Act::Open => open_and_fit(m, Some(r.key.clone()), w, cx),
        Act::Primary => primary(m, &r, w, cx),
        Act::Secondary => secondary(m, &r, w, cx),
        Act::Scope(scope) => approve(m, &r, scope, w, cx),
        Act::Always => {
            let ids = ticked(m, &r);
            let what = request_of(&r);
            hold(m, &r, ids, Then::Resolve(Resolution::Approve { scope: ApprovalScope::Always }), vec![("Always allowed ".into(), false), (what, true), (" (rule added)".into(), false)], w, cx);
        }
        Act::Term => open_terminal(m, &r, w, cx),
        Act::Copy => {
            let text = copy_text(&r);
            crate::clipboard::write_text(cx, text);
            m.toast("Copied", cx);
        }
        Act::Queue => queue(m, &r, w, cx),
        Act::Discard => {
            m.stack.not_sent.remove(&r.key);
            m.stack.picks.remove(&r.key);
            m.stack.notes.remove(&r.key);
            set_open(m, Some(r.key.clone()), cx);
        }
        Act::Done => {
            let ids = vec![r.key.clone()];
            hold(m, &r, ids, Then::Resolve(Resolution::Done), vec![("Marked ".into(), false), (r.n().title.clone(), true), (" done".into(), false)], w, cx);
        }
    }
}

/// The command or request a row asks about, short, for receipts.
fn request_of(r: &Row) -> String {
    let n = r.n();
    let v = n.approval.as_ref().map(|a| a.action.value.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| n.title.clone());
    let first = v.lines().next().unwrap_or("").to_string();
    if first.chars().count() > 48 { format!("{}…", first.chars().take(47).collect::<String>()) } else { first }
}

fn copy_text(r: &Row) -> String {
    let n = r.n();
    match r.shape {
        Shape::Ask => n.question.as_ref().map(|q| q.all().map(|q| q.text.clone()).collect::<Vec<_>>().join("\n")).unwrap_or_else(|| n.detail.clone()),
        Shape::Blocked => format!("{}\n{}", n.title, n.detail).trim().to_string(),
        Shape::Exit => n.screen_excerpt.clone().unwrap_or_default().join("\n"),
        Shape::Run => n.commands.join("\n"),
        _ => n.approval.as_ref().map(|a| a.action.value.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| format!("{}\n{}", n.title, n.detail).trim().to_string()),
    }
}

fn primary(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    let n = r.n().clone();
    if m.stack.not_sent.contains(&r.key) {
        return open_terminal(m, r, w, cx);
    }
    if group_of(r.shape, false) == Group::Decide
        && let Some(mac) = decide_at(that_mac(m).as_deref(), &n)
    {
        return m.toast(format!("Decide at {mac}: approving this can't be done from another Mac"), cx);
    }
    let title = super::setting_change::title(&n).unwrap_or_else(|| n.title.clone());
    match r.shape {
        Shape::Ask | Shape::Blocked => send(m, r, w, cx),
        Shape::Perm | Shape::Policy | Shape::Setting | Shape::Run | Shape::Rule | Shape::Start | Shape::Pair | Shape::Share => approve(m, r, ApprovalScope::Once, w, cx),
        Shape::Other if approves(&n) => approve(m, r, ApprovalScope::Once, w, cx),
        Shape::Exit => {
            let term = terminal_of(m, &n);
            now(m, r, vec![n.id.clone()], Resolution::Restart, None, vec![("Restarted ".into(), false), (term, true)], w, cx);
        }
        Shape::Secret => {
            m.set_overlay(Overlay::None, w, cx);
            if m.screen != Screen::Triggers {
                m.set_screen(Screen::Triggers, w, cx);
            }
        }
        Shape::Note => hold(m, r, vec![n.id.clone()], Then::Resolve(Resolution::Dismiss), vec![("Read ".into(), false), (title, true)], w, cx),
        Shape::Other => hold(m, r, vec![n.id.clone()], Then::Resolve(Resolution::Dismiss), vec![("Dismissed ".into(), false), (title, true)], w, cx),
    }
}

/// Approve the row (its ticked items, for a row of several) with `scope`.
fn approve(m: &mut MainWindow, r: &Row, scope: ApprovalScope, w: &mut Window, cx: &mut Context<MainWindow>) {
    let n = r.n().clone();
    let ids = ticked(m, r);
    if ids.is_empty() {
        return;
    }
    let title = super::setting_change::title(&n).unwrap_or_else(|| n.title.clone());
    let term = terminal_of(m, &n);
    let text: Vec<(String, bool)> = match r.shape {
        Shape::Setting => vec![("Saved ".into(), false), (title, true)],
        Shape::Pair => vec![("Paired with ".into(), false), (super::nearby::pairing_of(&n).map_or(title, |a| a.name), true)],
        Shape::Share => vec![("Accepted ".into(), false), (title, true)],
        Shape::Run => vec![("Ran ".into(), false), (if n.commands.len() == 1 { "1 command".into() } else { format!("{} commands", n.commands.len()) }, true), (format!(" in {term}"), false)],
        Shape::Rule => vec![("Removed the rule ".into(), false), (title, true)],
        Shape::Start => vec![("Started ".into(), false), (title, true)],
        _ if ids.len() > 1 => vec![(format!("Approved in {} terminals: ", ids.len()), false), (request_of(r), true)],
        _ => vec![("Approved ".into(), false), (request_of(r), true)],
    };
    let value = super::setting_change::edited(m, &n);
    m.stack.edits.remove(&n.id);
    now(m, r, ids, Resolution::Approve { scope }, value, text, w, cx);
}

fn secondary(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    let n = r.n().clone();
    let title = super::setting_change::title(&n).unwrap_or_else(|| n.title.clone());
    let one = vec![n.id.clone()];
    let (ids, res, text): (Vec<String>, Resolution, Vec<(String, bool)>) = match r.shape {
        Shape::Ask | Shape::Blocked if m.stack.not_sent.contains(&r.key) => return act(m, &r.key, Act::Discard, w, cx),
        Shape::Ask | Shape::Blocked => (one, Resolution::Dismiss, vec![("Dismissed ".into(), false), (n.title.clone(), true), (" · the agent keeps waiting".into(), false)]),
        Shape::Perm | Shape::Policy | Shape::Other if r.items.len() > 1 => {
            let ids = ticked(m, r);
            let k = ids.len();
            (ids, Resolution::Deny, vec![(format!("Denied in {k} terminals: "), false), (request_of(r), true)])
        }
        Shape::Perm | Shape::Policy | Shape::Start => (one, Resolution::Deny, vec![("Denied ".into(), false), (request_of(r), true)]),
        Shape::Other if approves(&n) => (one, Resolution::Deny, vec![("Denied ".into(), false), (request_of(r), true)]),
        Shape::Run => (one, Resolution::Deny, vec![("Denied ".into(), false), (if n.commands.len() == 1 { "1 command".into() } else { format!("{} commands", n.commands.len()) }, true)]),
        Shape::Setting => (one, Resolution::Deny, vec![("Kept ".into(), false), (title, true)]),
        Shape::Pair => (one, Resolution::Deny, vec![("Declined pairing with ".into(), false), (super::nearby::pairing_of(&n).map_or(title, |a| a.name), true)]),
        Shape::Share => (one, Resolution::Deny, vec![("Declined ".into(), false), (title, true)]),
        Shape::Rule => (one, Resolution::Deny, vec![("Kept the rule ".into(), false), (title, true)]),
        Shape::Exit | Shape::Secret | Shape::Other => (one, Resolution::Dismiss, vec![("Dismissed ".into(), false), (title, true)]),
        Shape::Note => (one, Resolution::Dismiss, vec![("Read ".into(), false), (title, true)]),
    };
    if ids.is_empty() {
        return;
    }
    hold(m, r, ids, Then::Resolve(res), text, w, cx);
}

/// The waiting rows' keys, before a decision changes them.
fn waiting_keys(m: &MainWindow) -> Vec<String> {
    rows(m).into_iter().map(|r| r.key).collect()
}

/// After row `key` was decided: the next row opens, focus on its title row, if it was the open
/// one. A one-click action on a closed row leaves the open row alone.
fn advance(m: &mut MainWindow, key: &str, before: &[String], w: &mut Window, cx: &mut Context<MainWindow>) {
    m.stack.quiet_until = Some(Instant::now() + QUIET);
    let now: Vec<String> = waiting_keys(m);
    m.stack.last_done = now.is_empty();
    if m.stack.open.as_deref() != Some(key) {
        // the row may still be there (a row of several, some unticked)
        return cx.notify();
    }
    if now.iter().any(|k| k == key) {
        return set_open(m, Some(key.to_string()), cx);
    }
    let i = before.iter().position(|k| k == key).unwrap_or(0);
    let next = before[i + 1..].iter().chain(before[..i].iter().rev()).find(|k| now.contains(k)).cloned().or_else(|| now.first().cloned());
    open_and_fit(m, next, w, cx);
}

fn receipt(m: &MainWindow, r: &Row, ids: Vec<String>, text: Vec<(String, bool)>, hold: Option<Hold>) -> Receipt {
    let _ = m;
    Receipt { key: r.key.clone(), ids, group: r.group, at: r.at, text, session: r.n().session_id.clone(), hold }
}

/// Decide now (approve, restart): `needs_you.resolve` goes out at once.
#[allow(clippy::too_many_arguments)]
fn now(m: &mut MainWindow, r: &Row, ids: Vec<String>, res: Resolution, value: Option<Value>, text: Vec<(String, bool)>, w: &mut Window, cx: &mut Context<MainWindow>) {
    let before = waiting_keys(m);
    for id in &ids {
        m.stack.gone.insert(id.clone(), Instant::now());
        m.resolve_with(id.clone(), res.clone(), value.clone(), cx);
    }
    let rc = receipt(m, r, ids, text, None);
    m.stack.receipts.push(rc);
    advance(m, &r.key, &before, w, cx);
}

/// Decide in a while: the row leaves now, the decision goes out after `HOLD` (or when the inbox
/// closes), and Undo takes it back until then.
#[allow(clippy::too_many_arguments)]
fn hold(m: &mut MainWindow, r: &Row, ids: Vec<String>, then: Then, text: Vec<(String, bool)>, w: &mut Window, cx: &mut Context<MainWindow>) {
    let before = waiting_keys(m);
    if let Then::Resolve(res) = &then {
        for n in r.items.iter().filter(|n| ids.contains(&n.id)) {
            if let Some(sid) = &n.session_id {
                crate::ui::need_anim::note_outcome(m, sid, res);
            }
        }
        if *res == Resolution::Deny {
            crate::sounds::play("denied");
        }
    }
    let items: Vec<NeedsYou> = r.items.iter().filter(|n| ids.contains(&n.id)).cloned().collect();
    m.needs.retain(|n| !ids.contains(&n.id));
    crate::ui::need_anim::sync(m, cx);
    crate::ui::toast::sync(m, cx);
    let rc = receipt(m, r, ids, text, Some(Hold { items, then, due: Instant::now() + HOLD }));
    m.stack.receipts.push(rc);
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(HOLD).await;
        let _ = this.update(cx, |m, cx| commit_due(m, cx));
    })
    .detach();
    advance(m, &r.key, &before, w, cx);
}

/// Send the held decisions whose time has come.
fn commit_due(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let now = Instant::now();
    let mut due = vec![];
    for r in &mut m.stack.receipts {
        if r.hold.as_ref().is_some_and(|h| h.due <= now) {
            due.extend(r.hold.take());
        }
    }
    for h in due {
        commit(m, h, cx);
    }
    cx.notify();
}

fn commit(m: &mut MainWindow, h: Hold, cx: &mut Context<MainWindow>) {
    for n in &h.items {
        m.stack.gone.insert(n.id.clone(), Instant::now());
        m.stack.not_sent.remove(&n.id);
        m.stack.picks.remove(&n.id);
        m.stack.notes.remove(&n.id);
    }
    let refresh = |m: &mut MainWindow, _: Value, _: &mut Window, cx: &mut Context<MainWindow>| m.request_refresh(crate::app::refresh::NEEDS | crate::app::refresh::SESSIONS | crate::app::refresh::RULES, cx);
    match h.then {
        Then::Resolve(res) => {
            for n in &h.items {
                m.rpc("needs_you.resolve", json!({ "id": n.id, "resolution": res }), cx, refresh);
            }
        }
        Then::Queue { session, text } => {
            let ids: Vec<String> = h.items.iter().map(|n| n.id.clone()).collect();
            m.rpc("queue.add", json!({ "session": session, "text": text, "enter": true }), cx, move |m, _, _, cx| {
                for id in ids {
                    quiet_resolve(m, id, cx);
                }
            });
        }
    }
}

/// Close an item the agent's answer already dealt with; an error means midnad got there first.
fn quiet_resolve(m: &mut MainWindow, id: String, cx: &mut Context<MainWindow>) {
    let backend = m.backend.clone();
    cx.spawn(async move |this, cx| {
        let _ = cx.background_executor().spawn(async move { backend.call("needs_you.resolve", json!({ "id": id, "resolution": Resolution::Done })) }).await;
        let _ = this.update(cx, |m, cx| m.request_refresh(crate::app::refresh::NEEDS | crate::app::refresh::SESSIONS, cx));
    })
    .detach();
}

/// ⌘Z: take back the newest decision still held.
fn undo(m: &mut MainWindow, w: &mut Window, cx: &mut Context<MainWindow>) {
    if let Some(i) = m.stack.receipts.iter().rposition(|r| r.hold.is_some()) {
        undo_at(m, i, w, cx);
    }
}

fn undo_at(m: &mut MainWindow, i: usize, w: &mut Window, cx: &mut Context<MainWindow>) {
    if m.stack.receipts.get(i).is_none_or(|r| r.hold.is_none()) {
        return;
    }
    let r = m.stack.receipts.remove(i);
    for n in r.hold.map(|h| h.items).unwrap_or_default() {
        m.stack.gone.remove(&n.id);
        if !m.needs.iter().any(|x| x.id == n.id) {
            m.needs.push(n);
        }
    }
    crate::ui::need_anim::sync(m, cx);
    crate::ui::toast::sync(m, cx);
    m.stack.last_done = false;
    let key = rows(m).into_iter().find(|x| x.key == r.key || r.ids.contains(&x.key)).map(|x| x.key);
    open_and_fit(m, key, w, cx);
}

/// The agent is at its prompt (or between turns), so typed input reaches it.
fn at_prompt(s: Option<&Session>) -> bool {
    s.is_some_and(|s| matches!(s.status.state, StatusState::NeedsYou | StatusState::Idle | StatusState::Done))
}

/// What a Blocked row's answer types: the picked option (and note), or the reply.
fn typed_answer(m: &MainWindow, r: &Row) -> Option<(String, Vec<(String, bool)>)> {
    let note = note_of(m, &r.key);
    let pick = m.stack.picks.get(&r.key).and_then(|&p| options(m, r).get(p).cloned());
    match pick {
        Some(o) if note.is_empty() => Some((format!("{}: {}", o.key, o.label), vec![(format!("{} · {}", o.key, o.label), true)])),
        Some(o) => Some((format!("{}: {} — {note}", o.key, o.label), vec![(format!("{} · {}", o.key, o.label), true), (" with a note".into(), false)])),
        None if !note.is_empty() => Some((note.clone(), vec![(format!("“{note}”"), true)])),
        None => None,
    }
}

/// Send the open question's answer: a structured question through `session.answer_question`,
/// anything else typed into its terminal (`session.input`). Only while the agent waits at its
/// prompt; otherwise the row moves under Not sent, keeping the pick and note.
fn send(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    if !can_send(m, r) {
        if r.shape == Shape::Ask && r.n().question.as_ref().is_some_and(|q| q.count() > 1) {
            return open_terminal(m, r, w, cx);
        }
        return;
    }
    let n = r.n().clone();
    let Some(sid) = n.session_id.clone() else { return m.toast("It has no terminal to answer in", cx) };
    let term = terminal_of(m, &n);
    if !at_prompt(session_of(m, &n)) {
        return not_sent(m, &r.key, w, cx);
    }
    let note = note_of(m, &r.key);
    let pick = m.stack.picks.get(&r.key).copied();
    let (calls, what): (Vec<(&'static str, Value)>, Vec<(String, bool)>) = match (r.shape, n.question.as_ref()) {
        (Shape::Ask, Some(q)) => {
            let label = pick.and_then(|p| q.options.get(p)).map(|o| o.label.clone());
            match (pick, label) {
                (Some(p), Some(l)) => {
                    let mut calls = vec![("session.answer_question", json!({ "id": sid, "answers": [{ "options": [p], "question": q.text }] }))];
                    if !note.is_empty() {
                        calls.push(("queue.add", json!({ "session": sid, "text": note, "enter": true })));
                    }
                    (calls, vec![(format!("{} · {l}", p + 1), true), (if note.is_empty() { "" } else { " with a note" }.into(), false)])
                }
                _ => (vec![("session.answer_question", json!({ "id": sid, "answers": [{ "options": [], "other": note, "question": q.text }] }))], vec![(format!("“{note}”"), true)]),
            }
        }
        _ => {
            let Some((text, what)) = typed_answer(m, r) else { return };
            (vec![("session.input", json!({ "id": sid, "text": text, "enter": true })), ("needs_you.resolve", json!({ "id": n.id, "resolution": Resolution::Done }))], what)
        }
    };
    let before = waiting_keys(m);
    let mut text = vec![("Sent ".to_string(), false)];
    text.extend(what);
    text.push((format!(" to {term}"), false));
    m.stack.gone.insert(n.id.clone(), Instant::now());
    m.needs.retain(|x| x.id != n.id);
    crate::ui::need_anim::sync(m, cx);
    crate::ui::toast::sync(m, cx);
    crate::sounds::play("approved");
    let rc = receipt(m, r, vec![n.id.clone()], text, None);
    m.stack.receipts.push(rc);
    advance(m, &r.key, &before, w, cx);
    let backend = m.backend.clone();
    let key = r.key.clone();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let mut first = true;
                for (method, params) in calls {
                    let r = backend.call(method, params);
                    // only the answer itself has to land; the note and the close are best effort
                    if first {
                        r?;
                    }
                    first = false;
                }
                anyhow::Ok(())
            })
            .await;
        let _ = this.update_in(cx, |m, w, cx| {
            if res.is_err() {
                m.stack.receipts.retain(|x| x.key != key || x.hold.is_some());
                m.stack.gone.remove(&n.id);
                if !m.needs.iter().any(|x| x.id == n.id) {
                    m.needs.push(n.clone());
                }
                crate::ui::need_anim::sync(m, cx);
                not_sent(m, &key, w, cx);
            }
            m.request_refresh(crate::app::refresh::NEEDS | crate::app::refresh::SESSIONS, cx);
        });
    })
    .detach();
}

/// The answer didn't go in: the row moves under Not sent and opens, keeping its pick and note.
fn not_sent(m: &mut MainWindow, key: &str, w: &mut Window, cx: &mut Context<MainWindow>) {
    m.stack.not_sent.insert(key.to_string());
    m.stack.last_done = false;
    open_and_fit(m, Some(key.to_string()), w, cx);
}

/// "Send when it asks again": queue the answer for its next prompt.
fn queue(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    let n = r.n().clone();
    let Some(sid) = n.session_id.clone() else { return };
    let (text, what) = match (r.shape, n.question.as_ref()) {
        (Shape::Ask, Some(q)) => {
            let note = note_of(m, &r.key);
            match m.stack.picks.get(&r.key).and_then(|&p| q.options.get(p).map(|o| (p, o))) {
                Some((p, o)) if note.is_empty() => ((p + 1).to_string(), format!("{}", p + 1) + &format!(" · {}", o.label)),
                Some((p, _)) => (format!("{} — {note}", p + 1), (p + 1).to_string()),
                None if !note.is_empty() => (note.clone(), "your reply".into()),
                None => return,
            }
        }
        _ => match typed_answer(m, r) {
            Some((text, _)) => {
                let k = m.stack.picks.get(&r.key).and_then(|&p| options(m, r).get(p).map(|o| o.key.clone())).unwrap_or_else(|| "your reply".into());
                (text, k)
            }
            None => return,
        },
    };
    let term = terminal_of(m, &n);
    hold(m, r, vec![n.id.clone()], Then::Queue { session: sid, text }, vec![("Queued ".into(), false), (what, true), (format!(" for {term}’s next prompt"), false)], w, cx);
}

/// ⌘O: leave the inbox for the row's terminal.
fn open_terminal(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    let Some(sid) = r.n().session_id.clone() else { return };
    go_to_terminal(m, sid, w, cx);
}

fn go_to_terminal(m: &mut MainWindow, sid: String, w: &mut Window, cx: &mut Context<MainWindow>) {
    m.set_overlay(Overlay::None, w, cx);
    if m.sessions.iter().any(|s| s.id == sid) {
        m.select(sid, w, cx);
    }
}

fn back(m: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    if m.overlay == Overlay::NeedsYou {
        m.set_overlay(Overlay::None, window, cx);
    }
}

/// A pairing card's "Pair as my Mac": confirm it keeping the other Mac as one of yours
/// (`peers.confirm` closes the needs-you item itself). With the drive box ticked, macOS checks
/// it's you first, and the confirm carries `allow_drive`.
fn pair_as_mine(m: &mut MainWindow, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>) {
    let n = r.n().clone();
    let Some(ask) = super::nearby::pairing_of(&n) else { return };
    if !m.stack.drive.contains(&n.id) {
        return confirm_mine(m, &n, &ask.id, false, Some(w), cx);
    }
    if matches!(&m.stack.drive_check, Some((id, DriveCheck::Asking(_))) if *id == n.id) {
        return;
    }
    let asking = crate::local_auth::ask(&format!("let “{}” drive this Mac", ask.name));
    let answer = asking.answer.clone();
    m.stack.drive_check = Some((n.id.clone(), DriveCheck::Asking(asking)));
    let id = n.id.clone();
    cx.spawn(async move |this, cx| {
        let outcome = answer.recv().await.unwrap_or(crate::local_auth::Outcome::Cancelled);
        let _ = this.update(cx, |m, cx| {
            if !matches!(&m.stack.drive_check, Some((i, DriveCheck::Asking(_))) if *i == id) {
                return;
            }
            m.stack.drive_check = match outcome {
                crate::local_auth::Outcome::Allowed => None,
                crate::local_auth::Outcome::Cancelled => Some((id.clone(), DriveCheck::Cancelled)),
                crate::local_auth::Outcome::Failed(e) => Some((id.clone(), DriveCheck::Failed(e))),
            };
            // still waiting (and still ticked): confirm it, wherever the inbox has moved since
            if m.stack.drive_check.is_none()
                && m.stack.drive.contains(&id)
                && let Some(n) = m.needs.iter().find(|x| x.id == id).cloned()
                && let Some(ask) = super::nearby::pairing_of(&n)
            {
                confirm_mine(m, &n, &ask.id, true, None, cx);
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

/// `peers.confirm` as my device (`allow_drive`: also let it drive this Mac); its row becomes a
/// receipt.
fn confirm_mine(m: &mut MainWindow, n: &NeedsYou, pairing: &str, allow_drive: bool, w: Option<&mut Window>, cx: &mut Context<MainWindow>) {
    let before = waiting_keys(m);
    let row = rows(m).into_iter().find(|r| r.key == n.id);
    m.stack.drive.remove(&n.id);
    m.stack.gone.insert(n.id.clone(), Instant::now());
    m.needs.retain(|x| x.id != n.id);
    crate::sounds::play("approved");
    let params = super::nearby::confirm_mine_params(pairing, allow_drive);
    m.rpc("peers.confirm", params, cx, |m, _, _, cx| m.request_refresh(crate::app::refresh::NEEDS, cx));
    if let Some(r) = row {
        let name = super::nearby::pairing_of(n).map_or(n.title.clone(), |a| a.name);
        let rc = receipt(m, &r, vec![n.id.clone()], vec![("Paired with ".into(), false), (name, true), (" as your Mac".into(), false)], None);
        m.stack.receipts.push(rc);
        match w {
            Some(w) => advance(m, &r.key, &before, w, cx),
            None => {
                m.stack.last_done = waiting_keys(m).is_empty();
                if m.stack.open.as_deref() == Some(r.key.as_str()) {
                    let i = before.iter().position(|k| *k == r.key).unwrap_or(0);
                    let next = before.get(i + 1).cloned();
                    set_open(m, next, cx);
                }
            }
        }
    }
    cx.notify();
}

/// A pairing card's drive box: tick or untick it. Unticking takes down a prompt that's up.
fn toggle_drive(m: &mut MainWindow, id: &str, cx: &mut Context<MainWindow>) {
    if !m.stack.drive.remove(id) {
        m.stack.drive.insert(id.to_string());
    }
    if m.stack.drive_check.as_ref().is_some_and(|(i, _)| i == id) {
        m.stack.drive_check = None;
    }
    cx.notify();
}

/// A share card's paste-into / pin-to: accept it into terminal `sid` (`share.accept` closes the
/// needs-you item itself). The row becomes a receipt once it worked.
fn offer_into(m: &mut MainWindow, key: String, sid: String, pin: bool, cx: &mut Context<MainWindow>) {
    let Some(r) = row_of(m, &key) else { return };
    let Some(offer) = super::share::offer_of(r.n()) else { return };
    m.stack.menu = false;
    cx.notify();
    let into = m.sessions.iter().find(|s| s.id == sid).map(|s| s.name.clone()).unwrap_or_default();
    super::share::accept(m, offer.id, Some(sid), pin, cx, move |m, cx| {
        let before = waiting_keys(m);
        let n = r.n().clone();
        m.stack.gone.insert(n.id.clone(), Instant::now());
        m.needs.retain(|x| x.id != n.id);
        crate::sounds::play("approved");
        let rc = receipt(m, &r, vec![n.id.clone()], vec![(if pin { "Pinned " } else { "Pasted " }.into(), false), (n.title.clone(), true), (format!(" into {into}"), false)], None);
        m.stack.receipts.push(rc);
        m.stack.last_done = waiting_keys(m).is_empty();
        if m.stack.open.as_deref() == Some(r.key.as_str()) {
            let i = before.iter().position(|k| *k == r.key).unwrap_or(0);
            set_open(m, before.get(i + 1).cloned(), cx);
        }
        cx.notify();
    });
}

// ------------------------------------------------------------------ keys

fn quiet(m: &MainWindow) -> bool {
    m.stack.quiet_until.is_some_and(|t| Instant::now() < t)
}

fn reply_focused(m: &MainWindow, w: &Window, cx: &App) -> bool {
    m.stack.reply.read(cx).focus.is_focused(w)
}

fn in_body(m: &MainWindow, w: &Window, cx: &App) -> bool {
    m.stack.body.contains_focused(w, cx) || reply_focused(m, w, cx)
}

/// ⌘↩: the open row's primary action. A Review row acts only from inside its body; from its
/// title row the first press moves focus to its buttons.
fn on_approve(m: &mut MainWindow, w: &mut Window, cx: &mut Context<MainWindow>) {
    if quiet(m) {
        return;
    }
    let Some(r) = open_row(m) else { return };
    if review(r.shape) && !m.stack.not_sent.contains(&r.key) && !in_body(m, w, cx) {
        m.stack.body.focus(w, cx);
        let label = primary_label(m, &r);
        m.toast(format!("Press {} again to {}", m.key_label("keys.approve"), label.to_lowercase()), cx);
        return cx.notify();
    }
    primary(m, &r, w, cx);
}

/// ⌘⌫: the open row's ⌘⌫ action (never from a Review row's title row).
fn on_deny(m: &mut MainWindow, w: &mut Window, cx: &mut Context<MainWindow>) {
    if quiet(m) {
        return;
    }
    let Some(r) = open_row(m) else { return };
    if review(r.shape) && !in_body(m, w, cx) {
        return;
    }
    secondary(m, &r, w, cx);
}

fn on_escape(m: &mut MainWindow, w: &mut Window, cx: &mut Context<MainWindow>) {
    if m.stack.row_menu.take().is_some() || std::mem::take(&mut m.stack.menu) {
        return cx.notify();
    }
    if in_body(m, w, cx) {
        m.stack.focus.focus(w, cx);
        return cx.notify();
    }
    back(m, w, cx);
}

fn on_key(m: &mut MainWindow, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<MainWindow>) {
    let ks = &ev.keystroke;
    let md = &ks.modifiers;
    let plain = !md.platform && !md.shift && !md.alt && !md.control;
    let reply = reply_focused(m, w, cx);
    let key = ks.key.as_str();
    let open = open_row(m);
    match key {
        "f10" if md.shift && !md.platform => {
            if let Some(r) = &open {
                let at = m.stack.scroll.bounds_for_item(element_index(m, &r.key).unwrap_or(0)).map(|b| b.origin + point(px(48.), px(36.))).unwrap_or_default();
                m.stack.row_menu = Some((r.key.clone(), at));
                cx.notify();
            }
        }
        "z" if md.secondary() && !md.shift && !reply => undo(m, w, cx),
        "o" if md.secondary() && !md.shift => {
            if let Some(r) = &open {
                open_terminal(m, r, w, cx);
            }
        }
        "enter" if plain && reply => {
            if let Some(r) = &open
                && !quiet(m)
            {
                primary(m, r, w, cx);
            }
        }
        "enter" if plain => {
            // into the row: its reply field, else its buttons
            match &open {
                Some(r) if matches!(r.shape, Shape::Ask | Shape::Blocked) => {
                    let f = m.stack.reply.read(cx).focus.clone();
                    f.focus(w, cx);
                }
                Some(_) => m.stack.body.focus(w, cx),
                None => return,
            }
            cx.notify();
        }
        "up" | "down" if plain && !reply => {
            let opts = open.as_ref().map(|r| options(m, r)).unwrap_or_default();
            match &open {
                Some(r) if !opts.is_empty() && m.stack.body.contains_focused(w, cx) => {
                    let cur = m.stack.picks.get(&r.key).copied();
                    let i = match cur {
                        None => 0,
                        Some(i) if key == "down" => (i + 1).min(opts.len() - 1),
                        Some(i) => i.saturating_sub(1),
                    };
                    m.stack.picks.insert(r.key.clone(), i);
                    cx.notify();
                }
                _ => step(m, key == "down", w, cx),
            }
        }
        _ if plain && !reply && key.chars().count() == 1 => {
            let Some(r) = &open else { return };
            let opts = options(m, r);
            let Some(i) = opts.iter().position(|o| o.key.eq_ignore_ascii_case(key)) else { return };
            m.stack.picks.insert(r.key.clone(), i);
            if !m.stack.body.contains_focused(w, cx) {
                m.stack.body.focus(w, cx);
            }
            cx.notify();
        }
        _ => return,
    }
    cx.stop_propagation();
}

// ------------------------------------------------------------------ view

fn kbd(t: &Theme, s: impl Into<SharedString>) -> Div {
    div().text_size(px(11.)).text_color(t.dim).font_weight(FontWeight::NORMAL).child(s.into())
}

/// A button (`.btn`): min 30 high so larger text grows it.
fn btn(t: &Theme, id: impl Into<ElementId>, label: impl Into<SharedString>, key: Option<String>) -> Stateful<Div> {
    let raised = t.raised;
    plain_btn(t, id, label, key).cursor_pointer().hover(move |s| s.bg(raised))
}

/// A button without its hover (gpui takes one hover style per element).
fn plain_btn(t: &Theme, id: impl Into<ElementId>, label: impl Into<SharedString>, key: Option<String>) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    div()
        .id(id.clone())
        .node(Role::Button, id.to_string(), label.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .min_h(px(30.))
        .px(px(12.))
        .py(px(4.))
        .rounded(px(7.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
        .when_some(key, |d, k| d.child(kbd(t, k)))
}

/// The primary button (`.btn.pri`); dimmed and inert while `on` is false.
fn pri(t: &Theme, id: impl Into<ElementId>, label: impl Into<SharedString>, key: String, on: bool, ring: bool) -> Stateful<Div> {
    let b = plain_btn(t, id, label, None);
    if on {
        b.bg(t.accent).border_color(if ring { t.fg } else { t.accent }).text_color(t.accent_fg).cursor_pointer().hover(|s| s.opacity(0.92)).child(kbd(t, key).text_color(t.accent_fg.opacity(0.8)))
    } else {
        b.text_color(t.dim).child(kbd(t, key))
    }
}

/// A text link (`.lnk`).
fn lnk(t: &Theme, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    div().id(id.clone()).node(Role::Link, id.to_string(), label.clone()).flex().flex_none().items_center().gap(px(6.)).min_h(px(24.)).px(px(4.)).rounded(px(5.)).text_color(t.accent).font_weight(FontWeight::SEMIBOLD).cursor_pointer().hover(|s| s.bg(t.accent_soft)).child(label)
}

/// A code block (`.code`): lines of mono text, error lines in red.
fn code(t: &Theme, lines: &[String], tint: bool) -> Div {
    let mut b = div().flex().flex_col().px(px(10.)).py(px(8.)).border_1().border_color(t.line).rounded(px(7.)).bg(t.term).font_family(t.mono_font.clone()).text_size(px(12.)).line_height(px(18.));
    for l in lines {
        let color = if !tint {
            t.fg
        } else if l.contains("error") || l.contains("Error") || l.contains("panicked") || l.starts_with("exit ") {
            t.err
        } else if l.trim_start().starts_with('⏺') {
            t.accent
        } else if l.trim_start().starts_with('⎿') || l.trim_start().starts_with('✻') || l.starts_with('>') {
            t.dim
        } else {
            t.fg
        };
        b = b.child(div().text_color(color).child(if l.is_empty() { " ".to_string() } else { l.clone() }));
    }
    b
}

fn para(s: impl Into<SharedString>) -> Div {
    div().max_w(px(BODY_W)).text_size(px(13.5)).line_height(px(20.)).child(s.into())
}

/// Where the list's `i`th child shows now: gpui keeps its laid-out bounds, before the scroll.
fn shown_at(h: &ScrollHandle, i: usize) -> Option<Bounds<Pixels>> {
    h.bounds_for_item(i).map(|b| Bounds { origin: b.origin + h.offset(), size: b.size })
}

pub fn render(m: &mut MainWindow, t: &Theme, window: &mut Window, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    m.stack.gone.retain(|_, at| at.elapsed() < Duration::from_secs(5));
    // The open row was decided elsewhere: nothing is open (the list stays where it was).
    if let Some(k) = m.stack.open.clone()
        && row_of(m, &k).is_none()
    {
        m.stack.open = None;
    }
    // A row opened from outside: once laid out open, bring its top up if it doesn't fit.
    if let Some((key, frames)) = m.stack.fit.clone() {
        match (frames, element_index(m, &key)) {
            (0, Some(_)) => {
                m.stack.fit = Some((key, 1));
                cx.notify();
            }
            (_, Some(i)) => {
                m.stack.fit = None;
                let view = m.stack.scroll.bounds();
                if let Some(b) = shown_at(&m.stack.scroll, i)
                    && (b.top() < view.top() || b.bottom() > view.bottom())
                {
                    m.stack.scroll.scroll_to_top_of_item(i);
                    cx.notify();
                }
            }
            _ => m.stack.fit = None,
        }
    }
    let small = window.viewport_size().width < px(900.);
    // The open row runs past the pane's bottom edge: its bar sticks there (from last frame's
    // layout; a scroll redraws).
    m.stack.stuck = m.stack.open.clone().and_then(|k| element_index(m, &k)).and_then(|i| {
        let view = m.stack.scroll.bounds();
        let b = shown_at(&m.stack.scroll, i)?;
        (b.bottom() > view.bottom() + px(1.) && b.top() < view.bottom() - px(120.)).then(|| (b.left() - view.left(), b.size.width))
    });
    let m = &*m;
    let rows = rows(m);
    let count = rows.iter().filter(|r| r.group.counts()).count();
    let body: AnyElement = if rows.is_empty() && m.stack.receipts.is_empty() {
        empty(t, m.stack.last_done, small, window.viewport_size().height * 0.14, cx).into_any_element()
    } else {
        list(m, t, small, window, cx).into_any_element()
    };
    let sticky = m.stack.stuck.and_then(|(x, width)| {
        let r = row_of(m, m.stack.open.as_deref()?)?;
        Some(
            div()
                .id("ny-stuck")
                .absolute()
                .bottom_0()
                .left(x)
                .w(width)
                .bg(t.raised)
                .border_t_1()
                .border_l_1()
                .border_r_1()
                .border_color(t.line)
                .child(div().absolute().left(px(-1.)).top_0().bottom(px(10.)).w(px(2.)).bg(t.accent))
                .child(acts(m, t, &r, small, true, window, cx)),
        )
    });
    let body = div().relative().flex_1().min_h_0().flex().flex_col().child(body).children(sticky);
    let menu = m.stack.row_menu.as_ref().and_then(|(key, at)| row_of(m, key).map(|r| (r, *at))).map(|(r, at)| row_menu(m, t, &r, at, cx));

    div()
        .id("needs-you")
        .node(Role::Dialog, "needs-you-panel", "Needs you")
        .key_context(overlay_context(Kind::Modal, overlay::NEEDS_YOU))
        .track_focus(&m.stack.focus)
        .on_key_down(cx.listener(on_key))
        .on_action(cx.listener(|m, _: &crate::actions::ApproveOnce, w, cx| on_approve(m, w, cx)))
        .on_action(cx.listener(|m, _: &crate::actions::Deny, w, cx| on_deny(m, w, cx)))
        .on_action(cx.listener(|m, _: &crate::actions::NextNeedsYou, w, cx| {
            skip(m, cx);
            m.stack.focus.focus(w, cx);
        }))
        .on_action(cx.listener(|m, _: &crate::actions::Dismiss, w, cx| on_escape(m, w, cx)))
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(t.bg)
        .child(top(t, count, small, cx))
        .child(body)
        .children(menu)
}

/// The top bar: title, count, Back.
fn top(t: &Theme, count: usize, small: bool, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .min_h(px(44.))
        .pl(px(if small { 14. } else { 24. }))
        .pr(px(10.))
        .border_b_1()
        .border_color(t.line)
        .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Needs you"))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_h(px(18.))
                .min_w(px(20.))
                .px(px(6.))
                .rounded(px(9.))
                // all clear: a quiet 0, not the need colour
                .bg(if count > 0 { t.need.opacity(0.16) } else { t.line })
                .text_color(if count > 0 { t.need } else { t.dim })
                .text_size(px(11.5))
                .font_weight(FontWeight::BOLD)
                .child(count.to_string()),
        )
        .child(div().flex_1())
        .child(
            div()
                .id("ny-back")
                .node(Role::Button, "ny-back", "Back")
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(28.))
                .px(px(8.))
                .rounded(px(7.))
                .text_color(t.dim)
                .cursor_pointer()
                .hover(|s| s.bg(t.raised))
                .on_click(cx.listener(|m, _, w, cx| back(m, w, cx)))
                .child("Back")
                .child(kbd(t, "Esc")),
        )
}

/// The scrolling list: a header per group, then its rows and receipts.
fn list(m: &MainWindow, t: &Theme, small: bool, w: &mut Window, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let lines = lines(m);
    let mut v = div().id("ny-list").node(Role::List, "ny-list", "Needs you").flex_1().min_h_0().overflow_y_scroll().track_scroll(&m.stack.scroll).flex().flex_col().px(px(if small { 12. } else { 24. })).pt(px(4.)).pb(px(40.));
    let mut last: Option<Group> = None;
    for (g, line) in &lines {
        if last != Some(*g) {
            last = Some(*g);
            let waiting = lines.iter().filter(|(x, l)| x == g && matches!(l, Line::Row(_))).count();
            v = v.child(group_head(t, *g, waiting));
        }
        v = v.child(match line {
            Line::Row(r) => row(m, t, r, small, w, cx).into_any_element(),
            Line::Receipt(i) => receipt_line(m, t, *i, cx).into_any_element(),
        });
    }
    if lines.iter().all(|(_, l)| matches!(l, Line::Receipt(_))) {
        v = v.child(div().w_full().max_w(px(MAX_W)).child(empty(t, true, small, px(28.), cx)));
    }
    v
}

fn group_head(t: &Theme, g: Group, waiting: usize) -> Div {
    div()
        .w_full()
        .max_w(px(MAX_W))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .pt(px(18.))
        .pb(px(6.))
        .pl(px(18.))
        .text_size(px(11.))
        .text_color(t.dim)
        .child(div().font_weight(FontWeight::BOLD).child(g.name().to_uppercase()))
        // notes ask nothing and a not-sent answer is already given: neither is counted
        .when(waiting > 0 && !matches!(g, Group::Notes | Group::NotSent), |d| d.child(waiting.to_string()))
        .child(if waiting > 0 { g.why() } else { "done" })
        .child(div().flex_1().h(px(1.)).bg(t.line))
}

/// One row: closed, its title, meta and button; open, its body and buttons under it.
fn row(m: &MainWindow, t: &Theme, r: &Row, small: bool, w: &mut Window, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let n = r.n();
    let open = m.stack.open.as_deref() == Some(r.key.as_str());
    let mt = meta(m, t, r);
    let not_sent = r.group == Group::NotSent;
    let dot = match r.shape {
        _ if not_sent => div().size(px(8.)).rounded_full().bg(t.work),
        Shape::Exit => div().size(px(8.)).rounded_full().bg(t.err),
        Shape::Note | Shape::Other => div().size(px(8.)).rounded_full().border_1().border_color(t.dim),
        _ => div().size(px(8.)).rounded_full().bg(t.need),
    };
    let title = super::setting_change::title(n).unwrap_or_else(|| n.title.clone());
    let name = title.clone();
    let header = n.question.as_ref().map(|q| q.header.clone()).filter(|h| !h.is_empty());
    let local = n.local_only;
    let mut rest = format!(" · {} · {}", row_where(m, r), since_short(&n.created_at));
    if local {
        rest.push_str(" · local only");
    }
    let meta_line = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(12.))
        .text_color(t.dim)
        .when_some(header, |d, h| d.child(div().flex_none().px(px(5.)).rounded(px(4.)).border_1().border_color(t.line).text_color(t.fg).font_weight(FontWeight::SEMIBOLD).child(h)))
        .child(div().flex().min_w_0().child(div().flex_none().text_color(mt.color).font_weight(FontWeight::SEMIBOLD).child(mt.label)).child(div().min_w_0().truncate().child(rest)));
    let key = r.key.clone();
    let k2 = r.key.clone();
    let (glyph, label, at_once) = row_button(m, r);
    let k3 = r.key.clone();
    let button = (!open).then(|| {
        div()
            .id(SharedString::from(format!("ny-act-{}", r.key)))
            .node(Role::Button, format!("ny-act-{}", r.key), label)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .min_w(px(84.))
            .min_h(px(28.))
            .px(px(12.))
            .py(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.bg(t.raised))
            .on_click(cx.listener(move |m, _, w, cx| {
                cx.stop_propagation();
                act(m, &k3, if at_once { Act::Primary } else { Act::Open }, w, cx);
            }))
            .when_some(glyph, |d, g| d.child(div().text_color(t.dim).child(g)))
            .child(label)
    });
    let head = div()
        .id(SharedString::from(format!("ny-hdr-{}", r.key)))
        .node(Role::Button, format!("ny-hdr-{}", r.key), title.clone())
        .aria_expanded(open)
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(44.))
        .pl(px(10.))
        .pr(px(8.))
        .py(px(6.))
        .cursor_pointer()
        .on_click(cx.listener(move |m, _, w, cx| toggle(m, key.clone(), w, cx)))
        .child(div().w(px(12.)).flex_none().flex().justify_center().when(open, |d| d.mt(px(6.)).self_start()).child(dot))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(if open {
                    div().text_size(px(15.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).child(title)
                } else {
                    div().truncate().font_weight(FontWeight::SEMIBOLD).child(title)
                })
                .child(meta_line),
        )
        .children(button);

    div()
        .id(SharedString::from(format!("ny-row-{}", r.key)))
        .node(Role::ListItem, format!("ny-row-{}", r.key), name)
        .relative()
        .w_full()
        .max_w(px(MAX_W))
        .flex()
        .flex_none()
        .flex_col()
        .mt(px(2.))
        .rounded(px(10.))
        .border_1()
        .border_color(if open { t.line } else { transparent_black() })
        .when(open, |d| d.bg(t.raised))
        .when(!open, |d| d.hover(|s| s.bg(t.raised.opacity(0.5))))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |m, ev: &MouseDownEvent, _, cx| {
                m.stack.row_menu = Some((k2.clone(), ev.position));
                cx.notify();
            }),
        )
        .when(open, |d| d.child(div().absolute().left(px(-1.)).top(px(10.)).bottom(px(10.)).w(px(2.)).rounded(px(1.)).bg(t.accent)))
        .child(head)
        .when(open, |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("ny-body-{}", r.key)))
                    .track_focus(&m.stack.body)
                    .flex()
                    .flex_col()
                    .child(body(m, t, r, small, w, cx))
                    .child(acts(m, t, r, small, m.stack.stuck.is_none(), w, cx)),
            )
        })
}

/// The open row's body: what it asks, in full, and the controls to answer it.
fn body(m: &MainWindow, t: &Theme, r: &Row, small: bool, w: &mut Window, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let n = r.n();
    let sess = session_of(m, n);
    let who = commands::who(n, sess);
    // the design's 72ch column: options, code, the reply field and boxes all stop at it
    let (pl, pr) = if small { (14., 12.) } else { (32., 16.) };
    let mut b = div().flex().flex_col().gap(px(10.)).max_w(px(BODY_W + pl + pr)).pl(px(pl)).pr(px(pr)).pt(px(2.)).pb(px(4.));
    match r.shape {
        Shape::Ask | Shape::Blocked => b = answer_body(m, t, r, w, cx, b),
        Shape::Policy | Shape::Other => {
            if !n.detail.is_empty() {
                b = b.child(para(n.detail.clone()));
            }
            if let Some(a) = n.approval.as_ref().filter(|a| !a.action.value.is_empty()) {
                b = b.child(code(t, &a.action.value.lines().map(str::to_string).collect::<Vec<_>>(), false));
                let mut req = div().flex().flex_wrap().gap(px(6.)).text_size(px(12.)).text_color(t.dim).child("Request").child(div().font_family(t.mono_font.clone()).child(a.action.kind.clone()));
                if let Some(rule) = &a.matched_rule {
                    req = req.child(format!("· rule {rule} asks for this"));
                }
                b = b.child(req);
            }
            if r.items.len() > 1 {
                b = b.child(terms(m, t, r, cx));
            }
        }
        Shape::Perm => {
            let request = n.approval.as_ref().map(|a| a.action.value.clone()).filter(|v| !v.is_empty());
            match request {
                Some(v) => b = b.child(code(t, &v.lines().map(str::to_string).collect::<Vec<_>>(), false)),
                None if !n.detail.is_empty() => b = b.child(para(n.detail.clone())),
                None => {}
            }
            b = b.child(terms(m, t, r, cx));
            let excerpt = n.screen_excerpt.clone().filter(|e| e.iter().any(|l| !l.trim().is_empty()));
            if let Some(lines) = excerpt {
                let shown = m.stack.tail.contains(&r.key);
                let key = r.key.clone();
                b = b.child(
                    div().flex().child(lnk(t, "ny-tail", if shown { "Hide last terminal lines" } else { "Show last terminal lines" }).on_click(cx.listener(move |m, _, _, cx| {
                        if !m.stack.tail.remove(&key) {
                            m.stack.tail.insert(key.clone());
                        }
                        cx.notify();
                    }))),
                );
                if shown {
                    let tail: Vec<String> = lines.iter().skip(lines.len().saturating_sub(TAIL)).cloned().collect();
                    b = b.child(code(t, &tail, true));
                }
            }
            if too_long(n) {
                b = b.child(div().text_size(px(12.)).text_color(t.dim).child(os("This one's longer than fits here: answer it in its terminal (⌘O).", "This one's longer than fits here: answer it in its terminal (Ctrl+O).")));
            }
        }
        Shape::Setting => b = b.child(super::setting_change::panel(m, t, n, cx)),
        Shape::Pair => {
            if let Some(ask) = super::nearby::pairing_of(n) {
                let ticked = m.stack.drive.contains(&n.id);
                let id = n.id.clone();
                let check = m.stack.drive_check.as_ref().filter(|(i, _)| *i == n.id).map(|(_, c)| match c {
                    DriveCheck::Asking(_) => ("Confirm with Touch ID or your password…".to_string(), t.need),
                    DriveCheck::Cancelled => ("Cancelled, so nothing was paired. Pair as my Mac asks again.".into(), t.dim),
                    DriveCheck::Failed(e) => (format!("{}. Nothing was paired.", e.trim_end_matches('.')), t.err),
                });
                b = b
                    .child(super::nearby::panel(t, &ask, &n.detail))
                    .child(super::nearby::drive_box(t, "ny-pair-drive", &ask.name, "this Mac", ticked).on_click(cx.listener(move |m, _, _, cx| toggle_drive(m, &id, cx))))
                    .children(check.map(|(s, c)| div().text_size(px(12.)).text_color(c).child(s)));
            }
        }
        Shape::Share => {
            if let Some(offer) = super::share::offer_of(n) {
                b = b.child(super::share::panel(m, t, &offer));
            }
        }
        Shape::Run => {
            let where_ = terminal_of(m, n);
            b = b
                .child(para(run_heading(&who, n.commands.len())))
                .child(run_commands(t, &n.commands))
                .child(div().text_size(px(12.)).text_color(t.dim).child(format!("Runs in {where_}, as you, once it is idle")));
        }
        Shape::Exit => {
            let mut lines: Vec<String> = n.screen_excerpt.clone().unwrap_or_default();
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if lines.len() > TAIL * 2 {
                lines.drain(..lines.len() - TAIL * 2);
            }
            let cmd = sess.map(|s| s.command.join(" ")).filter(|c| !c.is_empty());
            let status = match (cmd, sess.and_then(|s| s.status.exit_code)) {
                (Some(c), Some(code)) => Some(format!("{c} exited with code {code} · {} ago", since_short(&n.created_at))),
                (Some(c), None) => Some(format!("{c} · {} ago", since_short(&n.created_at))),
                _ => None,
            };
            if !n.detail.is_empty() {
                b = b.child(para(n.detail.clone()));
            }
            if !lines.is_empty() || status.is_some() {
                lines.extend(status.map(|s| format!("> {s}")));
                b = b.child(code(t, &lines, true));
            }
        }
        Shape::Rule | Shape::Start | Shape::Secret | Shape::Note => {
            if !n.detail.is_empty() {
                b = b.child(para(n.detail.clone()));
            }
        }
    }
    b
}

/// A question's body: its text, its options as cards, the reply field.
fn answer_body(m: &MainWindow, t: &Theme, r: &Row, w: &mut Window, cx: &mut Context<MainWindow>, mut b: Div) -> Div {
    let n = r.n();
    let opts = options(m, r);
    let pick = m.stack.picks.get(&r.key).copied();
    let parsed = r.shape == Shape::Blocked && parse_letters(&n.detail).is_some();
    let raw = m.stack.raw.contains(&r.key);
    match (r.shape, n.question.as_ref()) {
        (Shape::Ask, Some(q)) if q.count() > 1 => {
            for (i, q) in q.all().enumerate() {
                b = b.child(para(format!("{}. {}", i + 1, q.text)));
            }
            b = b.child(div().text_size(px(12.)).text_color(t.dim).child(format!("It asks {} questions at once: answer them in its terminal ({}).", q.count(), glyph_keys("⌘O"))));
            return b;
        }
        (Shape::Ask, Some(q)) => {
            if q.text != n.title {
                b = b.child(para(q.text.clone()));
            }
        }
        _ if raw || !parsed => {
            if !n.detail.is_empty() {
                b = b.child(div().px(px(10.)).py(px(8.)).border_1().border_color(t.line).rounded(px(7.)).bg(t.term).text_size(px(13.)).line_height(px(19.)).child(n.detail.clone()));
            }
        }
        _ => {
            let intro = parse_letters(&n.detail).map(|(i, _)| i).unwrap_or_default();
            if !intro.is_empty() && intro.trim() != n.title.trim() {
                b = b.child(para(intro));
            }
        }
    }
    if !opts.is_empty() {
        let mut list = div().flex().flex_col().gap(px(6.));
        for (i, o) in opts.iter().enumerate() {
            let on = pick == Some(i);
            let key = r.key.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("ny-opt-{i}")))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .pl(px(10.))
                    .pr(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if on { t.accent } else { t.edge })
                    .bg(if on { t.accent_soft } else { t.panel })
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .on_click(cx.listener(move |m, _, w, cx| {
                        m.stack.picks.insert(key.clone(), i);
                        m.stack.body.focus(w, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if on { t.accent } else { t.line })
                            .bg(if on { t.accent } else { t.raised })
                            .text_color(if on { t.accent_fg } else { t.fg })
                            .font_family(t.mono_font.clone())
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(o.key.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .pt(px(2.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(o.label.clone()))
                            .when(!o.desc.is_empty(), |d| d.child(div().text_size(px(12.5)).line_height(px(18.)).text_color(t.dim).child(o.desc.clone()))),
                    ),
            );
        }
        b = b.child(list);
        let (a, z) = (opts.first().map(|o| o.key.clone()).unwrap_or_default(), opts.last().map(|o| o.key.clone()).unwrap_or_default());
        b = b.child(div().text_size(px(12.)).text_color(t.dim).child(format!("Press {a}–{z} or the arrow keys to pick.")));
    }
    if m.stack.not_sent.contains(&r.key) {
        b = b.child(
            div()
                .flex()
                .gap(px(6.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(t.err.opacity(0.12))
                .text_size(px(13.))
                .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(t.err).child("Not sent."))
                .child(div().flex_1().min_w_0().child("The agent went back to work before it got your reply. Your reply is kept.")),
        );
    }
    if parsed {
        let key = r.key.clone();
        b = b.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(t.dim)
                .child("Options read from the agent's message.")
                .child(lnk(t, "ny-raw", if raw { "Show as options" } else { "Show as written" }).text_size(px(12.)).on_click(cx.listener(move |m, _, _, cx| {
                    if !m.stack.raw.remove(&key) {
                        m.stack.raw.insert(key.clone());
                        m.stack.picks.remove(&key);
                    }
                    cx.notify();
                }))),
        );
    }
    let focused = m.stack.reply.read(cx).focus.is_focused(w);
    let label = if r.shape == Shape::Ask { "Other: answer in your own words" } else if opts.is_empty() { "Reply in your own words" } else { "Add a note, or reply in your own words" };
    let field = m.stack.reply.clone();
    let f2 = m.stack.reply.read(cx).focus.clone();
    b.child(div().text_size(px(12.)).text_color(t.dim).child(label)).child(
        div()
            .id("ny-reply")
            .min_h(px(34.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(7.))
            .border_1()
            .border_color(if focused { t.accent } else { t.edge })
            .bg(t.term)
            .cursor_text()
            .on_click(move |_, w, cx| f2.focus(w, cx))
            .child(field),
    )
}

/// A row of several terminals: a tick per terminal, ticked at first.
fn terms(m: &MainWindow, t: &Theme, r: &Row, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let mut v = div().flex().flex_col();
    for (i, n) in r.items.iter().enumerate() {
        let on = !m.stack.unticked.contains(&n.id);
        let id = n.id.clone();
        let sid = n.session_id.clone();
        let sess = session_of(m, n);
        let project = project_name(m, sess.and_then(|s| s.project_id.as_deref()).or(n.project_id.as_deref()));
        let name = sess.map(|s| s.name.clone()).unwrap_or_else(|| n.title.clone());
        v = v.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(32.))
                .text_size(px(13.))
                .when(r.items.len() > 1, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("ny-tick-{i}")))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |m, _, _, cx| {
                                if !m.stack.unticked.remove(&id) {
                                    m.stack.unticked.insert(id.clone());
                                }
                                cx.notify();
                            }))
                            .child(if on {
                                div().size(px(14.)).rounded(px(3.)).bg(t.accent).flex().items_center().justify_center().child(crate::icons::Icon::Check.el(10., t.accent_fg))
                            } else {
                                div().size(px(14.)).rounded(px(3.)).border(px(1.5)).border_color(t.dim)
                            }),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(div().flex().gap(px(4.)).child(div().text_color(t.dim).child(format!("{project} ›"))).child(name)))
                .child(div().flex_none().text_size(px(12.)).text_color(t.dim).child(since_short(&n.created_at)))
                .when_some(sid, |d, sid| d.child(lnk(t, SharedString::from(format!("ny-term-{i}")), "Open").on_click(cx.listener(move |m, _, w, cx| go_to_terminal(m, sid.clone(), w, cx))))),
        );
    }
    v
}

/// A run request's heading: who asks, and how many commands.
fn run_heading(who: &str, count: usize) -> String {
    match count {
        1 => format!("{who} asks you to run this command"),
        n => format!("{who} asks you to run these {n} commands, in order"),
    }
}

/// The exact commands a run request types, each whole on its own line (never cut short: the
/// human decides on exactly what runs).
fn run_commands(t: &Theme, commands: &[String]) -> impl IntoElement {
    let mut body = div().flex().flex_col().gap(px(4.)).px(px(10.)).py(px(8.)).font_family(t.mono_font.clone()).text_size(px(12.)).line_height(px(18.));
    for c in commands {
        body = body.child(div().flex().gap(px(8.)).child(div().flex_none().text_color(t.dim).child("!")).child(div().flex_1().min_w_0().text_color(t.fg).child(c.clone())));
    }
    div().rounded(px(7.)).border_1().border_color(t.line).bg(t.term).max_h(px(220.)).overflow_hidden().child(body)
}

/// The open row's buttons, right under its body.
/// `menus`: false for the row's own bar while a stuck copy of it shows at the pane's bottom
/// edge, so a menu opens from the bar you can see.
fn acts(m: &MainWindow, t: &Theme, r: &Row, small: bool, menus: bool, w: &mut Window, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let n = r.n();
    let approve_key = m.key_label("keys.approve");
    let deny_key = m.key_label("keys.deny");
    let ring = m.stack.body.contains_focused(w, cx) && !m.stack.reply.read(cx).focus.is_focused(w);
    let not_sent = m.stack.not_sent.contains(&r.key);
    let mut bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .pl(px(if small { 14. } else { 32. }))
        .pr(px(if small { 12. } else { 16. }))
        .pt(px(10.))
        .pb(px(12.))
        .rounded_b(px(10.));
    let k = |a: Act| {
        let key = r.key.clone();
        cx.listener(move |m, _: &ClickEvent, w, cx| act(m, &key, a.clone(), w, cx))
    };
    let mac = that_mac(m);
    if let Some(mac) = decide_at(mac.as_deref(), n).filter(|_| group_of(r.shape, false) == Group::Decide) {
        // approving it is done at that Mac; denying works from here, and a message can still be
        // answered (`share.send` runs on that Mac)
        bar = bar.child(plain_btn(t, "ny-decide", format!("Decide at {mac}"), None).text_color(t.dim));
        if let Some(offer) = super::share::offer_of(n).filter(|o| o.kind == ShareKind::Message) {
            let (id, peer) = (offer.id.clone(), super::share::offer_peer(m, &offer));
            bar = bar.child(btn(t, "ny-share-reply", "Reply…", None).on_click(cx.listener(move |m, _, w, cx| super::share::open_message(m, Some(id.clone()), Some(peer.clone()), None, w, cx))));
        }
        if let Some(l) = secondary_label(r) {
            bar = bar.child(btn(t, "ny-deny", l, Some(deny_key.clone())).on_click(k(Act::Secondary)));
        }
    } else if not_sent {
        bar = bar.child(pri(t, "ny-primary", "Open terminal", approve_key.clone(), true, ring).when(!small, |d| d.min_w(px(132.))).on_click(k(Act::Term))).child(btn(t, "ny-queue", "Send when it asks again", None).on_click(k(Act::Queue)));
    } else {
        let can = match r.shape {
            Shape::Ask | Shape::Blocked => can_send(m, r),
            Shape::Perm | Shape::Policy => !ticked(m, r).is_empty(),
            _ => true,
        };
        let label = primary_label(m, r);
        let asking = matches!(&m.stack.drive_check, Some((i, DriveCheck::Asking(_))) if *i == n.id);
        let scopes = matches!(r.shape, Shape::Perm | Shape::Policy) && approves(n) && !is_trust(&n.title);
        let mut p = div().relative().child(pri(t, "ny-primary", label, approve_key.clone(), can, ring).when(!small, |d| d.min_w(px(132.))).when(can, |d| d.on_click(k(Act::Primary))));
        if scopes && menus && m.stack.menu {
            let session_name = session_of(m, n).map(|s| s.name.clone()).unwrap_or_else(|| "it".into());
            let options: Vec<(&str, String, ApprovalScope)> = vec![
                ("Approve once", approve_key.clone(), ApprovalScope::Once),
                ("Approve for 15 minutes", "this command".into(), ApprovalScope::Minutes { minutes: 15 }),
                ("Approve for 1 hour", "this command".into(), ApprovalScope::Minutes { minutes: 60 }),
                ("Approve for this session", format!("until {session_name} exits"), ApprovalScope::Session),
                ("Always approve", "adds a rule".into(), ApprovalScope::Always),
            ];
            let mut menu = super::sidebar::menu_box(t).min_w(px(270.));
            for (i, (label, hint, scope)) in options.into_iter().enumerate() {
                menu = menu.child(super::sidebar::menu_item(t, &format!("ny-approve-opt-{i}"), label, &hint, k(Act::Scope(scope))));
            }
            p = p.child(div().absolute().left_0().top(px(36.)).child(deferred(menu).with_priority(3)));
        }
        bar = bar.child(p);
        match r.shape {
            Shape::Pair => {
                let key = r.key.clone();
                bar = bar.child(btn(t, "ny-pair-mine", if asking { "Waiting…" } else { "Pair as my Mac" }, None).on_click(cx.listener(move |m, _, w, cx| {
                    if let Some(r) = row_of(m, &key) {
                        pair_as_mine(m, &r, w, cx);
                    }
                })));
            }
            Shape::Share => {
                if let Some(offer) = super::share::offer_of(n) {
                    let chooser = |id: &'static str, label: &str, pin: bool| {
                        let key = r.key.clone();
                        let menu = (menus && m.stack.menu).then(|| {
                            let pick = move |m: &mut MainWindow, sid: String, cx: &mut Context<MainWindow>| offer_into(m, key.clone(), sid, pin, cx);
                            div().absolute().left_0().top(px(36.)).child(deferred(super::share::chooser(m, t, id, pick, cx)).with_priority(3))
                        });
                        div()
                            .relative()
                            .child(btn(t, id, label.to_string(), None).on_click(cx.listener(|m, _, _, cx| {
                                m.stack.menu = !m.stack.menu;
                                cx.notify();
                            })))
                            .children(menu)
                    };
                    match offer.kind {
                        ShareKind::Message => {
                            let (id, peer, need) = (offer.id.clone(), super::share::offer_peer(m, &offer), n.id.clone());
                            bar = bar.child(btn(t, "ny-share-reply", "Reply…", None).on_click(cx.listener(move |m, _, w, cx| super::share::open_message(m, Some(id.clone()), Some(peer.clone()), Some(need.clone()), w, cx))));
                        }
                        ShareKind::Snippet => bar = bar.child(chooser("ny-share-into", "Paste into…", false)),
                        ShareKind::Link => bar = bar.child(chooser("ny-share-pin", "Pin to…", true)),
                        _ => {}
                    }
                }
            }
            Shape::Perm | Shape::Policy if scopes => bar = bar.child(btn(t, "ny-always", "Always allow", None).on_click(k(Act::Always))),
            _ => {}
        }
        if let Some(l) = secondary_label(r) {
            bar = bar.child(btn(t, "ny-deny", l, Some(deny_key.clone())).on_click(k(Act::Secondary)));
        }
    }
    bar = bar.child(div().flex_1());
    if n.session_id.is_some() && !not_sent {
        bar = bar.child(btn(t, "ny-open", "Open terminal", Some(glyph_keys("⌘O"))).on_click(k(Act::Term)));
    }
    let key = r.key.clone();
    bar.child(
        btn(t, "ny-more", "⋯", None).w(px(30.)).px(px(0.)).justify_center().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |m, ev: &MouseDownEvent, _, cx| {
                m.stack.row_menu = Some((key.clone(), ev.position));
                cx.stop_propagation();
                cx.notify();
            }),
        ),
    )
}

/// The right-click / ⋯ / Shift+F10 menu: the row's actions, its terminal, copy, dismiss.
fn row_menu(m: &MainWindow, t: &Theme, r: &Row, at: Point<Pixels>, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let open = m.stack.open.as_deref() == Some(r.key.as_str());
    let approve_key = m.key_label("keys.approve");
    let deny_key = m.key_label("keys.deny");
    let has_term = r.n().session_id.is_some();
    let mut items: Vec<Option<(String, String, Act)>> = vec![];
    if m.stack.not_sent.contains(&r.key) {
        items.push(Some(("Open terminal".into(), approve_key.clone(), Act::Term)));
        items.push(Some(("Send when it asks again".into(), String::new(), Act::Queue)));
        items.push(Some(("Copy question".into(), String::new(), Act::Copy)));
        items.push(None);
        items.push(Some(("Discard pick and note".into(), deny_key.clone(), Act::Discard)));
    } else {
        match r.shape {
            Shape::Ask | Shape::Blocked => {
                if open && can_send(m, r) {
                    items.push(Some((primary_label(m, r), approve_key.clone(), Act::Primary)));
                } else {
                    items.push(Some(("Answer".into(), String::new(), Act::Open)));
                }
                if has_term {
                    items.push(Some(("Open terminal".into(), glyph_keys("⌘O"), Act::Term)));
                }
                items.push(Some(("Copy question".into(), String::new(), Act::Copy)));
                items.push(None);
                if r.shape == Shape::Blocked {
                    items.push(Some(("Mark done".into(), String::new(), Act::Done)));
                }
                items.push(Some(("Dismiss (agent keeps waiting)".into(), deny_key.clone(), Act::Secondary)));
            }
            Shape::Exit => {
                items.push(Some(("Restart".into(), approve_key.clone(), Act::Primary)));
                if has_term {
                    items.push(Some(("Open terminal".into(), glyph_keys("⌘O"), Act::Term)));
                }
                items.push(Some(("Copy output".into(), String::new(), Act::Copy)));
                items.push(None);
                items.push(Some(("Dismiss".into(), deny_key.clone(), Act::Secondary)));
            }
            _ => {
                let label = primary_label(m, r);
                if open || !review(r.shape) {
                    items.push(Some((label, approve_key.clone(), Act::Primary)));
                } else {
                    items.push(Some(("Review…".into(), approve_key.clone(), Act::Open)));
                }
                if matches!(r.shape, Shape::Perm | Shape::Policy) && approves(r.n()) && !is_trust(&r.n().title) {
                    items.push(Some(("Always allow".into(), String::new(), Act::Always)));
                }
                if let Some(l) = secondary_label(r) {
                    items.push(Some((l.into(), deny_key.clone(), Act::Secondary)));
                }
                items.push(None);
                if has_term {
                    items.push(Some(("Open terminal".into(), glyph_keys("⌘O"), Act::Term)));
                }
                if matches!(r.shape, Shape::Perm | Shape::Policy | Shape::Run) {
                    items.push(Some((if r.shape == Shape::Policy { "Copy request" } else { "Copy command" }.into(), String::new(), Act::Copy)));
                }
            }
        }
    }
    while items.last().is_some_and(|i| i.is_none()) {
        items.pop();
    }
    let mut b = super::sidebar::menu_box(t).min_w(px(240.)).on_mouse_down_out(cx.listener(|m, _, _, cx| {
        m.stack.row_menu = None;
        cx.notify();
    }));
    for (i, it) in items.into_iter().enumerate() {
        b = match it {
            None => b.child(div().h(px(1.)).my(px(4.)).bg(t.line)),
            Some((label, hint, a)) => {
                let key = r.key.clone();
                b.child(super::sidebar::menu_item(t, &format!("ny-menu-{i}"), &label, &hint, cx.listener(move |m, _: &ClickEvent, w, cx| act(m, &key, a.clone(), w, cx))))
            }
        };
    }
    deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(b)).with_priority(3)
}

/// A decided row: one line, ok-tinted, with Undo while it is held and a way to its terminal.
fn receipt_line(m: &MainWindow, t: &Theme, i: usize, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let r = &m.stack.receipts[i];
    let mut text = String::new();
    let mut bold = vec![];
    for (s, b) in &r.text {
        if *b {
            bold.push((text.len()..text.len() + s.len(), HighlightStyle { color: Some(t.fg), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }));
        }
        text.push_str(s);
    }
    let sid = r.session.clone().filter(|s| m.sessions.iter().any(|x| &x.id == s));
    div()
        .id(SharedString::from(format!("ny-rcpt-{}", r.key)))
        .w_full()
        .max_w(px(MAX_W))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .mt(px(2.))
        .min_h(px(36.))
        .pl(px(18.))
        .pr(px(10.))
        .py(px(2.))
        .rounded(px(8.))
        .bg(t.ok.opacity(0.08))
        .text_size(px(13.))
        .text_color(t.dim)
        .child(div().flex_none().text_color(t.ok).font_weight(FontWeight::BOLD).child("✓"))
        .child(div().flex_1().min_w_0().max_h(px(40.)).overflow_hidden().child(StyledText::new(SharedString::from(text)).with_highlights(bold)))
        .when(r.hold.is_some(), |d| {
            d.child(lnk(t, SharedString::from(format!("ny-undo-{i}")), "Undo").child(kbd(t, glyph_keys("⌘Z"))).on_click(cx.listener(move |m, _, w, cx| undo_at(m, i, w, cx))))
        })
        .when_some(sid, |d, sid| d.child(lnk(t, SharedString::from(format!("ny-rterm-{i}")), "Open terminal").on_click(cx.listener(move |m, _, w, cx| go_to_terminal(m, sid.clone(), w, cx)))))
}

/// Nothing waiting: "Nothing needs you", or after the last one, "That was the last one".
fn empty(t: &Theme, last: bool, small: bool, top: Pixels, cx: &mut Context<MainWindow>) -> impl IntoElement + use<> {
    let pl = if last { 18. } else if small { 30. } else { 42. };
    let (title, line) = if last {
        ("That was the last one", "Nothing else needs you right now.")
    } else {
        ("Nothing needs you", "When an agent asks something, it lands here and its terminal gets an orange dot in the sidebar.")
    };
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .pt(if last { px(28.) } else { top })
        .pl(px(pl))
        .max_w(px(480. + pl))
        .child(div().flex().items_center().gap(px(10.)).text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(div().size(px(10.)).rounded_full().bg(t.ok)).child(title))
        .child(div().text_color(t.dim).text_size(px(13.5)).child(line))
        .child(btn(t, "ny-empty-back", "Back to the terminal", Some("Esc".into())).mt(px(6.)).on_click(cx.listener(|m, _, w, cx| back(m, w, cx))))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's glob re-export would shadow `#[test]`.
    use super::{Group, Opt, Row, Shape, approves, decide_at, first_to_open, group_of, parse_letters, review, shape, too_long};
    use crate::model::{NeedsYou, NeedsYouKind, NeedsYouQuestion};

    #[test]
    fn too_long_when_the_card_cant_show_the_question() {
        assert!(!too_long(&NeedsYou { detail: "Run the migration?".into(), screen_excerpt: Some(vec!["a".into(); 8]), ..Default::default() }));
        assert!(too_long(&NeedsYou { screen_excerpt: Some(vec!["a".into(); 9]), ..Default::default() }));
        assert!(too_long(&NeedsYou { detail: "x".repeat(281), ..Default::default() }));
        assert!(too_long(&NeedsYou { detail: "1\n2\n3\n4\n5".into(), ..Default::default() }));
    }

    #[test]
    fn a_question_is_not_approved() {
        let prompt = NeedsYou { kind: NeedsYouKind::PermissionPrompt, ..Default::default() };
        assert!(approves(&prompt));
        assert_eq!(shape(&prompt), Shape::Perm);
        let question = NeedsYou { question: Some(NeedsYouQuestion { text: "Which?".into(), ..Default::default() }), ..prompt.clone() };
        assert!(!approves(&question));
        assert_eq!(shape(&question), Shape::Ask);
        assert_eq!(group_of(shape(&question), false), Group::Answer);
        assert_eq!(group_of(shape(&question), true), Group::NotSent);
    }

    #[test]
    fn each_kind_lands_in_its_group() {
        let of = |kind| group_of(shape(&NeedsYou { kind, ..Default::default() }), false);
        assert_eq!(of(NeedsYouKind::Approval), Group::Decide);
        assert_eq!(of(NeedsYouKind::PermissionPrompt), Group::Decide);
        assert_eq!(of(NeedsYouKind::RunCommand), Group::Decide);
        assert_eq!(of(NeedsYouKind::RuleRemoval), Group::Decide);
        assert_eq!(of(NeedsYouKind::TriggerWaiting), Group::Decide);
        assert_eq!(of(NeedsYouKind::Blocked), Group::Answer);
        assert_eq!(of(NeedsYouKind::Failed), Group::Fix);
        assert_eq!(of(NeedsYouKind::SecretNeeded), Group::Fix);
        assert_eq!(of(NeedsYouKind::Note), Group::Notes);
        // a not-sent flag only moves questions
        assert_eq!(group_of(Shape::Policy, true), Group::Decide);
        assert!(Group::Decide < Group::Answer && Group::Answer < Group::Fix && Group::Fix < Group::NotSent && Group::NotSent < Group::Notes);
        assert!(!Group::Notes.counts() && !Group::NotSent.counts() && Group::Fix.counts());
    }

    #[test]
    fn a_blocked_message_with_lettered_options_is_parsed() {
        let (intro, opts) = parse_letters("Which layout for the Today page? A: Widget band, one row of tiles above the list. B: Side rail, tiles in a column on the right. C: Inline cards, mixed into the list").unwrap();
        assert_eq!(intro, "Which layout for the Today page?");
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[0], Opt { key: "A".into(), label: "Widget band".into(), desc: "One row of tiles above the list".into() });
        assert_eq!(opts[1].label, "Side rail");
        assert_eq!(opts[2], Opt { key: "C".into(), label: "Inline cards".into(), desc: "Mixed into the list".into() });
        // on separate lines, with parens
        let (_, opts) = parse_letters("Pick one:\nA) Keep it\nB) Drop it").unwrap();
        assert_eq!(opts.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["Keep it", "Drop it"]);
    }

    #[test]
    fn a_message_without_options_is_not_parsed() {
        assert!(parse_letters("Context is full. Compact first, then resend.").is_none());
        // one letter isn't a list, and letters must start at A
        assert!(parse_letters("Plan A: do it now").is_none());
        assert!(parse_letters("B: one C: two").is_none());
        // "A:" inside a word doesn't count
        assert!(parse_letters("DATA: x B: y").is_none());
    }

    #[test]
    fn a_local_only_item_is_decided_at_that_mac() {
        let share = NeedsYou { kind: NeedsYouKind::Approval, local_only: true, ..Default::default() };
        // another Mac's window: approve there; deny still works here
        assert_eq!(decide_at(Some("Bravo"), &share), Some("Bravo"));
        // this Mac's own window approves it as before
        assert_eq!(decide_at(None, &share), None);
        // an item a link can approve is approved from that Mac's window too
        let plain = NeedsYou { local_only: false, ..share };
        assert_eq!(decide_at(Some("Bravo"), &plain), None);
    }

    #[test]
    fn cmd_j_opens_the_front_terminals_row_first() {
        let row = |key: &str, session: &str, at: &str| Row {
            key: key.into(),
            items: vec![NeedsYou { id: key.into(), session_id: Some(session.into()), created_at: at.into(), ..Default::default() }],
            shape: Shape::Blocked,
            group: Group::Answer,
            at: 0,
        };
        let rows = || vec![row("old", "s1", "2026-12-11T10:00:00Z"), row("new", "s2", "2026-12-11T11:00:00Z")];
        assert_eq!(first_to_open(rows(), Some("s1")).as_deref(), Some("old"));
        // nothing waiting on the front terminal, or none selected: the newest
        assert_eq!(first_to_open(rows(), Some("s3")).as_deref(), Some("new"));
        assert_eq!(first_to_open(rows(), None).as_deref(), Some("new"));
    }

    #[test]
    fn review_rows_open_before_they_decide() {
        for s in [Shape::Policy, Shape::Perm, Shape::Setting, Shape::Pair, Shape::Run, Shape::Rule, Shape::Start] {
            assert!(review(s), "{s:?}");
        }
        for s in [Shape::Ask, Shape::Blocked, Shape::Exit, Shape::Note, Shape::Share, Shape::Secret] {
            assert!(!review(s), "{s:?}");
        }
    }
}
