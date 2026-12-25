//! Attach images and audio clips with numbered notes to an agent's next message (design: the
//! "D · Sheet + image strip" and "Added, not sent yet" boards, and `design/audio-notes`). What
//! only clips do is in [`clip`].
//!
//! ⌘I (`keys.add_image`), the header's image button, ⌘V of a bare image in a terminal, or
//! image or audio files dropped on a terminal open the sheet for that terminal.
//! `terminal.image_paste` = inline makes ⌘V paste the file's path instead, as ⌘⇧V
//! (`keys.paste_image_inline`) always does. Dragging such files over a pane focuses it, and
//! holding them over a sidebar row selects that terminal. Each terminal has one draft: a list of
//! images and clips, each with notes. An image's notes are a pin (click) or an area (drag),
//! stored as fractions of the image so they survive zooming. Closing the sheet keeps the draft;
//! "Add to chat" (⌘↩) attaches it.
//!
//! The sheet is its own view (`AnnotateView`), so any window can host one: the main window and
//! each pop-out do. Drafts live in the [`Drafts`] global, so a terminal's draft follows it
//! between windows.
//!
//! Nothing is typed into the terminal when a draft is attached. It sits in the [`Outbox`]
//! (an app global, so a split or pop-out of the same terminal sees it too) and the tray under
//! the terminal offers Edit (⌘E) and Remove. The next plain ↩ in that terminal delivers it:
//! each image's path as its own paste (Claude Code turns a pasted image path into
//! `[Image #N]`), then a newline (Ctrl+J), then the notes and the clips as one paste, then the ↩
//! itself. That ↩ waits for a transcript still being written.
//! The composer's send (Kass, `composer.rs`) takes it too: the images, then its text and notes.
//!
//! Images are normalized into `$TMPDIR/midna-images/`: PNG, JPEG, GIF and WebP are kept as
//! they are; anything else (HEIC, TIFF, BMP, …) is converted to PNG, with `sips` on macOS and
//! the image crate elsewhere (BMP and TIFF: a screenshot pasted on Windows is a BMP). One
//! turned by its EXIF orientation or longer than 2000 px is redrawn upright at that size
//! (`fitted`), as a JPEG if it's a photo: Claude Code is slow to read a big file, and delivery
//! waits on it.
use crate::app::{MainWindow, Overlay};
use crate::ui::text_input::{FieldChanged, TextField};
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::frame::ClientMsg;
use midna_proto::wording::os;
pub use clip::{Clip, Deck, Recording, looks_like_audio};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub mod clip;

actions!(
    midna,
    [
        /// Open the image sheet for the focused terminal (`keys.add_image`).
        AddImage,
        /// Open the sheet and add the image on the clipboard (⌘V of a bare image in a terminal).
        PasteImage,
        /// ⌘E: reopen the sheet for the focused terminal's attached draft.
        EditAttachment,
        /// ⌘↩ in the sheet (`keys.approve`): attach the images to the terminal.
        AttachImages,
        /// ⌘W in the sheet (`keys.close`): remove the image on screen, or close the sheet when
        /// there's none.
        RemoveImage,
    ]
);

/// Image files dropped on a terminal: open its sheet and add them.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = midna, no_json)]
pub struct DropImages {
    pub session: String,
    pub paths: Vec<PathBuf>,
}

/// Where a note points: fractions (0..1) of an image's width and height, or seconds into a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Pin { x: f32, y: f32 },
    Area { x0: f32, y0: f32, x1: f32, y1: f32 },
    Moment(f64),
    Range { a: f64, b: f64 },
}

impl Mark {
    /// An area from two drag corners, in any order.
    pub fn area(a: (f32, f32), b: (f32, f32)) -> Mark {
        Mark::Area { x0: a.0.min(b.0), y0: a.1.min(b.1), x1: a.0.max(b.0), y1: a.1.max(b.1) }
    }

    /// From one time to another, in any order. Too short to be a range, it's a moment.
    pub fn range(a: f64, b: f64) -> Mark {
        let (a, b) = (a.min(b), a.max(b));
        if b - a < clip::RANGE_MIN { Mark::Moment(a) } else { Mark::Range { a, b } }
    }

    /// When it starts in a clip, and when a range ends. None on an image.
    pub fn time(&self) -> Option<(f64, Option<f64>)> {
        match *self {
            Mark::Moment(t) => Some((t, None)),
            Mark::Range { a, b } => Some((a, Some(b))),
            Mark::Pin { .. } | Mark::Area { .. } => None,
        }
    }

    /// Where the note's number badge sits on an image.
    pub fn anchor(&self) -> (f32, f32) {
        match *self {
            Mark::Pin { x, y } => (x, y),
            Mark::Area { x0, y0, .. } => (x0, y0),
            Mark::Moment(_) | Mark::Range { .. } => (0., 0.),
        }
    }

    /// `[x=12, y=15]`, or `[x=34-54, y=69-78]` for an area: percentages from the top-left.
    /// In a clip, `[0:09.3]` or `[0:19.0-0:27.0]`.
    pub fn label(&self) -> String {
        match *self {
            Mark::Pin { x, y } => format!("[x={}, y={}]", pct(x), pct(y)),
            Mark::Area { x0, y0, x1, y1 } => format!("[x={}-{}, y={}-{}]", pct(x0), pct(x1), pct(y0), pct(y1)),
            Mark::Moment(t) => format!("[{}]", clip::clock_tenths(t)),
            Mark::Range { a, b } => format!("[{}-{}]", clip::clock_tenths(a), clip::clock_tenths(b)),
        }
    }
}

fn pct(v: f32) -> i32 {
    (v.clamp(0., 1.) * 100.).round() as i32
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub mark: Mark,
    pub text: String,
}

/// An image or a clip in the sheet's strip.
#[derive(Clone)]
pub struct Item {
    pub name: String,
    /// The file the agent is pointed at: a normalized image, or the clip where it already was.
    pub path: PathBuf,
    pub kind: Kind,
    pub notes: Vec<Note>,
}

#[derive(Clone)]
pub enum Kind {
    Image { image: Arc<Image>, w: u32, h: u32 },
    Clip(Clip),
}

impl Item {
    pub fn clip(&self) -> Option<&Clip> {
        match &self.kind {
            Kind::Clip(c) => Some(c),
            Kind::Image { .. } => None,
        }
    }

    /// An image's size in its own pixels.
    pub fn size(&self) -> Option<(f32, f32)> {
        match self.kind {
            Kind::Image { w, h, .. } => Some((w as f32, h as f32)),
            Kind::Clip(_) => None,
        }
    }

    /// The notes that get sent: those with words, and on a clip the bare marks too.
    pub fn sent_notes(&self) -> usize {
        self.notes.iter().filter(|n| self.clip().is_some() || !n.text.trim().is_empty()).count()
    }
}

#[derive(Clone)]
pub struct Draft {
    pub items: Vec<Item>,
    /// "Add to chat" was pressed: the draft is in the [`Outbox`].
    pub attached: bool,
    /// A sheet is open on it.
    editing: bool,
    /// Its ↩ was pressed and is waiting for a transcript.
    held: bool,
    /// Tells this draft from the terminal's next one, so undo can't bring back what was sent.
    id: u64,
}

impl Default for Draft {
    fn default() -> Draft {
        static IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Draft { items: vec![], attached: false, editing: false, held: false, id: IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    }
}

impl Draft {
    /// "1 image", "2 clips", "3 notes", "transcript": what it holds.
    pub fn counts(&self) -> Vec<String> {
        let many = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}{}", if n == 1 { "" } else { "s" }));
        let clips: Vec<&Clip> = self.items.iter().filter_map(Item::clip).collect();
        let scripts = clips.iter().filter(|c| matches!(c.transcript(), crate::audio::Transcript::Lines(_) | crate::audio::Transcript::Writing)).count();
        let notes = self.items.iter().map(Item::sent_notes).sum();
        [
            many(self.items.len() - clips.len(), "image"),
            many(clips.len(), "clip"),
            many(notes, "note"),
            if scripts == 1 { Some("transcript".into()) } else { many(scripts, "transcript") },
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// What's typed for it: the images' notes, then each clip.
    pub fn text(&self) -> String {
        let images: Vec<(&str, &[Note])> = self.items.iter().filter(|s| s.clip().is_none()).map(|s| (s.name.as_str(), s.notes.as_slice())).collect();
        let notes = notes_text(&images);
        let clips = self.items.iter().filter_map(|s| Some(clip::clip_text(s, s.clip()?)));
        Some(notes).filter(|n| !n.is_empty()).into_iter().chain(clips).collect::<Vec<_>>().join("\n\n———\n\n")
    }

    /// What the agent gets, as the sheet shows it: each image in brackets, then the text.
    pub fn preview(&self) -> String {
        let images = self.items.iter().filter(|s| s.clip().is_none()).map(|s| format!("[{}]", s.name)).collect::<Vec<_>>().join("\n");
        [images, self.text()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

/// The draft as it was before a change, for ⌘Z (or after it, for ⇧⌘Z).
#[derive(Clone)]
struct Step {
    draft: u64,
    items: Vec<Item>,
    cur: usize,
}

impl Step {
    /// Whether nothing a person did tells them apart.
    fn same(&self, other: &Step) -> bool {
        let key = |s: &Step| s.items.iter().map(|i| (i.path.clone(), i.notes.clone())).collect::<Vec<_>>();
        key(self) == key(other)
    }
}

/// A terminal's undo and redo steps, newest last.
#[derive(Default)]
struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// The notes as they are sent. Notes without text are left out; no written notes, no text.
/// One image uses Saggar's wording; several are numbered in the order their paths are pasted.
pub fn notes_text(shots: &[(&str, &[Note])]) -> String {
    let written = |notes: &[Note]| notes.iter().filter(|n| !n.text.trim().is_empty()).cloned().collect::<Vec<_>>();
    if shots.iter().all(|(_, n)| written(n).is_empty()) {
        return String::new();
    }
    let list = |notes: &[Note]| notes.iter().enumerate().map(|(i, n)| format!("{}. {} {}", i + 1, n.mark.label(), n.text.trim())).collect::<Vec<_>>().join("\n");
    if let [(_, notes)] = shots {
        return format!("Annotations (coordinates are percentages from the image's top-left):\n{}", list(&written(notes)));
    }
    let mut out = String::from("Annotations (coordinates are percentages from each image's top-left; images are in the order attached):");
    for (i, (name, notes)) in shots.iter().enumerate() {
        let w = written(notes);
        if !w.is_empty() {
            out.push_str(&format!("\n\nImage {} ({name}):\n{}", i + 1, list(&w)));
        }
    }
    out
}

/// What an attached draft becomes on the next ↩.
#[derive(Clone, Default)]
pub struct Outgoing {
    /// The images', each pasted on its own. A clip's is in the text.
    pub paths: Vec<PathBuf>,
    pub text: String,
    pub clips: Vec<PathBuf>,
    /// What the tray says it holds.
    pub title: String,
    pub thumbs: Vec<Kind>,
    /// A transcript is still being written: the ↩ waits for it.
    pub writing: bool,
}

impl Outgoing {
    fn of(d: &Draft) -> Outgoing {
        Outgoing {
            paths: d.items.iter().filter(|s| s.clip().is_none()).map(|s| s.path.clone()).collect(),
            text: d.text(),
            clips: d.items.iter().filter(|s| s.clip().is_some()).map(|s| s.path.clone()).collect(),
            title: d.counts().join(" · "),
            thumbs: d.items.iter().map(|s| s.kind.clone()).collect(),
            writing: d.items.iter().filter_map(Item::clip).any(Clip::writing),
        }
    }

    /// What's typed into a terminal on another Mac, where a clip's path would mean nothing:
    /// its notes and transcript go, the file stays here.
    pub fn for_other_mac(mut self) -> Outgoing {
        for p in std::mem::take(&mut self.clips) {
            self.text = self.text.replace(&format!("\n{}", p.display()), "\n(the file is on another Mac, so there's no path to it here)");
        }
        self
    }

    /// The steps, in order, that deliver this (the ↩ follows them). The notes start on their
    /// own line: a newline inside a paste doesn't break the line in Claude Code's prompt, so
    /// it goes in as Ctrl+J, which does.
    pub fn steps(&self) -> Vec<ClientMsg> {
        let mut v: Vec<ClientMsg> = self.paths.iter().map(|p| ClientMsg::Paste(p.display().to_string())).collect();
        if !self.text.is_empty() {
            if !v.is_empty() {
                v.push(ClientMsg::Input(b"\n".to_vec()));
            }
            v.push(ClientMsg::Paste(self.text.clone()));
        }
        v
    }
}

/// Attached drafts by terminal id, waiting for that terminal's next ↩.
#[derive(Default)]
pub struct Outbox(pub HashMap<String, Outgoing>);

impl Global for Outbox {}

/// Each terminal's draft, shared by every window's sheet.
#[derive(Default)]
pub struct Drafts(pub HashMap<String, Draft>);

impl Global for Drafts {}

pub fn init(cx: &mut App) {
    cx.set_global(Outbox::default());
    cx.set_global(Drafts::default());
}

/// Take the attachment for `session`, if any (the terminal is about to send it). Its draft is
/// done with it.
pub fn take(session: &str, cx: &mut App) -> Option<Outgoing> {
    if !cx.has_global::<Outbox>() || !cx.global::<Outbox>().0.contains_key(session) {
        return None;
    }
    if cx.global::<Drafts>().0.get(session).is_some_and(|d| d.attached) {
        cx.update_global::<Drafts, _>(|d, _| d.0.remove(session));
    }
    cx.update_global::<Outbox, _>(|o, _| o.0.remove(session))
}

/// Whether `session` has an attachment waiting for its next ↩.
pub fn is_attached(session: &str, cx: &App) -> bool {
    cx.try_global::<Outbox>().is_some_and(|o| o.0.contains_key(session))
}

/// The tray's Remove: drop the attachment and its draft.
pub fn remove(id: &str, cx: &mut App) {
    cx.update_global::<Drafts, _>(|d, _| d.0.remove(id));
    cx.update_global::<Outbox, _>(|o, _| o.0.remove(id));
}

/// Whether a ↩ in `session` has to wait: its attachment's transcript is still being written.
pub fn is_writing(session: &str, cx: &App) -> bool {
    cx.try_global::<Outbox>().and_then(|o| o.0.get(session)).is_some_and(|o| o.writing)
}

/// Whether a ↩ is already waiting.
pub fn is_held(session: &str, cx: &App) -> bool {
    cx.try_global::<Drafts>().and_then(|d| d.0.get(session)).is_some_and(|d| d.held)
}

/// A ↩ came while a transcript was being written. Done when the attachment can go (true), or
/// when it was removed meanwhile (false). It doesn't go while its sheet is open again.
pub fn hold(session: String, cx: &mut App) -> Task<bool> {
    cx.update_global::<Drafts, _>(|d, _| d.0.get_mut(&session).map(|d| d.held = true));
    cx.update_global::<Outbox, _>(|_, _| ());
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            let now = cx.update(|cx| {
                if !is_attached(&session, cx) || !is_held(&session, cx) {
                    return Some(false);
                }
                let editing = cx.global::<Drafts>().0.get(&session).is_some_and(|d| d.editing);
                (!editing && !is_writing(&session, cx)).then_some(true)
            });
            if let Some(ready) = now {
                return ready;
            }
        }
    })
}

/// A transcript finished: what's attached gets it, and the sheets and trays follow.
fn transcripts_changed(cx: &mut App) {
    let outs: Vec<(String, Outgoing)> = cx.update_global::<Drafts, _>(|d, _| d.0.iter().filter(|(_, d)| d.attached && !d.items.is_empty()).map(|(id, d)| (id.clone(), Outgoing::of(d))).collect());
    cx.update_global::<Outbox, _>(|o, _| {
        for (id, out) in outs {
            if let Some(held) = o.0.get_mut(&id) {
                *held = out;
            }
        }
    });
}

/// What the sheet tells its window: it closed (refocus the terminal), or something to say.
pub enum AnnotateEvent {
    Closed,
    Toast(String),
}

/// What the sheet shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Pane {
    /// The draft's items, or how to add one when there are none.
    #[default]
    Items,
    /// macOS doesn't let Midna use the microphone.
    NoMic,
    /// The file with this name can't be read, and there's nothing else to show.
    Unreadable(String),
}

/// The sheet. Each window that shows terminals hosts one.
pub struct AnnotateView {
    pub focus: FocusHandle,
    /// The note being edited (one shared field).
    pub field: Entity<TextField>,
    /// The terminal the sheet is for.
    pub target: Option<String>,
    open: bool,
    /// Index of the shown image.
    pub cur: usize,
    pub sel: Option<usize>,
    pub editing: Option<usize>,
    /// None = fit. Otherwise screen px per image px.
    pub zoom: Option<f32>,
    /// How far the image is panned from its resting place (0 or less on each axis): wheels and
    /// trackpads move it, zooming keeps the point under the pointer in place. The sheet places
    /// the image itself (see [`AnnotateView::image_origin`]), so this is exactly what's shown.
    offset: Point<Pixels>,
    /// ⌥-drag or middle-drag panning: where it started and the offset then.
    pub pan: Option<(Point<Pixels>, Point<Pixels>)>,
    /// Drag in progress on the image: start and current point, as fractions.
    pub drag: Option<((f32, f32), (f32, f32))>,
    pub show_text: bool,
    /// Images being read or converted.
    pub loading: usize,
    /// The image's bounds and the viewport's, from the last paint.
    pub stage: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub pane: Pane,
    /// The clip on screen: its playhead and how it's zoomed.
    pub deck: Deck,
    /// The waveform's bounds and the strip's below it, from the last paint.
    pub wave: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub overview: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where each clip's playhead was when another item was shown.
    heads: HashMap<PathBuf, f64>,
    pub recording: Option<Recording>,
    /// The right-click menu on screen: what it's for, and where.
    pub menu: Option<(MenuOf, Point<Pixels>)>,
    /// The transcript word under the pointer: its line, and its place there.
    pub word: Option<(usize, usize)>,
    pub notes_scroll: ScrollHandle,
    /// The transcript: its label, then its lines. In a short window all of the clip scrolls as
    /// one, so the player and the waveform are its first row. Only rows on screen are built: an
    /// hour of talk is over a thousand lines, and playing draws every frame.
    pub words_list: ListState,
    /// What `words_list` is laid out for: the clip, its rows, and whether the window is short.
    words_for: (PathBuf, usize, bool),
    /// The note and the transcript line last scrolled to.
    scrolled: (Option<usize>, usize),
    /// "Note 2 removed.", shown with Undo until the next thing is done.
    pub said: Option<String>,
    /// What ⌘Z and ⇧⌘Z go through, by terminal.
    history: HashMap<String, History>,
    /// The draft before the note being edited was touched. One undo step, if it changes.
    pending: Option<Step>,
    /// The note being edited was just added: left empty, it was never there.
    fresh: bool,
}

/// What was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuOf {
    /// The waveform, at this many seconds.
    Wave(f64),
    Note(usize),
    Item(usize),
}

/// How many changes ⌘Z can walk back.
const UNDO_MAX: usize = 50;

impl EventEmitter<AnnotateEvent> for AnnotateView {}

impl AnnotateView {
    pub fn new(cx: &mut Context<Self>) -> AnnotateView {
        let field = cx.new(|cx| {
            let mut f = TextField::new(cx, false, "Write a note");
            f.wrap = true;
            f
        });
        cx.subscribe(&field, |v, _, _: &FieldChanged, cx| v.field_changed(cx)).detach();
        // Another window's sheet, or a terminal sending the attachment, changed a draft.
        cx.observe_global::<Drafts>(|_, cx| cx.notify()).detach();
        AnnotateView {
            focus: cx.focus_handle(),
            field,
            target: None,
            open: false,
            cur: 0,
            sel: None,
            editing: None,
            zoom: None,
            offset: Point::default(),
            pan: None,
            drag: None,
            show_text: false,
            loading: 0,
            stage: Rc::new(Cell::new(None)),
            viewport: Rc::new(Cell::new(None)),
            pane: Pane::Items,
            deck: Deck::default(),
            wave: Rc::new(Cell::new(None)),
            overview: Rc::new(Cell::new(None)),
            heads: HashMap::new(),
            recording: None,
            menu: None,
            word: None,
            notes_scroll: ScrollHandle::new(),
            words_list: ListState::new(0, ListAlignment::Top, px(200.)),
            words_for: (PathBuf::new(), 0, false),
            scrolled: (None, 0),
            said: None,
            history: HashMap::new(),
            pending: None,
            fresh: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn draft<'a>(&self, cx: &'a App) -> Option<&'a Draft> {
        cx.try_global::<Drafts>()?.0.get(self.target.as_ref()?)
    }

    pub fn item<'a>(&self, cx: &'a App) -> Option<&'a Item> {
        self.draft(cx)?.items.get(self.cur)
    }

    fn update_draft<R>(&self, cx: &mut App, f: impl FnOnce(&mut Draft) -> R) -> Option<R> {
        let id = self.target.clone()?;
        cx.update_global::<Drafts, _>(|d, _| d.0.get_mut(&id).map(f))
    }

    fn update_item<R>(&self, cx: &mut App, f: impl FnOnce(&mut Item) -> R) -> Option<R> {
        let cur = self.cur;
        self.update_draft(cx, |d| d.items.get_mut(cur).map(f)).flatten()
    }

    fn toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(AnnotateEvent::Toast(msg.into()));
    }

    // -------------------------------------------------------------- opening and closing

    /// Show the sheet for `session` (its draft, or a new one).
    pub fn open(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.target.as_deref() != Some(&session) {
            self.cur = 0;
        }
        self.target = Some(session.clone());
        let n = cx.update_global::<Drafts, _>(|d, _| d.0.entry(session).or_default().items.len());
        self.cur = self.cur.min(n.saturating_sub(1));
        self.sel = None;
        self.editing = None;
        self.drag = None;
        self.zoom = None;
        self.pan = None;
        self.offset = Point::default();
        self.pane = Pane::Items;
        self.said = None;
        self.load_deck(cx);
        self.update_draft(cx, |d| d.editing = true);
        self.open = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Esc, Close, the scrim: keep the draft and tell the window.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.hide(window, cx);
            if self.draft(cx).is_some_and(|d| !d.attached && !d.items.is_empty()) {
                let key = crate::actions::label(cx, "keys.add_image");
                self.toast(format!("Kept as a draft. {key} opens it again."), cx);
            }
            cx.emit(AnnotateEvent::Closed);
        }
    }

    /// Esc: put away the menu, else undo the drag, else finish the note, else close.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() || self.drag.take().is_some() || self.cancel_drag(cx) {
            cx.notify();
        } else if let Some((_, offset)) = self.pan.take() {
            self.offset = offset;
            cx.notify();
        } else if self.editing.is_some() {
            self.commit(window, cx);
        } else {
            self.close(window, cx);
        }
    }

    pub fn open_menu(&mut self, of: MenuOf, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let of = match of {
            // It's the selected note the menu's keys are for.
            MenuOf::Note(i) => {
                let picked = if self.clip(cx).is_some() { self.pick(i, window, cx) } else { self.settle(i, window, cx) };
                let Some(i) = picked else { return };
                self.sel = Some(i);
                MenuOf::Note(i)
            }
            of => {
                self.commit(window, cx);
                of
            }
        };
        self.menu = Some((of, at));
        cx.notify();
    }

    /// The window moved on (another overlay): put the sheet away without telling it.
    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        // A recording under way is kept.
        self.stop_recording(window, cx);
        self.leave(cx);
        self.deck.load(None);
        self.update_draft(cx, |d| {
            d.attached &= !d.items.is_empty();
            d.editing = false;
        });
        self.open = false;
        self.menu = None;
        cx.notify();
    }

    /// ⌘↩: attach the draft to the terminal's next message.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        if self.recording.is_some() || self.pane != Pane::Items {
            return;
        }
        if self.draft(cx).is_none_or(|d| d.items.is_empty()) {
            self.toast(format!("Add an {TAKES} first."), cx);
            return;
        }
        self.update_draft(cx, |d| d.attached = true);
        self.sync(cx);
        self.close(window, cx);
    }

    /// Remember where the clip on screen was.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.item(cx).filter(|s| s.clip().is_some()).map(|s| s.path.clone()) {
            self.heads.insert(path, self.deck.t);
        }
        self.deck.pause();
    }

    /// Get the item on screen ready to play, where it was left.
    fn load_deck(&mut self, cx: &mut Context<Self>) {
        let item = self.item(cx).cloned();
        self.deck.load(item.as_ref());
        if let Some(t) = item.and_then(|i| self.heads.get(&i.path).copied()) {
            self.deck.t = t.min(self.deck.view.dur);
        }
    }

    /// Keep the outbox in step with an attached draft after an edit.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.target.clone() else {
            return;
        };
        let out = cx.update_global::<Drafts, _>(|drafts, _| {
            let d = drafts.0.get_mut(&id).filter(|d| d.attached)?;
            // Nothing to send for now. It stays attached until the sheet closes, for ⌘Z.
            if d.items.is_empty() {
                return Some(None);
            }
            Some(Some(Outgoing::of(d)))
        });
        match out {
            Some(Some(out)) => cx.update_global::<Outbox, _>(|o, _| o.0.insert(id, out)),
            Some(None) => cx.update_global::<Outbox, _>(|o, _| o.0.remove(&id)),
            None => None,
        };
    }

    // -------------------------------------------------------------- notes

    fn field_changed(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.editing else {
            return;
        };
        let text = self.field.read(cx).text().to_string();
        self.update_item(cx, |s| {
            if let Some(n) = s.notes.get_mut(i) {
                n.text = text;
            }
        });
        self.sync(cx);
        cx.notify();
    }

    /// Finish editing. An empty note is removed (its index is returned), unless it's a mark on a
    /// clip that had words before. Focus goes back to the sheet.
    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let i = self.editing.take()?;
        let (before, fresh) = (self.pending.take(), std::mem::take(&mut self.fresh));
        let empty = self.item(cx).and_then(|s| Some((s.notes.get(i)?, s))).is_some_and(|(n, s)| n.text.trim().is_empty() && (fresh || s.clip().is_none()));
        if empty {
            self.take_note(i, cx);
        }
        if let (Some(before), Some(now)) = (before, self.step(cx)) && !before.same(&now) {
            self.keep_step(before);
        }
        self.focus.focus(window, cx);
        cx.notify();
        empty.then_some(i)
    }

    /// Finish the note being edited, which may remove it and move the ones after it up.
    /// Returns where note `i` is then.
    fn settle(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        match self.commit(window, cx) {
            Some(r) if r == i => None,
            Some(r) if r < i => Some(i - 1),
            _ => Some(i),
        }
    }

    pub fn edit(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing == Some(i) {
            return;
        }
        // On a clip, the playhead goes to the note too.
        let i = if self.item(cx).is_some_and(|s| s.clip().is_some()) { self.pick(i, window, cx) } else { self.settle(i, window, cx) };
        let Some((i, text)) = i.and_then(|i| Some((i, self.item(cx)?.notes.get(i)?.text.clone()))) else {
            return;
        };
        self.said = None;
        self.sel = Some(i);
        self.pending = self.step(cx);
        // Set the text before `editing`, so the change doesn't write back into the note.
        self.field.update(cx, |f, cx| f.set_text(&text, cx));
        self.editing = Some(i);
        let fh = self.field.read(cx).focus.clone();
        fh.focus(window, cx);
        cx.notify();
    }

    /// ⌫ and the trash buttons: remove note `i`.
    pub fn remove_note(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.settle(i, window, cx) else { return };
        self.keep(cx);
        if self.take_note(i, cx).is_some() {
            self.said = Some(format!("Note {} removed.", i + 1));
        }
    }

    fn take_note(&mut self, i: usize, cx: &mut Context<Self>) -> Option<Note> {
        let note = self.update_item(cx, |s| (i < s.notes.len()).then(|| s.notes.remove(i))).flatten()?;
        self.sel = self.sel.filter(|&s| s != i).map(|s| if s > i { s - 1 } else { s });
        self.editing = self.editing.filter(|&e| e != i).map(|e| if e > i { e - 1 } else { e });
        self.sync(cx);
        cx.notify();
        Some(note)
    }

    fn add_note(&mut self, mark: Mark, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        let before = self.step(cx);
        self.sel = self.update_item(cx, |s| {
            s.notes.push(Note { mark, text: String::new() });
            s.notes.len() - 1
        });
        self.sort_notes(cx);
        let Some(i) = self.sel else { return };
        self.edit(i, window, cx);
        (self.pending, self.fresh) = (before, true);
    }

    // -------------------------------------------------------------- undo and redo

    /// The draft as it is now.
    fn step(&self, cx: &App) -> Option<Step> {
        self.draft(cx).map(|d| Step { draft: d.id, items: d.items.clone(), cur: self.cur })
    }

    /// Call before a change: ⌘Z comes back to here.
    fn keep(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.step(cx) {
            self.keep_step(s);
        }
    }

    fn keep_step(&mut self, s: Step) {
        let Some(id) = self.target.clone() else { return };
        self.said = None;
        let h = self.history.entry(id).or_default();
        // Steps of a draft that has been sent are done with.
        h.undo.retain(|u| u.draft == s.draft);
        h.redo.clear();
        h.undo.push(s);
        if h.undo.len() > UNDO_MAX {
            h.undo.remove(0);
        }
    }

    /// Whether ⌘Z or ⇧⌘Z (`redo`) has anywhere to go.
    #[cfg(test)]
    fn can_undo(&self, redo: bool, cx: &App) -> bool {
        let Some((h, d)) = self.target.as_ref().and_then(|id| self.history.get(id)).zip(self.draft(cx)) else { return false };
        if redo { &h.redo } else { &h.undo }.last().is_some_and(|s| s.draft == d.id)
    }

    /// ⌘Z, or ⇧⌘Z when `redo`: the draft as it was before the last change (or after it again).
    /// Returns whether there was one.
    pub fn undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.recording.is_some() {
            return false;
        }
        self.commit(window, cx);
        self.deck.pause();
        let (Some(id), Some(now)) = (self.target.clone(), self.step(cx)) else { return false };
        let h = self.history.entry(id).or_default();
        let (from, to) = if redo { (&mut h.redo, &mut h.undo) } else { (&mut h.undo, &mut h.redo) };
        let Some(s) = from.pop().filter(|s| s.draft == now.draft) else { return false };
        to.push(now);
        let shown = self.item(cx).map(|s| s.path.clone());
        self.leave(cx);
        self.cur = s.cur.min(s.items.len().saturating_sub(1));
        self.update_draft(cx, |d| d.items = s.items);
        self.sel = None;
        self.said = None;
        self.pane = Pane::Items;
        if self.item(cx).map(|s| s.path.clone()) != shown {
            self.reset_view(cx);
        }
        self.sync(cx);
        cx.notify();
        true
    }

    // -------------------------------------------------------------- pointer on the image

    fn frac(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        let b = self.stage.get()?;
        let x = f32::from(p.x - b.origin.x) / f32::from(b.size.width);
        let y = f32::from(p.y - b.origin.y) / f32::from(b.size.height);
        Some((x.clamp(0., 1.), y.clamp(0., 1.)))
    }

    pub fn pointer_down(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        if let Some(f) = self.frac(p) {
            self.drag = Some((f, f));
            self.sel = None;
            cx.notify();
        }
    }

    pub fn pointer_move(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            return;
        }
        if let (Some(f), Some(d)) = (self.frac(p), self.drag.as_mut()) {
            d.1 = f;
            cx.notify();
        }
    }

    /// Whether the drag in progress is long enough to be an area.
    pub fn drag_is_area(&self) -> bool {
        let (Some((a, b)), Some(st)) = (self.drag, self.stage.get()) else {
            return false;
        };
        let dx = (b.0 - a.0) * f32::from(st.size.width);
        let dy = (b.1 - a.1) * f32::from(st.size.height);
        dx.hypot(dy) >= DRAG_MIN
    }

    pub fn pointer_up(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_move(p, cx);
        let area = self.drag_is_area();
        let Some((a, b)) = self.drag.take() else {
            return;
        };
        if area {
            self.add_note(Mark::area(a, b), window, cx);
        } else {
            self.add_note(Mark::Pin { x: a.0, y: a.1 }, window, cx);
        }
        cx.notify();
    }

    // -------------------------------------------------------------- images

    pub fn select_item(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        self.commit(window, cx);
        let n = self.draft(cx).map(|d| d.items.len()).unwrap_or(0);
        if i < n {
            self.leave(cx);
            self.cur = i;
            self.sel = None;
            self.said = None;
            self.pane = Pane::Items;
            self.reset_view(cx);
        }
        cx.notify();
    }

    /// Scrolls the notes to the selected one, and the transcript to the playhead's line, when
    /// either changes. Between changes the human scrolls freely.
    pub fn keep_in_view(&mut self, short: bool, cx: &App) {
        let t = self.deck.t;
        let (mut rows, mut line) = (1, 0);
        let clip = self.item(cx).and_then(|i| Some((i.path.clone(), i.clip()?.transcript())));
        if let Some((_, crate::audio::Transcript::Lines(lines))) = &clip {
            (rows, line) = (lines.len(), lines.iter().rposition(|l| l.first().is_some_and(|w| w.t0 <= t)).unwrap_or(0));
        }
        let shown = (clip.map(|c| c.0).unwrap_or_default(), rows + 1 + usize::from(short), short);
        if shown != self.words_for {
            self.words_list.reset(shown.1);
            self.words_for = shown;
            self.scrolled.1 = 0;
        }
        // In a short window, following would scroll the waveform away.
        if line != self.scrolled.1 && !short {
            reveal(&self.words_list, if line == 0 { 0 } else { line + 1 });
        }
        if let Some(i) = self.sel.filter(|_| self.sel != self.scrolled.0) {
            self.notes_scroll.scroll_to_item(i);
        }
        self.scrolled = (self.sel, line);
    }

    /// Another item is on screen: all of it, and where its playhead was.
    fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.zoom = None;
        self.pan = None;
        self.offset = Point::default();
        self.load_deck(cx);
    }

    pub fn remove_item(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        if self.recording.is_some() || self.draft(cx).is_none_or(|d| i >= d.items.len()) {
            return;
        }
        self.leave(cx);
        self.keep(cx);
        let Some((item, n)) = self.update_draft(cx, |d| (d.items.remove(i), d.items.len())) else {
            return;
        };
        self.said = Some(format!("{} removed.", item.name));
        // Removing one before the shown item keeps showing the same one.
        let shown = i == self.cur;
        if i < self.cur {
            self.cur -= 1;
        }
        self.cur = self.cur.min(n.saturating_sub(1));
        if shown {
            self.sel = None;
            self.reset_view(cx);
        }
        self.sync(cx);
        cx.notify();
    }

    /// The toolbar's buttons and ⌘= ⌘- ⌘0: zoom about the viewport's center.
    pub fn zoom(&mut self, by: Option<f32>, cx: &mut Context<Self>) {
        self.zoom_at(by, None, cx);
    }

    /// Zoom by `by` (None = fit), keeping the image point under `at` (window px; the viewport's
    /// center when None) where it is on screen. Worked out from the offset rather than the
    /// last paint, so several pinch events between frames add up.
    pub fn zoom_at(&mut self, by: Option<f32>, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let old = self.current_scale(cx);
        // Start from what's shown: a resize may have left the offset out of range.
        self.offset = self.clamped(self.offset, cx);
        let min = self.fit_scale(cx) * ZOOM_OUT_MIN;
        self.zoom = by.map(|f| (old * f).clamp(min, ZOOM_MAX.max(min)));
        // Fit (⌘0, the zoom label) puts the image back in its place.
        if by.is_none() {
            self.offset = Point::default();
        }
        let new = self.current_scale(cx);
        if let (Some(vp), Some((w, h))) = (self.viewport.get(), self.item(cx).and_then(Item::size)) {
            let at = at.unwrap_or(vp.center());
            let off = self.offset;
            let (vw, vh) = (f32::from(vp.size.width), f32::from(vp.size.height));
            let ox = anchored(f32::from(at.x - vp.origin.x), f32::from(off.x), w, old, new, vw);
            let oy = anchored(f32::from(at.y - vp.origin.y), f32::from(off.y), h, old, new, vh);
            self.set_offset(point(px(ox), px(oy)), cx);
        }
        cx.notify();
    }

    fn set_offset(&mut self, o: Point<Pixels>, cx: &App) {
        self.offset = self.clamped(o, cx);
    }

    /// `o`, kept so the image pans at most [`OVERSCROLL`] of the viewport past its edges (or
    /// past its resting place, when it fits) at the current scale.
    fn clamped(&self, o: Point<Pixels>, cx: &App) -> Point<Pixels> {
        let Some((w, h)) = self.item(cx).and_then(Item::size) else {
            return Point::default();
        };
        let (vw, vh) = self.viewport_size();
        let s = self.current_scale(cx);
        point(px(pan_limit(f32::from(o.x), w * s, vw)), px(pan_limit(f32::from(o.y), h * s, vh)))
    }

    /// Where the image's top-left sits in the viewport: centered when it fits, else after the
    /// padding, then panned.
    pub fn image_origin(&self, cx: &App) -> Point<Pixels> {
        let Some((w, h)) = self.item(cx).and_then(Item::size) else {
            return Point::default();
        };
        let (vw, vh) = self.viewport_size();
        let s = self.current_scale(cx);
        let o = self.clamped(self.offset, cx);
        point(px(lead(w * s, vw) + f32::from(o.x)), px(lead(h * s, vh) + f32::from(o.y)))
    }

    fn viewport_size(&self) -> (f32, f32) {
        self.viewport.get().map(|b| (f32::from(b.size.width), f32::from(b.size.height))).unwrap_or((640., 400.))
    }

    /// A wheel or two-finger scroll over the image: pans both ways at once; with ⇧ a mouse
    /// wheel pans sideways; with ⌘ or ⌃ it zooms about the pointer.
    pub fn wheel(&mut self, ev: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let mut d = ev.delta.pixel_delta(px(WHEEL_LINE));
        if ev.modifiers.platform || ev.modifiers.control {
            self.zoom_at(Some((f32::from(d.y) * WHEEL_ZOOM).exp()), Some(ev.position), cx);
            return;
        }
        if ev.modifiers.shift && d.x == px(0.) {
            d = point(d.y, px(0.));
        }
        self.set_offset(self.offset + d, cx);
        cx.notify();
    }

    /// A trackpad pinch: zoom about its center.
    pub fn pinch(&mut self, ev: &PinchEvent, cx: &mut Context<Self>) {
        self.zoom_at(Some((1. + ev.delta).max(0.1)), Some(ev.position), cx);
    }

    pub fn pan_start(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        self.drag = None;
        self.pan = Some((p, self.clamped(self.offset, cx)));
        cx.notify();
    }

    pub fn pan_move(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((start, off)) = self.pan {
            self.set_offset(off + (p - start), cx);
            cx.notify();
        }
    }

    pub fn pan_end(&mut self, cx: &mut Context<Self>) {
        if self.pan.take().is_some() {
            cx.notify();
        }
    }

    /// Screen px per image px: the zoom, or the fit into the viewport (at most 2×).
    pub fn current_scale(&self, cx: &App) -> f32 {
        self.zoom.unwrap_or_else(|| self.fit_scale(cx))
    }

    /// The scale that fits the whole image in the viewport (at most 2×).
    fn fit_scale(&self, cx: &App) -> f32 {
        let Some((w, h)) = self.item(cx).and_then(Item::size) else {
            return 1.;
        };
        let (vw, vh) = self.viewport_size();
        fit_scale(w as u32, h as u32, vw - 2. * STAGE_PAD, vh - 2. * STAGE_PAD)
    }

    /// ⌘V in the sheet, or its Paste button.
    pub fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = clipboard_sources(cx);
        if s.is_empty() {
            self.toast(format!("No {TAKES} on the clipboard."), cx);
        }
        self.add(s, window, cx);
    }

    /// Read, convert and add images to the open draft (off the UI thread).
    pub fn add(&mut self, sources: Vec<Source>, window: &mut Window, cx: &mut Context<Self>) {
        if sources.is_empty() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        self.loading += sources.len();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let results = cx.background_executor().spawn(async move { sources.into_iter().map(|s| (s.name(), load(s))).collect::<Vec<_>>() }).await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.loading = v.loading.saturating_sub(results.len());
                let mut bad = vec![];
                let mut items = vec![];
                for (name, r) in results {
                    match r {
                        Ok(s) => items.push(s),
                        Err(e) => {
                            eprintln!("midna-app add to chat: {e}");
                            bad.push(name);
                        }
                    }
                }
                let shown = v.target.as_deref() == Some(&target);
                if !items.is_empty() {
                    crate::sounds::play("image_added");
                    for s in &items {
                        if let Some(c) = s.clip() {
                            c.transcribe(&s.path, cx);
                        }
                    }
                    if shown {
                        v.commit(window, cx);
                        v.keep(cx);
                    }
                    let first = cx.update_global::<Drafts, _>(|d, _| {
                        let d = d.0.entry(target.clone()).or_default();
                        d.items.extend(items);
                        d.items.len() - 1
                    });
                    if shown {
                        v.select_item(first, window, cx);
                        v.sync(cx);
                    }
                }
                if let Some(name) = bad.first() {
                    // With nothing else to show, the sheet says it; otherwise what's open stays.
                    if shown && v.open && v.recording.is_none() && v.draft(cx).is_none_or(|d| d.items.is_empty()) {
                        v.pane = Pane::Unreadable(name.clone());
                    } else {
                        v.toast(format!("Couldn't open {}. It isn't an {TAKES} format that {} can read.", bad.join(", "), os("macOS", "Midna")), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Add".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = this.update_in(cx, |v, window, cx| v.add(paths.into_iter().map(Source::Path).collect(), window, cx));
        })
        .detach();
    }

    // -------------------------------------------------------------- keys

    /// ⌘V of an image while a note is being edited: the field would take only text, so finish
    /// the note and add the image (it becomes the selected one).
    pub fn capture_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if !(ks.modifiers.secondary() && ks.key == "v") || !self.field.read(cx).focus.is_focused(window) {
            return;
        }
        let sources = clipboard_sources(cx);
        if sources.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.commit(window, cx);
        self.add(sources, window, cx);
    }

    /// The keys for a clip and a recording.
    fn clip_key(&mut self, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let shift = ks.modifiers.shift;
        if self.recording.is_some() {
            match ks.key.as_str() {
                "space" => self.stop_recording(window, cx),
                "n" => self.mark_recording(cx),
                _ => return false,
            }
            return true;
        }
        if self.pane != Pane::Items || self.clip(cx).is_none() {
            return false;
        }
        let d = &self.deck;
        let step = if shift { 5. } else if d.view.z > 4. { 0.1 } else { 1. };
        let page = if d.view.fits() { 5. } else { d.view.span() / 10. };
        let to = match ks.key.as_str() {
            "left" => d.t - step,
            "right" => d.t + step,
            "pageup" => d.t + page,
            "pagedown" => d.t - page,
            "home" => 0.,
            "end" => d.view.dur,
            key => {
                match key {
                    "space" => self.play_pause(cx),
                    "n" => self.note_at(self.deck.t, None, window, cx),
                    "i" => self.set_edge(true, window, cx),
                    "o" => self.set_edge(false, window, cx),
                    "z" => self.zoom_to_note(self.sel, cx),
                    _ => return false,
                }
                return true;
            }
        };
        self.seek(to, cx);
        true
    }

    /// Keys the sheet handles (those the note field didn't take).
    pub fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let in_field = self.field.read(cx).focus.is_focused(window);
        let n_images = self.draft(cx).map(|d| d.items.len()).unwrap_or(0);
        let on_clip = self.clip(cx).is_some();
        let handled = if md.secondary() {
            match ks.key.as_str() {
                "r" if md.shift && crate::audio::AVAILABLE => {
                    self.record(window, cx);
                    true
                }
                _ if self.recording.is_some() => false,
                "=" | "+" if on_clip => {
                    self.zoom_clip(Some(clip::ZOOM_STEP), None, cx);
                    true
                }
                "-" if on_clip => {
                    self.zoom_clip(Some(1. / clip::ZOOM_STEP), None, cx);
                    true
                }
                "0" if on_clip => {
                    self.zoom_clip(None, None, cx);
                    true
                }
                "=" | "+" => {
                    self.zoom(Some(1.25), cx);
                    true
                }
                "-" => {
                    self.zoom(Some(0.8), cx);
                    true
                }
                "0" => {
                    self.zoom(None, cx);
                    true
                }
                "up" if self.cur > 0 => {
                    self.select_item(self.cur - 1, window, cx);
                    true
                }
                "down" if self.cur + 1 < n_images => {
                    self.select_item(self.cur + 1, window, cx);
                    true
                }
                "v" if !in_field => {
                    self.paste(window, cx);
                    true
                }
                // In the field, ⌘Z undoes typing (the field takes it first).
                "z" if !in_field => self.undo(md.shift, window, cx),
                _ => false,
            }
        } else if in_field {
            if ks.key == "enter" {
                self.commit(window, cx);
                true
            } else {
                false
            }
        } else if md.control || md.alt {
            false
        } else if self.clip_key(ks, window, cx) {
            true
        } else {
            match ks.key.as_str() {
                "enter" => match self.sel {
                    Some(i) => {
                        self.edit(i, window, cx);
                        true
                    }
                    None => false,
                },
                "backspace" | "delete" => match self.sel {
                    Some(i) => {
                        self.remove_note(i, window, cx);
                        true
                    }
                    None => false,
                },
                "up" | "down" => {
                    let n = self.item(cx).map(|s| s.notes.len()).unwrap_or(0);
                    if n > 0 {
                        let i = match (self.sel, ks.key.as_str()) {
                            (None, _) => 0,
                            (Some(i), "up") => i.saturating_sub(1),
                            (Some(i), _) => (i + 1).min(n - 1),
                        };
                        self.sel = Some(i);
                        if on_clip {
                            self.pick(i, window, cx);
                        }
                    }
                    true
                }
                _ => false,
            }
        };
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }
}

/// A drag of at least this many screen pixels draws an area; less is a click.
const DRAG_MIN: f32 = 5.;

/// What the sheet takes, in its texts: "Add an … first".
pub const TAKES: &str = if crate::audio::AVAILABLE { "image or audio" } else { "image" };
/// The button and menu item that open it.
pub const ADD: &str = if crate::audio::AVAILABLE { "Add image or audio" } else { "Add image" };

/// The space around the image inside the viewport.
pub const STAGE_PAD: f32 = 16.;
/// Zooming out stops at half the fit; in, at 8×.
const ZOOM_OUT_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 8.;
/// Scrolls `list` just far enough to show row `ix`, or to it when the rows between haven't been
/// measured yet.
fn reveal(list: &ListState, ix: usize) {
    if (list.logical_scroll_top().item_ix..=ix).all(|i| list.bounds_for_item(i).is_some()) {
        list.scroll_to_reveal_item(ix);
    } else {
        list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
    }
}

/// How far past its edges the image can be scrolled, as a fraction of the viewport.
const OVERSCROLL: f32 = 0.35;
/// Pixels per wheel line, and how much zoom a pixel of ⌘-scroll is (a notch ≈ 10%).
const WHEEL_LINE: f32 = 20.;
const WHEEL_ZOOM: f32 = 0.005;

/// Where an image `d` px long starts in a viewport `v` px long, before scrolling: centered
/// when it fits, else after the padding.
fn lead(d: f32, v: f32) -> f32 {
    (v.max(d + 2. * STAGE_PAD) - d) / 2.
}

/// One axis of [`AnnotateView::clamped`]: offset `o` for an image `d` px long in a viewport
/// `v` px long.
fn pan_limit(o: f32, d: f32, v: f32) -> f32 {
    let slack = v * OVERSCROLL;
    o.clamp(-(d + 2. * STAGE_PAD - v).max(0.) - slack, slack)
}

/// One axis of [`AnnotateView::zoom_at`]: the scroll offset that keeps the image point at `at`
/// (px from the viewport's start) under it when an image `len` px long goes from scale `old`
/// to `new`, given the offset `off` now. Not yet kept within the image.
fn anchored(at: f32, off: f32, len: f32, old: f32, new: f32, v: f32) -> f32 {
    let f = (at - off - lead(len * old, v)) / (len * old);
    at - f * len * new - lead(len * new, v)
}

pub fn fit_scale(w: u32, h: u32, vw: f32, vh: f32) -> f32 {
    if w == 0 || h == 0 {
        return 1.;
    }
    (vw / w as f32).min(vh / h as f32).clamp(0.02, 2.)
}

// ------------------------------------------------------------------ the main window's sheet

pub fn new_for_main(window: &Window, cx: &mut Context<MainWindow>) -> Entity<AnnotateView> {
    let view = cx.new(AnnotateView::new);
    cx.subscribe_in(&view, window, |m: &mut MainWindow, _, ev: &AnnotateEvent, window, cx| match ev {
        AnnotateEvent::Closed if m.overlay == Overlay::Annotate => m.set_overlay(Overlay::None, window, cx),
        AnnotateEvent::Closed => {
            if !crate::composer::refocus(m, window, cx) {
                m.focus_terminal(window, cx)
            }
        }
        AnnotateEvent::Toast(msg) => m.toast(msg.clone(), cx),
    })
    .detach();
    // A terminal sent its attachment, or a sheet changed it: the trays follow.
    cx.observe_global::<Outbox>(|_, cx| cx.notify()).detach();
    view
}

/// The terminal image actions are for: the focused pane's (the split's, when it has focus),
/// otherwise the sidebar selection.
pub fn pane_session(m: &MainWindow, window: &Window, cx: &App) -> Option<String> {
    if let Some(s) = &m.split
        && s.view.read(cx).focus_handle().contains_focused(window, cx)
    {
        return Some(s.session_id(cx));
    }
    m.selected.clone()
}

/// Whether `session` runs an agent: images only help there, so the sheet (⌘I, the toolbar
/// button, a sidebar row taking dropped images) waits for one.
pub fn is_agent(m: &MainWindow, session: &str) -> bool {
    m.sessions.iter().any(|s| s.id == session && s.agent.is_some())
}

/// Open the main window's sheet for `session` (the focused pane's when None).
pub fn open(m: &mut MainWindow, session: Option<String>, window: &mut Window, cx: &mut Context<MainWindow>) -> bool {
    let Some(id) = session.or_else(|| pane_session(m, window, cx)) else {
        m.toast(format!("Select a terminal to add an {TAKES} to."), cx);
        return false;
    };
    // A popped-out terminal's sheet opens in its own window.
    if crate::ui::popout::is_popped(&id, cx) {
        return false;
    }
    m.annot.update(cx, |v, cx| v.open(id, window, cx));
    if m.overlay != Overlay::Annotate {
        m.set_overlay(Overlay::Annotate, window, cx);
    }
    true
}

/// Image files dropped on `session` (a pane or a sidebar row): open its sheet with them.
pub fn drop_images(m: &mut MainWindow, session: String, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<MainWindow>) {
    if crate::ui::popout::is_popped(&session, cx) {
        crate::ui::popout::drop_images(&session, paths, cx);
        return;
    }
    if open(m, Some(session), window, cx) {
        m.annot.update(cx, |v, cx| v.add(paths.into_iter().map(Source::Path).collect(), window, cx));
    }
}

// ------------------------------------------------------------------ sidebar rows

/// How long image files hover over a sidebar row before its terminal is selected.
const SPRING: std::time::Duration = std::time::Duration::from_millis(450);

/// The sidebar row image files are hovering over (spring-loaded selection).
#[derive(Default)]
struct Spring(Option<String>);

impl Global for Spring {}

/// A sidebar row as a target for image files: held over it for a moment, they select its
/// terminal; dropped on it, they open its sheet. Rows without an agent, and rows another main
/// window shows, are left alone.
pub fn row_drop_target(row: Stateful<Div>, m: &MainWindow, session: &str, t: &crate::theme::Theme, cx: &mut Context<MainWindow>) -> Stateful<Div> {
    if !is_agent(m, session) || (m.windows.borrow().owned(session, m.id) && !m.shows(session)) {
        return row;
    }
    let (hover_id, drop_id) = (session.to_string(), session.to_string());
    let tint = t.accent.opacity(0.14);
    row.drag_over::<ExternalPaths>(move |s, paths, _, _| if media_paths(paths).is_empty() { s } else { s.bg(tint) })
        .on_drag_move(cx.listener(move |m, ev: &DragMoveEvent<ExternalPaths>, w, cx| spring(m, &hover_id, ev, w, cx)))
        .on_drop(cx.listener(move |m, paths: &ExternalPaths, w, cx| {
            let paths = media_paths(paths);
            if !paths.is_empty() {
                if !crate::ui::popout::is_popped(&drop_id, cx) {
                    m.select_only(drop_id.clone(), w, cx);
                }
                drop_images(m, drop_id.clone(), paths, w, cx);
            }
        }))
}

/// Image files moving over `session`'s row: select it once they've stayed there for `SPRING`.
fn spring(m: &mut MainWindow, session: &str, ev: &DragMoveEvent<ExternalPaths>, window: &mut Window, cx: &mut Context<MainWindow>) {
    let bounds = ev.bounds;
    // Drag moves reach every row; only the one under the cursor counts, and not under a sheet.
    if !bounds.contains(&ev.event.position) || m.overlay != Overlay::None || m.selected.as_deref() == Some(session) || crate::ui::popout::is_popped(session, cx) {
        return;
    }
    if cx.try_global::<Spring>().and_then(|s| s.0.as_deref()) == Some(session) || media_paths(ev.drag(cx)).is_empty() {
        return;
    }
    cx.set_global(Spring(Some(session.to_string())));
    let id = session.to_string();
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SPRING).await;
        let _ = this.update_in(cx, |m, window, cx| {
            if cx.try_global::<Spring>().and_then(|s| s.0.as_deref()) != Some(id.as_str()) {
                return;
            }
            cx.set_global(Spring(None));
            if cx.has_active_drag() && bounds.contains(&window.mouse_position()) && m.selected.as_deref() != Some(id.as_str()) {
                m.select_only(id, window, cx);
            }
        });
    })
    .detach();
}

/// Whether the sheet takes the file at `p`, by its name.
fn looks_like_media(p: &Path) -> bool {
    looks_like_image(p) || looks_like_audio(p)
}

/// The image and audio paths among dropped files.
pub fn media_paths(paths: &ExternalPaths) -> Vec<PathBuf> {
    paths.paths().iter().filter(|p| looks_like_media(p)).cloned().collect()
}

/// Dropped files split into (images and audio, everything else), by what's in them: a screenshot
/// without an extension is an image, a text file named `.png` isn't. Folders are everything else.
pub fn sort_dropped(paths: &ExternalPaths) -> (Vec<PathBuf>, Vec<PathBuf>) {
    paths.paths().iter().cloned().partition(|p| is_image_file(p) || clip::is_audio_file(p))
}

/// Whether the file at `p` holds an image the sheet can take, from its first bytes; its
/// extension decides when it can't be read.
pub fn is_image_file(p: &Path) -> bool {
    use std::io::Read;
    if p.is_dir() {
        return false;
    }
    let mut head = [0u8; 16];
    let Ok(n) = std::fs::File::open(p).and_then(|mut f| f.read(&mut head)) else {
        return looks_like_image(p);
    };
    is_image_bytes(&head[..n])
}

/// Whether `head` (a file's first bytes) starts an image the sheet can take.
fn is_image_bytes(head: &[u8]) -> bool {
    use ::image::ImageFormat as F;
    // HEIC/HEIF: an ISO box `ftyp` with an HEIF brand.
    if head.len() >= 12 && &head[4..8] == b"ftyp" && matches!(&head[8..12], b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1") {
        return true;
    }
    matches!(::image::guess_format(head), Ok(F::Png | F::Jpeg | F::Gif | F::WebP | F::Tiff | F::Bmp))
}

/// Where an image or clip comes from.
pub enum Source {
    Bytes { name: String, bytes: Vec<u8> },
    Path(PathBuf),
}

impl Source {
    fn name(&self) -> String {
        match self {
            Source::Bytes { name, .. } => name.clone(),
            Source::Path(p) => p.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned()),
        }
    }
}

/// Images and audio on the clipboard: image data, or files copied in Finder.
pub fn clipboard_sources(cx: &App) -> Vec<Source> {
    crate::clipboard::read_now(cx).map_or_else(Vec::new, |item| item_sources(&item))
}

/// The images and audio files in a clipboard item (`clipboard_sources`).
pub fn item_sources(item: &ClipboardItem) -> Vec<Source> {
    let mut out = vec![];
    for e in item.entries() {
        match e {
            ClipboardEntry::Image(i) if !i.bytes.is_empty() => out.push(Source::Bytes { name: "pasted image".into(), bytes: i.bytes.clone() }),
            ClipboardEntry::ExternalPaths(p) => out.extend(p.0.iter().filter(|p| looks_like_media(p)).cloned().map(Source::Path)),
            _ => {}
        }
    }
    out
}

/// Whether a clipboard item is for the sheet (so ⌘V in a terminal means "add it").
/// Image data and no text, or copied files that are all images or audio. A copied image file is the image:
/// Messages and Finder put the file on the clipboard (Finder adds its name as text), and macOS
/// hands GPUI the file rather than its pixels.
pub fn item_is_media(item: &ClipboardItem) -> bool {
    let entries = item.entries();
    let mut files = entries.iter().filter_map(|e| if let ClipboardEntry::ExternalPaths(p) = e { Some(&p.0) } else { None }).flatten().peekable();
    if files.peek().is_some() {
        return files.all(|p| looks_like_media(p));
    }
    let text = entries.iter().any(|e| matches!(e, ClipboardEntry::String(_)));
    !text && entries.iter().any(|e| matches!(e, ClipboardEntry::Image(_)))
}

/// Pasted text that is only paths to image or audio files on disk (one per line, as a shell or Finder
/// copies them: bare, quoted, backslash-escaped or `~/`). Empty for anything else, so ordinary
/// text, another file's path or a path that doesn't exist pastes as text.
pub fn pasted_media_paths(text: &str) -> Vec<PathBuf> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut out = vec![];
    for line in &lines {
        let Some(p) = unshell_path(line) else { return vec![] };
        if !looks_like_media(&p) || !p.is_file() {
            return vec![];
        }
        out.push(p);
    }
    out
}

/// One shell word as a path: `'…'` or `"…"` stripped, `\ ` escapes undone, `~/` expanded.
/// None when it isn't absolute (relative paths depend on a cwd we can't see) or is several words.
fn unshell_path(word: &str) -> Option<PathBuf> {
    let quoted = |q: char| word.len() >= 2 && word.starts_with(q) && word.ends_with(q);
    let s = if quoted('\'') || quoted('"') {
        word[1..word.len() - 1].to_string()
    } else {
        let mut s = String::new();
        let mut chars = word.chars();
        while let Some(c) = chars.next() {
            match c {
                // Windows: a backslash is a separator unless it escapes what a shell would split on.
                '\\' if cfg!(windows) && chars.clone().next().is_some_and(|n| !" ()'\"&;|<>$`".contains(n)) => s.push('\\'),
                '\\' => s.push(chars.next()?),
                c if c.is_whitespace() => return None,
                c => s.push(c),
            }
        }
        s
    };
    let p = match s.strip_prefix("~/") {
        Some(rest) => PathBuf::from(midna_proto::paths::home_var()?).join(rest),
        None => PathBuf::from(s),
    };
    p.is_absolute().then_some(p)
}

pub fn looks_like_image(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp")
}

fn images_dir() -> std::io::Result<PathBuf> {
    let d = std::env::temp_dir().join("midna-images");
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// FNV-1a, for content-addressed file names.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

/// Read what `src` holds: an image, or a clip to play from where it is.
fn load(src: Source) -> anyhow::Result<Item> {
    if let Source::Path(p) = &src && (looks_like_audio(p) || !is_image_file(p)) {
        match crate::audio::read(p) {
            Some((dur, peaks)) => return Ok(Item { name: src.name(), path: p.clone(), kind: Kind::Clip(Clip::new(dur, peaks)), notes: vec![] }),
            None if looks_like_audio(p) => anyhow::bail!("{} {}", src.name(), os("is not audio macOS can read", "is audio, and midna on Windows attaches only images")),
            None => {}
        }
    }
    load_image(src)
}

fn load_image(src: Source) -> anyhow::Result<Item> {
    let (name, bytes) = match src {
        Source::Bytes { name, bytes } => (name, bytes),
        Source::Path(p) => {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "image".into());
            let bytes = std::fs::read(&p).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
            (name, bytes)
        }
    };
    let dir = images_dir()?;
    let stem = format!("{:016x}", hash(&bytes));
    let kept = match ::image::guess_format(&bytes) {
        Ok(::image::ImageFormat::Png) => Some((ImageFormat::Png, "png")),
        Ok(::image::ImageFormat::Jpeg) => Some((ImageFormat::Jpeg, "jpg")),
        Ok(::image::ImageFormat::Gif) => Some((ImageFormat::Gif, "gif")),
        Ok(::image::ImageFormat::WebP) => Some((ImageFormat::Webp, "webp")),
        _ => None,
    };
    // A photo (JPEG, or HEIC and the like) is saved as a JPEG if it's redrawn below; a
    // screenshot stays a PNG, so its text stays sharp. A BMP is a screenshot: Windows pastes
    // one as that.
    let photo = matches!(kept, Some((ImageFormat::Jpeg, _))) || (kept.is_none() && !matches!(::image::guess_format(&bytes), Ok(::image::ImageFormat::Bmp)));
    let (format, path, bytes) = match kept {
        Some((f, ext)) => {
            let path = dir.join(format!("{stem}.{ext}"));
            std::fs::write(&path, &bytes)?;
            (f, path, bytes)
        }
        None => {
            let path = dir.join(format!("{stem}.png"));
            let Some(png) = to_png(&dir, &stem, &bytes) else {
                anyhow::bail!("{name} is not an image {} can read", midna_proto::wording::os("macOS", "midna on Windows"))
            };
            std::fs::write(&path, &png)?;
            (ImageFormat::Png, path, png)
        }
    };
    let (format, path, bytes) = match fitted(&bytes, photo) {
        Some((f, ext, out)) => {
            let up = dir.join(format!("{stem}-up.{ext}"));
            std::fs::write(&up, &out)?;
            if up != path {
                let _ = std::fs::remove_file(&path);
            }
            (f, up, out)
        }
        None => (format, path, bytes),
    };
    let (w, h) = ::image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?.into_dimensions().map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
    Ok(Item { name, path, kind: Kind::Image { image: Arc::new(Image::from_bytes(format, bytes)), w, h }, notes: vec![] })
}

/// HEIC, TIFF, BMP, …: `bytes` as a PNG, converted by macOS (`sips`, through a scratch file in
/// `dir` named after `stem`). None when it can't be read.
#[cfg(target_os = "macos")]
fn to_png(dir: &Path, stem: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let src = dir.join(format!("{stem}.src"));
    let out = dir.join(format!("{stem}.conv.png"));
    std::fs::write(&src, bytes).ok()?;
    let ok = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "png"]).arg(&src).arg("--out").arg(&out).output().is_ok_and(|o| o.status.success());
    let _ = std::fs::remove_file(&src);
    let png = ok.then(|| std::fs::read(&out).ok()).flatten();
    let _ = std::fs::remove_file(&out);
    png
}

/// BMP, TIFF, …: `bytes` as a PNG, converted by the image crate, since there's no `sips` here.
/// A screenshot pasted on Windows arrives as a BMP (the clipboard's DIB). None when it can't be
/// read (HEIC, for one).
#[cfg(not(target_os = "macos"))]
fn to_png(_dir: &Path, _stem: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let mut img = ::image::load_from_memory(bytes).ok()?;
    // A 32-bit bitmap whose alpha bytes are all zero is opaque, not invisible.
    if img.color().has_alpha() && img.to_rgba8().pixels().all(|p| p.0[3] == 0) {
        img = ::image::DynamicImage::ImageRgb8(img.to_rgb8());
    }
    let mut png = vec![];
    img.write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png).ok()?;
    Some(png)
}

/// The longest side an image keeps. Claude scales anything bigger down to this before it
/// looks at it, so more pixels only make the file slower for the agent to read: a phone
/// photo saved whole as a PNG was 25 MB, and Claude Code took 12 s to attach it.
const MAX_SIDE: u32 = 2000;

/// `bytes` redrawn upright and no bigger than [`MAX_SIDE`], as a JPEG for a `photo` and a PNG
/// otherwise, with its format and extension. None when it's upright and small enough already
/// (or can't be read, which the caller reports).
///
/// A phone photo is often stored sideways with an EXIF orientation. gpui draws it turned, but
/// the stage is sized from the stored pixels, so marks wouldn't line up (and an agent reading
/// the file may not turn it). So the pixels themselves are turned.
fn fitted(bytes: &[u8], photo: bool) -> Option<(ImageFormat, &'static str, Vec<u8>)> {
    use ::image::ImageDecoder;
    let mut dec = ::image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let o = dec.orientation().ok()?;
    let (w, h) = dec.dimensions();
    if o == ::image::metadata::Orientation::NoTransforms && w.max(h) <= MAX_SIDE {
        return None;
    }
    let mut img = ::image::DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(o);
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, ::image::imageops::FilterType::Lanczos3);
    }
    let mut out = vec![];
    if photo {
        ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img.to_rgb8()).ok()?;
        Some((ImageFormat::Jpeg, "jpg", out))
    } else {
        img.write_to(&mut std::io::Cursor::new(&mut out), ::image::ImageFormat::Png).ok()?;
        Some((ImageFormat::Png, "png", out))
    }
}

/// Normalize an image into `$TMPDIR/midna-images/` and return the file to paste (⌘V inline).
/// Audio is pasted from where it is.
pub fn save(src: Source) -> anyhow::Result<PathBuf> {
    if let Source::Path(p) = &src && looks_like_audio(p) {
        return Ok(p.clone());
    }
    load_image(src).map(|s| s.path)
}

/// Drop converted images and recordings older than a day (called at startup).
pub fn sweep() {
    let day = std::time::Duration::from_secs(24 * 3600);
    for dir in [images_dir(), clip::audio_dir()].into_iter().flatten() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.metadata().and_then(|md| md.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Dev (`MIDNA_DEBUG_SCREEN=annotate|annotate-tray`): open the sheet on the images in
/// `MIDNA_DEBUG_IMAGES` (comma-separated paths) with the notes in `MIDNA_DEBUG_NOTES`
/// (`;`-separated `x,y,text` pins or `x0,y0,x1,y1,text` areas, fractions, on the first image; on a
/// clip `t,text` or `t-t,text`, seconds).
/// `annotate-tray` attaches the draft instead, to show the tray. `MIDNA_DEBUG_EDIT=1` edits the
/// last note.
pub fn debug(m: &mut MainWindow, screen: &str, window: &mut Window, cx: &mut Context<MainWindow>) {
    if !open(m, None, window, cx) {
        return;
    }
    let Some(target) = m.annot.read(cx).target.clone() else {
        return;
    };
    let mut items = vec![];
    for p in crate::dev::var("MIDNA_DEBUG_IMAGES").unwrap_or_default().split(',').filter(|p| !p.is_empty()) {
        match load(Source::Path(PathBuf::from(p))) {
            Ok(s) => items.push(s),
            Err(e) => eprintln!("midna-app debug-annotate: {e}"),
        }
    }
    if let Some(s) = items.first_mut() {
        for spec in crate::dev::var("MIDNA_DEBUG_NOTES").unwrap_or_default().split(';').filter(|n| !n.is_empty()) {
            if s.clip().is_some() {
                let Some((at, text)) = spec.split_once(',') else { continue };
                let t: Vec<f64> = at.split('-').filter_map(|t| t.trim().parse().ok()).collect();
                let mark = match t[..] {
                    [t] => Mark::Moment(t),
                    [a, b] => Mark::range(a, b),
                    _ => continue,
                };
                s.notes.push(Note { mark, text: text.into() });
                continue;
            }
            let parts: Vec<&str> = spec.splitn(5, ',').collect();
            let num = |i: usize| parts.get(i).and_then(|v| v.trim().parse::<f32>().ok());
            let note = match (parts.len(), num(0), num(1), num(2), num(3)) {
                (5, Some(x0), Some(y0), Some(x1), Some(y1)) => Note { mark: Mark::area((x0, y0), (x1, y1)), text: parts[4].into() },
                (n, Some(x), Some(y), ..) if n >= 3 => Note { mark: Mark::Pin { x, y }, text: parts[2..].join(",") },
                _ => continue,
            };
            s.notes.push(note);
        }
    }
    for s in &items {
        if let Some(c) = s.clip() {
            c.transcribe(&s.path, cx);
        }
    }
    let notes = items.first().map(|s| s.notes.len()).unwrap_or(0);
    cx.update_global::<Drafts, _>(|d, _| d.0.entry(target).or_default().items.extend(items));
    m.annot.update(cx, |v, cx| {
        v.load_deck(cx);
        if screen == "annotate-tray" {
            v.attach(window, cx);
        } else if notes > 0 && crate::dev::var("MIDNA_DEBUG_EDIT").is_ok() {
            v.edit(notes - 1, window, cx);
        } else if notes > 0 {
            v.sel = Some(notes - 1);
        }
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::{AnnotateView, Clip, ClientMsg, Draft, Mark, Note, Item, Kind, OVERSCROLL, Outgoing, STAGE_PAD, Source, anchored, fit_scale, is_image_file, item_is_media, lead, load, notes_text, pan_limit, pasted_media_paths};
    use ::core::prelude::v1::test;
    use crate::audio::{Peaks, Transcript, Word};
    use gpui_kit::{AppContext, Context, Entity, Image, ImageFormat, IntoElement, Render, TestAppContext, VisualTestContext, Window, div};
    use std::path::PathBuf;
    use std::sync::Arc;

    #[test]
    fn dropped_files_are_images_by_their_bytes() {
        let dir = std::env::temp_dir().join(format!("midna-dropped-kinds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        assert!(is_image_file(&file("shot", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")), "no extension, still a PNG");
        assert!(is_image_file(&file("photo.jpeg", b"\xff\xd8\xff\xe0\0\x10JFIF")));
        assert!(is_image_file(&file("IMG_1.HEIC", b"\0\0\0\x18ftypheic\0\0\0\0")));
        assert!(!is_image_file(&file("fake.png", b"just some text")), "named .png, holds text");
        assert!(!is_image_file(&file("notes.md", b"# notes")));
        assert!(!is_image_file(&file("clip.mp4", b"\0\0\0\x18ftypmp42\0\0\0\0")));
        assert!(!is_image_file(&file("empty.png", b"")));
        assert!(!is_image_file(&dir), "a folder");
        assert!(is_image_file(&dir.join("gone.png")), "unreadable: the extension decides");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn item(name: &str, notes: &[&str]) -> Item {
        let notes = notes.iter().map(|t| note(Mark::Pin { x: 0.5, y: 0.5 }, t)).collect();
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, vec![]));
        Item { name: name.into(), path: PathBuf::from(format!("/tmp/{name}")), kind: Kind::Image { image, w: 1, h: 1 }, notes }
    }

    fn note(mark: Mark, text: &str) -> Note {
        Note { mark, text: text.into() }
    }

    #[test]
    fn a_copied_image_file_is_an_image_on_the_clipboard() {
        use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths};
        let files = |names: &[&str]| ClipboardEntry::ExternalPaths(ExternalPaths(names.iter().map(PathBuf::from).collect()));
        let text = |t: &str| ClipboardEntry::String(ClipboardString::new(t.into()));
        let pixels = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![1]));
        let is = |entries: Vec<ClipboardEntry>| item_is_media(&ClipboardItem { entries });
        // Messages: the attachment's file (its path has spaces), no text.
        assert!(is(vec![files(&["/Users/me/Library/Messages/Attachments/Screenshot 2026-11-20 at 2.43.20 PM.png"])]));
        // Finder: the files, plus their names as text.
        assert!(is(vec![files(&["/tmp/a.png", "/tmp/b.JPG"]), text("a.png\rb.JPG")]));
        assert!(is(vec![pixels()]), "a screenshot");
        assert!(!is(vec![files(&["/tmp/a.png", "/tmp/notes.md"])]), "not all images: paste as text");
        assert!(!is(vec![files(&["/tmp/notes.md"]), text("notes.md")]));
        assert!(!is(vec![pixels(), text("caption")]), "image with text stays text");
        assert!(!is(vec![text("/tmp/a.png")]), "a typed path is left to pasted_media_paths");
    }

    #[test]
    fn pasted_paths_to_image_files_are_images_in_any_shell_spelling() {
        let dir = std::env::temp_dir().join(format!("midna-pasted-paths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("LHM Logo (4).jpeg");
        let shot = dir.join("shot.PNG");
        let notes = dir.join("notes.txt");
        for f in [&logo, &shot, &notes] {
            std::fs::write(f, b"x").unwrap();
        }
        let l = logo.display().to_string();
        let s = shot.display().to_string();
        assert_eq!(pasted_media_paths(&format!("'{l}'")), vec![logo.clone()]);
        assert_eq!(pasted_media_paths(&format!(" \"{l}\"\n")), vec![logo.clone()]);
        assert_eq!(pasted_media_paths(&l.replace(' ', "\\ ").replace('(', "\\(").replace(')', "\\)")), vec![logo.clone()]);
        assert_eq!(pasted_media_paths(&format!("{s}\n'{l}'")), vec![shot.clone(), logo.clone()]);
        // Not only image files, so it's text.
        assert!(pasted_media_paths(&l).is_empty(), "unquoted spaces are several words");
        assert!(pasted_media_paths(&notes.display().to_string()).is_empty());
        assert!(pasted_media_paths(&format!("{s}\n{}", notes.display())).is_empty());
        assert!(pasted_media_paths(&dir.join("gone.png").display().to_string()).is_empty());
        assert!(pasted_media_paths("shot.png").is_empty());
        assert!(pasted_media_paths(&format!("see {s}")).is_empty());
        assert!(pasted_media_paths("").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn labels_are_rounded_percentages() {
        assert_eq!(Mark::Pin { x: 0.123, y: 0.149 }.label(), "[x=12, y=15]");
        assert_eq!(Mark::area((0.54, 0.78), (0.34, 0.69)).label(), "[x=34-54, y=69-78]");
        assert_eq!(Mark::Pin { x: -0.1, y: 1.4 }.label(), "[x=0, y=100]");
    }

    #[test]
    fn one_image_uses_saggars_wording_and_skips_empty_notes() {
        let notes = vec![note(Mark::Pin { x: 0.12, y: 0.15 }, " This is an annotation "), note(Mark::Pin { x: 0.5, y: 0.5 }, "  "), note(Mark::Pin { x: 0.82, y: 0.46 }, "And that")];
        assert_eq!(
            notes_text(&[("a.png", &notes)]),
            "Annotations (coordinates are percentages from the image's top-left):\n1. [x=12, y=15] This is an annotation\n2. [x=82, y=46] And that"
        );
    }

    #[test]
    fn several_images_are_numbered_in_paste_order() {
        let a = vec![note(Mark::Pin { x: 0.06, y: 0.06 }, "Logo")];
        let b: Vec<Note> = vec![];
        let c = vec![note(Mark::area((0.1, 0.2), (0.3, 0.4)), "Warning")];
        let t = notes_text(&[("signin.png", &a), ("empty.png", &b), ("log.png", &c)]);
        assert!(t.starts_with("Annotations (coordinates are percentages from each image's top-left"));
        assert!(t.contains("\n\nImage 1 (signin.png):\n1. [x=6, y=6] Logo"));
        assert!(!t.contains("Image 2"));
        assert!(t.contains("\n\nImage 3 (log.png):\n1. [x=10-30, y=20-40] Warning"));
    }

    #[test]
    fn no_written_notes_means_no_text() {
        let a = vec![note(Mark::Pin { x: 0.1, y: 0.1 }, "")];
        assert_eq!(notes_text(&[("a.png", &a)]), "");
        let o = Outgoing { paths: vec![PathBuf::from("/t/a.png")], ..Default::default() };
        assert_eq!(o.steps(), vec![ClientMsg::Paste("/t/a.png".into())]);
    }

    #[test]
    fn steps_are_paths_then_a_newline_then_notes() {
        let o = Outgoing { paths: vec![PathBuf::from("/t/a.png"), PathBuf::from("/t/b.png")], text: "Annotations".into(), ..Default::default() };
        let want = vec![
            ClientMsg::Paste("/t/a.png".into()),
            ClientMsg::Paste("/t/b.png".into()),
            ClientMsg::Input(b"\n".to_vec()),
            ClientMsg::Paste("Annotations".into()),
        ];
        assert_eq!(o.steps(), want);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        // A 1000 px image at 1× in a 600 px viewport, scrolled 200 px in, pointer at 300.
        let (len, v, at, off): (f32, f32, f32, f32) = (1000., 600., 300., -200.);
        let before = (at - off - lead(len * 1., v)) / (len * 1.);
        let new_off = anchored(at, off, len, 1., 2., v);
        let after = (at - new_off - lead(len * 2., v)) / (len * 2.);
        assert!((before - after).abs() < 1e-6, "{before} vs {after}");
        // Zooming out to where it fits centers it, whatever the pointer.
        assert_eq!(lead(400., v), 100.);
        assert_eq!(lead(len, v), STAGE_PAD);
    }

    #[test]
    fn panning_goes_a_little_past_the_edges() {
        // An image that fits still moves by the slack either way.
        assert_eq!(pan_limit(1000., 400., 600.), 600. * OVERSCROLL);
        assert_eq!(pan_limit(-1000., 400., 600.), -600. * OVERSCROLL);
        // A bigger one scrolls to its far edge, then the slack.
        assert_eq!(pan_limit(-5000., 1000., 600.), -(1000. + 2. * STAGE_PAD - 600.) - 600. * OVERSCROLL);
        assert_eq!(pan_limit(-50., 1000., 600.), -50.);
    }

    #[test]
    fn fit_never_upscales_past_two() {
        assert_eq!(fit_scale(100, 50, 1000., 1000.), 2.);
        assert!((fit_scale(2880, 1800, 576., 360.) - 0.2).abs() < 1e-6);
        assert_eq!(fit_scale(0, 10, 100., 100.), 1.);
    }

    #[test]
    fn converts_and_measures_images() {
        // A 3x2 PNG made by the image crate.
        let mut png = vec![];
        ::image::RgbImage::new(3, 2).write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png).unwrap();
        let s = load(Source::Bytes { name: "x".into(), bytes: png }).unwrap();
        assert_eq!(s.size(), Some((3., 2.)));
        assert!(s.path.exists() && s.path.extension().unwrap() == "png");
        assert!(load(Source::Bytes { name: "junk".into(), bytes: b"not an image".to_vec() }).is_err());
    }

    #[test]
    fn converts_bmp_and_tiff_to_png() {
        let enc = |img: ::image::DynamicImage, f| {
            let mut out = vec![];
            img.write_to(&mut std::io::Cursor::new(&mut out), f).unwrap();
            out
        };
        for f in [::image::ImageFormat::Bmp, ::image::ImageFormat::Tiff] {
            let s = load(Source::Bytes { name: "x".into(), bytes: enc(::image::RgbImage::new(3, 2).into(), f) }).unwrap();
            assert_eq!(s.size(), Some((3., 2.)), "{f:?}");
            assert_eq!(::image::guess_format(&std::fs::read(&s.path).unwrap()).unwrap(), ::image::ImageFormat::Png, "{f:?}");
        }
        // A big screenshot pasted on Windows (a BMP) shrinks as a PNG, so its text stays sharp.
        let s = load(Source::Bytes { name: "shot".into(), bytes: enc(::image::RgbImage::new(4000, 1000).into(), ::image::ImageFormat::Bmp) }).unwrap();
        assert_eq!(s.size(), Some((2000., 500.)));
        assert_eq!(s.path.extension().unwrap(), "png");
    }

    /// A 32-bit DIB from the clipboard often leaves every alpha byte zero.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_bitmap_with_zero_alpha_is_opaque() {
        let img = ::image::RgbaImage::from_pixel(3, 2, ::image::Rgba([10, 20, 30, 0]));
        let mut bmp = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut bmp), ::image::ImageFormat::Bmp).unwrap();
        let s = load(Source::Bytes { name: "x".into(), bytes: bmp }).unwrap();
        let out = ::image::open(&s.path).unwrap().to_rgba8();
        assert_eq!(out.get_pixel(0, 0), &::image::Rgba([10, 20, 30, 255]));
    }

    #[test]
    fn big_images_shrink_to_the_longest_side_claude_uses() {
        let mut png = vec![];
        ::image::RgbImage::new(4000, 1000).write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png).unwrap();
        let s = load(Source::Bytes { name: "wide".into(), bytes: png }).unwrap();
        assert_eq!(s.size(), Some((2000., 500.)));
        assert_eq!(s.path.extension().unwrap(), "png", "a screenshot stays a PNG");
        let mut jpg = vec![];
        ::image::RgbImage::new(1500, 3000).write_to(&mut std::io::Cursor::new(&mut jpg), ::image::ImageFormat::Jpeg).unwrap();
        let s = load(Source::Bytes { name: "tall".into(), bytes: jpg }).unwrap();
        assert_eq!(s.size(), Some((1000., 2000.)));
        assert_eq!(s.path.extension().unwrap(), "jpg", "a photo stays a JPEG");
        assert_eq!(::image::image_dimensions(&s.path).unwrap(), (1000, 2000));
    }

    #[test]
    fn turns_a_sideways_photo_upright() {
        // 3x2 stored, EXIF orientation 6 (turn 90° clockwise to view): 2x3 upright, so the
        // stage and the marks match what gpui draws.
        let mut img = ::image::RgbImage::new(3, 2);
        img.put_pixel(0, 0, ::image::Rgb([255, 0, 0]));
        let mut raw = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut raw), ::image::ImageFormat::Png).unwrap();
        // Big-endian TIFF with one IFD entry: Orientation (0x0112), SHORT, 1 value, 6.
        let exif: &[u8] = b"MM\x00\x2a\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01\x00\x06\x00\x00\x00\x00\x00\x00";
        let mut chunk = (exif.len() as u32).to_be_bytes().to_vec();
        chunk.extend(b"eXIf");
        chunk.extend(exif);
        chunk.extend(crc32(&chunk[4..]).to_be_bytes());
        // After the signature (8) and IHDR (25).
        let png: Vec<u8> = [&raw[..33], &chunk, &raw[33..]].concat();
        let s = load(Source::Bytes { name: "x".into(), bytes: png }).unwrap();
        assert_eq!(s.size(), Some((2., 3.)));
        let up = ::image::open(&s.path).unwrap().to_rgb8();
        assert_eq!(up.dimensions(), (2, 3));
        // The stored top-left ends up top-right once turned clockwise.
        assert_eq!(up.get_pixel(1, 0), &::image::Rgb([255, 0, 0]));
    }

    fn clip(name: &str, notes: Vec<Note>, script: Transcript) -> Item {
        let c = Clip::new(60., Peaks::default());
        c.set_transcript(script);
        Item { name: name.into(), path: PathBuf::from(format!("/tmp/{name}")), kind: Kind::Clip(c), notes }
    }

    fn said() -> Transcript {
        let w = |t0, t1, text: &str| Word { t0, t1, text: text.into() };
        Transcript::Lines(Arc::new(vec![vec![w(0.4, 0.8, "Pay"), w(0.9, 1.3, "now.")], vec![w(9., 9.5, "Nothing.")]]))
    }

    #[test]
    fn a_draft_says_what_it_holds_and_sends_it() {
        let d = Draft { items: vec![item("a.png", &["The total"]), clip("b.m4a", vec![note(Mark::Moment(9.34), "Spins"), note(Mark::Range { a: 19., b: 27. }, "")], said())], ..Default::default() };
        assert_eq!(d.counts(), ["1 image", "1 clip", "3 notes", "transcript"]);
        let text = d.text();
        let (image, audio) = text.split_once("\n\n———\n\n").expect("the image's notes, then the clip");
        assert!(image.contains("The total"));
        assert_eq!(audio, "Audio: b.m4a\n/tmp/b.m4a\n\nNotes (times are minutes:seconds into the clip):\n1. [0:09.3] Spins\n2. [0:19.0-0:27.0] (marked, no note)\n\nTranscript:\n[0:00] Pay now.\n[0:09] Nothing.");
        assert!(d.preview().starts_with("[a.png]\n\n"));

        let o = Outgoing::of(&d);
        assert_eq!(o.paths, [PathBuf::from("/tmp/a.png")], "a clip's path is in the text");
        assert!(!o.writing && !o.clone().for_other_mac().text.contains("/tmp/b.m4a"));

        let bare = Draft { items: vec![clip("b.m4a", vec![], Transcript::Writing), clip("c.m4a", vec![], said())], ..Default::default() };
        assert_eq!(bare.counts(), ["2 clips", "2 transcripts"], "no notes aren't counted, a transcript on its way is");
        assert!(Outgoing::of(&bare).writing);
        assert_eq!(Draft { items: vec![clip("b.m4a", vec![], Transcript::NoSpeech)], ..Default::default() }.counts(), ["1 clip"]);
    }

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    /// A sheet open on two clips, in a window that doesn't draw it.
    fn sheet(cx: &mut TestAppContext) -> (Entity<AnnotateView>, &mut VisualTestContext) {
        cx.update(super::init);
        let (_, cx) = cx.add_window_view(|_, _| Blank);
        let v = cx.new(AnnotateView::new);
        v.update_in(cx, |v, w, cx| {
            v.open("s".into(), w, cx);
            v.update_draft(cx, |d| d.items = vec![clip("a.m4a", vec![], said()), clip("b.m4a", vec![], said())]);
            v.load_deck(cx);
        });
        (v, cx)
    }

    /// Pin a note at `t` and write `text` in it, as a click and typing would.
    fn write(v: &Entity<AnnotateView>, t: f64, text: &str, cx: &mut VisualTestContext) {
        v.update_in(cx, |v, w, cx| v.note_at(t, None, w, cx));
        v.update(cx, |v, cx| v.field.update(cx, |f, cx| f.set_text(text, cx)));
        v.update_in(cx, |v, w, cx| v.commit(w, cx));
    }

    #[gpui_kit::test]
    fn undo_goes_back_one_change_at_a_time(cx: &mut TestAppContext) {
        let (v, cx) = sheet(cx);
        let marks = |v: &AnnotateView, cx: &gpui_kit::App| v.item(cx).unwrap().notes.iter().map(|n| (n.mark.time().unwrap().0, n.text.clone())).collect::<Vec<_>>();
        write(&v, 5., "later", cx);
        write(&v, 2., "sooner", cx);
        v.update_in(cx, |v, w, cx| {
            assert_eq!(marks(v, cx), [(2., "sooner".into()), (5., "later".into())], "kept in time order");

            assert!(v.undo(false, w, cx));
            assert_eq!(marks(v, cx), [(5., "later".into())], "a note and its words are one step");
            assert!(v.undo(false, w, cx));
            assert!(marks(v, cx).is_empty() && !v.can_undo(false, cx) && !v.undo(false, w, cx));
            assert!(v.undo(true, w, cx) && v.undo(true, w, cx));
            assert_eq!(marks(v, cx).len(), 2);

            v.remove_note(0, w, cx);
            assert_eq!(marks(v, cx), [(5., "later".into())]);
            assert!(!v.can_undo(true, cx), "a new change ends the redo");
            assert!(v.undo(false, w, cx));
            assert_eq!(marks(v, cx).len(), 2);
        });
    }

    #[gpui_kit::test]
    fn undo_brings_back_a_removed_clip(cx: &mut TestAppContext) {
        let (v, cx) = sheet(cx);
        write(&v, 5., "here", cx);
        v.update_in(cx, |v, w, cx| {
            v.remove_item(0, w, cx);
            assert_eq!(v.item(cx).unwrap().name, "b.m4a");
            assert!(v.undo(false, w, cx));
            let i = v.item(cx).unwrap();
            assert_eq!((i.name.as_str(), i.notes.len()), ("a.m4a", 1), "shown again, with its note");
        });
    }

    #[gpui_kit::test]
    fn a_note_left_empty_is_no_change(cx: &mut TestAppContext) {
        let (v, cx) = sheet(cx);
        write(&v, 5., " ", cx);
        v.read_with(cx, |v, cx| assert!(v.item(cx).unwrap().notes.is_empty() && !v.can_undo(false, cx)));
    }

    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB88320 } else { c >> 1 }))
    }
}
