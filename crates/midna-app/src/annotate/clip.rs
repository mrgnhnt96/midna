//! Audio clips in the attach sheet (design: `design/audio-notes`, HANDOFF.md). A clip sits in the
//! strip beside the images. Its notes point at a moment or a range of it, kept in order of time,
//! and it goes to the agent as its path, its notes and a transcript written on this Mac
//! (`audio.rs`).
//!
//! [`View`] is the arithmetic of the waveform (what part of the clip shows, zoomed and panned);
//! [`Deck`] is what the sheet does with the clip on screen: where the playhead is, what the
//! pointer is dragging. The rest is the sheet's behaviour; `ui/annotate/clip.rs` draws it.
use super::{AnnotateView, Item, Kind, Mark, Note, Pane, Step};
use crate::audio::{Peaks, Player, Recorder, Transcriber, Transcript};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Clip {
    pub dur: f64,
    pub peaks: Arc<Peaks>,
    /// Shared by every copy of the clip, so undo keeps a transcript finished since.
    script: Arc<Script>,
}

struct Script {
    now: Mutex<Transcript>,
    /// Stops the work once no draft or undo step holds the clip.
    work: Mutex<Option<Transcriber>>,
}

impl Clip {
    pub fn new(dur: f64, peaks: Peaks) -> Clip {
        Clip { dur, peaks: Arc::new(peaks), script: Arc::new(Script { now: Mutex::new(Transcript::Writing), work: Mutex::new(None) }) }
    }

    pub fn transcript(&self) -> Transcript {
        self.script.now.lock().unwrap().clone()
    }

    pub fn writing(&self) -> bool {
        self.transcript() == Transcript::Writing
    }

    /// Write the transcript of the clip at `path`, and tell the sheets and trays when it's done.
    pub fn transcribe(&self, path: &Path, cx: &mut App) {
        let (work, run) = Transcriber::new(path);
        *self.script.now.lock().unwrap() = Transcript::Writing;
        *self.script.work.lock().unwrap() = Some(work);
        let script = Arc::downgrade(&self.script);
        cx.spawn(async move |cx| {
            let done = cx.background_executor().spawn(async move { run() }).await;
            let Some(script) = script.upgrade() else { return };
            *script.now.lock().unwrap() = done;
            cx.update(super::transcripts_changed);
        })
        .detach();
    }

    #[cfg(test)]
    pub fn set_transcript(&self, t: Transcript) {
        *self.script.now.lock().unwrap() = t;
    }
}

/// `0:19`, whole minutes and seconds (`75:00` past an hour).
pub fn clock(t: f64) -> String {
    let s = (t + 0.001) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `0:19.0`, to a tenth.
pub fn clock_tenths(t: f64) -> String {
    let d = (t * 10.).round().max(0.) as u64;
    format!("{}:{:02}.{}", d / 600, d / 10 % 60, d % 10)
}

/// A clip as the agent gets it: where the file is, the notes by time, and what was said.
pub fn clip_text(item: &Item, clip: &Clip) -> String {
    let mut out = format!("Audio: {}\n{}", item.name, item.path.display());
    if !item.notes.is_empty() {
        out.push_str("\n\nNotes (times are minutes:seconds into the clip):");
        for (i, n) in item.notes.iter().enumerate() {
            let text = n.text.trim();
            out.push_str(&format!("\n{}. {} {}", i + 1, n.mark.label(), if text.is_empty() { "(marked, no note)" } else { text }));
        }
    }
    match clip.transcript() {
        Transcript::Writing => out.push_str("\n\nTranscript:\n(still being written)"),
        Transcript::Lines(lines) => {
            out.push_str("\n\nTranscript:");
            for l in lines.iter() {
                let words: Vec<&str> = l.iter().map(|w| w.text.as_str()).collect();
                out.push_str(&format!("\n[{}] {}", clock(l.first().map_or(0., |w| w.t0)), words.join(" ")));
            }
        }
        Transcript::NoSpeech | Transcript::Failed | Transcript::TooOld => {}
    }
    out
}

// ------------------------------------------------------------------ what part shows

/// The part of a clip on screen: `z` times closer than the whole clip, from `a` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub dur: f64,
    pub z: f64,
    pub a: f64,
}

/// The shortest range: anything less is a moment.
pub(super) const RANGE_MIN: f64 = 0.1;
/// The closest zoom shows this much.
const CLOSEST: f64 = 2.;
/// One step of the zoom buttons and ⌘+ ⌘−.
pub const ZOOM_STEP: f64 = 1.5;

impl View {
    pub fn whole(dur: f64) -> View {
        View { dur, z: 1., a: 0. }
    }

    /// Seconds on screen.
    pub fn span(&self) -> f64 {
        self.dur / self.z
    }

    pub fn end(&self) -> f64 {
        self.a + self.span()
    }

    pub fn max_zoom(&self) -> f64 {
        (self.dur / CLOSEST).max(1.)
    }

    pub fn fits(&self) -> bool {
        self.z <= 1.001
    }

    pub fn closest(&self) -> bool {
        self.z >= self.max_zoom() - 0.001
    }

    pub fn shows(&self, t: f64) -> bool {
        (self.a..=self.end()).contains(&t)
    }

    /// Where `t` is across the view, 0..1 when it shows.
    pub fn x(&self, t: f64) -> f32 {
        ((t - self.a) / self.span()) as f32
    }

    fn kept(mut self) -> View {
        self.z = self.z.clamp(1., self.max_zoom());
        self.a = self.a.clamp(0., (self.dur - self.span()).max(0.));
        self
    }

    pub fn panned(self, a: f64) -> View {
        View { a, ..self }.kept()
    }

    /// Zoomed by `by`, keeping `t` where it is on screen.
    pub fn zoomed(self, by: f64, t: f64) -> View {
        let f = (t - self.a) / self.span();
        let mut v = View { z: self.z * by, ..self }.kept();
        v.a = t - f * v.span();
        v.kept()
    }

    /// From `a` to `b`, no closer than the closest zoom.
    pub fn between(self, a: f64, b: f64) -> View {
        View { z: self.dur / (b - a).max(0.001), a, ..self }.kept()
    }

    /// The view centred on `t`, `secs` wide.
    pub fn around(self, t: f64, secs: f64) -> View {
        let mut v = View { z: self.dur / secs, ..self }.kept();
        v.a = t - v.span() / 2.;
        v.kept()
    }

    /// Moved, and zoomed out if it must be, to show all of `a` to `b`.
    fn revealing(self, a: f64, b: f64) -> View {
        let v = if b - a > self.span() { View { z: self.dur / ((b - a) * 1.2), ..self }.kept() } else { self };
        if a < v.a || b > v.end() { v.panned((a + b) / 2. - v.span() / 2.) } else { v }
    }

    /// `Fit`, `338%`, and `42×` once a percentage would be a long number.
    pub fn label(&self) -> String {
        match self.z {
            _ if self.fits() => "Fit".into(),
            z if z < 9.995 => format!("{:.0}%", z * 100.),
            z => format!("{z:.0}×"),
        }
    }

    /// The ruler's labelled times, for one `px` wide.
    pub fn ticks(&self, px: f32) -> Vec<(f64, String)> {
        const STEPS: [f64; 16] = [0.1, 0.2, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1200., 1800., 3600.];
        let most = (px / TICK_ROOM).floor().max(2.) as f64;
        let step = STEPS.into_iter().find(|s| self.span() / s <= most).unwrap_or_else(|| (self.span() / 3600. / most).ceil() * 3600.);
        let first = (self.a / step - 0.001).ceil().max(0.) as u64;
        (first..).map(|i| i as f64 * step).take_while(|t| *t <= self.end() + 0.001).map(|t| (t, if step < 1. { clock_tenths(t) } else { clock(t) })).collect()
    }
}

/// Room a ruler label needs, in pixels.
const TICK_ROOM: f32 = 76.;

/// Pins on a waveform `px` wide, left to right: where each group starts and the notes in it.
/// Notes closer than a pin's width share a group.
pub fn pin_groups(notes: &[Note], v: &View, px: f32) -> Vec<(f32, Vec<usize>)> {
    let mut out: Vec<(f32, f32, Vec<usize>)> = vec![];
    for (i, n) in notes.iter().enumerate() {
        let Some((a, b)) = n.mark.time() else { continue };
        if b.unwrap_or(a) < v.a - 0.001 || a > v.end() {
            continue;
        }
        let x = v.x(a).max(0.) * px;
        match out.last_mut() {
            Some((at, last, is)) if x - *last < 27. && x - *at < 60. => {
                is.push(i);
                *last = x;
            }
            _ => out.push((x, x, vec![i])),
        }
    }
    out.into_iter().map(|(at, _, is)| (at, is)).collect()
}

// ------------------------------------------------------------------ playing, and the pointer

/// What the pointer is dragging on the clip.
#[derive(Clone, Debug)]
pub enum Grab {
    /// A new note from `a`; a range once `b` is set.
    Mark { a: f64, b: Option<f64> },
    /// The start or end of the selected note.
    Grip { start: bool },
    Pan { a: f64 },
    /// The ruler: the playhead, within what shows.
    Ruler,
    /// The strip below: the playhead, across the whole clip.
    Strip,
    /// An edge of the strip's window.
    Edge { left: bool, from: View },
}

struct Dragging {
    grab: Grab,
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// What Esc puts back.
    before: (f64, View, bool),
    was_playing: bool,
    items: Option<Step>,
}

/// The clip on screen: where the playhead is and how it's looked at.
pub struct Deck {
    pub t: f64,
    pub view: View,
    pub playing: bool,
    pub speed: f32,
    /// The view goes along with the playhead. Panning stops that.
    pub follow: bool,
    /// Playing just a note's part: stop here.
    until: Option<f64>,
    player: Option<Player>,
    drag: Option<Dragging>,
    /// The time under the pointer.
    pub hover: Option<f64>,
    /// When the playhead was last scrubbed, for the short sound it makes.
    scrubbed: Option<Instant>,
    frame: Option<Instant>,
}

impl Default for Deck {
    fn default() -> Deck {
        Deck { t: 0., view: View::whole(1.), playing: false, speed: 1., follow: true, until: None, player: None, drag: None, hover: None, scrubbed: None, frame: None }
    }
}

/// How long a moment's note plays for.
const MOMENT_PLAYS: f64 = 3.;
/// The sound a scrub makes lasts this long past the last move.
const SCRUB_SOUND: Duration = Duration::from_millis(120);
/// Moving less than this (px) is a click.
const DRAG_MIN: f32 = 4.;

impl Deck {
    /// Show a clip from its start.
    pub fn load(&mut self, item: Option<&Item>) {
        let speed = self.speed;
        *self = Deck { speed, ..Deck::default() };
        if let Some((item, clip)) = item.and_then(|i| Some((i, i.clip()?))) {
            self.view = View::whole(clip.dur);
            self.player = Player::open(&item.path);
        }
    }

    pub fn dragging(&self) -> Option<&Grab> {
        self.drag.as_ref().map(|d| &d.grab)
    }

    /// The range being marked.
    pub fn ghost(&self) -> Option<(f64, f64)> {
        match self.dragging()? {
            Grab::Mark { a, b: Some(b) } => Some((a.min(*b), a.max(*b))),
            _ => None,
        }
    }

    pub fn pause(&mut self) {
        self.playing = false;
        self.until = None;
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    fn play(&mut self) {
        if self.t >= self.view.dur - 0.01 {
            self.t = 0.;
        }
        self.follow = true;
        if !self.view.shows(self.t) {
            self.view = self.view.panned(self.t - self.view.span() * 0.1);
        }
        let Some(p) = &self.player else { return };
        p.seek(self.t);
        self.playing = p.play(self.speed);
    }

    fn seek(&mut self, t: f64) {
        self.t = t.clamp(0., self.view.dur);
        self.until = None;
        self.follow = true;
        if !self.view.shows(self.t) {
            self.view = self.view.panned(self.t - self.view.span() * 0.1);
        }
        if self.playing && let Some(p) = &self.player {
            p.seek(self.t);
        }
    }

    /// A short sound of where the playhead is, while it's dragged.
    fn scrub_sound(&mut self) {
        if let Some(p) = &self.player && self.t < self.view.dur - 0.05 {
            p.seek(self.t);
            p.play(1.);
            self.scrubbed = Some(Instant::now());
        }
    }

    /// Catch up with the player. Returns whether to draw another frame.
    fn tick(&mut self) -> bool {
        if self.scrubbed.is_some_and(|at| at.elapsed() > SCRUB_SOUND) {
            self.scrubbed = None;
            if let Some(p) = &self.player && !self.playing {
                p.pause();
            }
        }
        if self.playing && let Some(p) = &self.player {
            let end = self.until.unwrap_or(self.view.dur);
            let on = p.playing();
            self.t = if on { p.at().min(self.view.dur) } else { self.view.dur };
            if !on || self.t >= end {
                self.t = end;
                self.pause();
            } else if self.follow && self.drag.is_none() && self.t > self.view.end() {
                self.view = self.view.panned(self.t);
            }
        }
        self.playing || self.scrubbed.is_some()
    }
}

/// A recording under way, and the moments marked in it.
pub struct Recording {
    pub rec: Recorder,
    pub marks: Vec<f64>,
}

/// A recording shorter than this is thrown away, and one this long can be brought back.
const RECORD_MIN: f64 = 1.;
const DISCARD_UNDO: f64 = 3.;

impl AnnotateView {
    pub fn clip<'a>(&self, cx: &'a App) -> Option<&'a Clip> {
        self.item(cx)?.clip()
    }

    /// Called as the sheet draws: move the playhead, the view and a recording along.
    pub fn clip_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = self.deck.frame.replace(now).map_or(0., |f| (now - f).as_secs_f64().min(0.1));
        let mut again = self.deck.tick();
        if let Some(r) = &mut self.recording {
            r.rec.sample();
            again = true;
        }
        again |= self.pull_past_edge(dt, cx);
        if again {
            window.request_animation_frame();
        } else {
            self.deck.frame = None;
        }
    }

    // -------------------------------------------------------------- playing

    pub fn play_pause(&mut self, cx: &mut Context<Self>) {
        if self.deck.playing { self.deck.pause() } else { self.deck.play() }
        cx.notify();
    }

    /// Play from `t`.
    pub fn play_from(&mut self, t: f64, cx: &mut Context<Self>) {
        self.deck.seek(t);
        if !self.deck.playing {
            self.deck.play();
        }
        cx.notify();
    }

    pub fn seek(&mut self, t: f64, cx: &mut Context<Self>) {
        self.deck.seek(t);
        cx.notify();
    }

    /// Play only note `i`'s part; a moment plays a few seconds.
    pub fn play_part(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.pick(i, window, cx) else { return };
        let Some((a, b)) = self.item(cx).and_then(|s| s.notes.get(i)?.mark.time()) else { return };
        self.play_from(a, cx);
        self.deck.until = Some(b.unwrap_or(a + MOMENT_PLAYS).min(self.deck.view.dur));
    }

    pub fn next_speed(&mut self, cx: &mut Context<Self>) {
        self.deck.speed = match self.deck.speed {
            1. => 1.5,
            1.5 => 2.,
            2. => 0.5,
            _ => 1.,
        };
        if self.deck.playing && let Some(p) = &self.deck.player {
            p.set_rate(self.deck.speed);
        }
        cx.notify();
    }

    // -------------------------------------------------------------- notes

    /// Select note `i` (finishing the one being edited), show it and put the playhead at its
    /// start. Returns where it is now.
    pub fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let i = self.settle(i, window, cx)?;
        self.said = None;
        self.sel = Some(i);
        if let Some((a, b)) = self.item(cx).and_then(|s| s.notes.get(i)?.mark.time()) {
            self.deck.view = self.deck.view.revealing(a, b.unwrap_or(a));
            self.deck.seek(a);
        }
        cx.notify();
        Some(i)
    }

    /// N, the Note here button and the waveform: a note at `a`, or from `a` to `b`.
    pub fn note_at(&mut self, a: f64, b: Option<f64>, window: &mut Window, cx: &mut Context<Self>) {
        let dur = self.deck.view.dur;
        let mark = match b {
            Some(b) => Mark::range(a.clamp(0., dur), b.clamp(0., dur)),
            None => Mark::Moment(a.clamp(0., dur)),
        };
        self.add_note(mark, window, cx);
        if let Some((a, _)) = mark.time() {
            self.deck.seek(a);
        }
    }

    /// I and O: the selected note starts or ends at the playhead.
    pub fn set_edge(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
        let (t, Some(i)) = (self.deck.t, self.sel) else {
            return self.toast("Select a note first.", cx);
        };
        let Some((a, b)) = self.item(cx).and_then(|s| s.notes.get(i)?.mark.time()) else { return };
        self.keep(cx);
        let mark = if start { Mark::range(t, b.unwrap_or(a)) } else { Mark::range(a, t) };
        self.set_mark(i, mark, cx);
    }

    fn set_mark(&mut self, i: usize, mark: Mark, cx: &mut Context<Self>) {
        self.update_item(cx, |s| {
            if let Some(n) = s.notes.get_mut(i) {
                n.mark = mark;
            }
        });
        self.sort_notes(cx);
        self.sync(cx);
        cx.notify();
    }

    /// Keep a clip's notes in order of time, and the same ones selected and edited.
    pub(super) fn sort_notes(&mut self, cx: &mut Context<Self>) {
        let order = self.update_item(cx, |s| {
            s.clip()?;
            let mut order: Vec<usize> = (0..s.notes.len()).collect();
            let start = |i: usize| s.notes[i].mark.time().map_or(0., |t| t.0);
            order.sort_by(|&a, &b| start(a).total_cmp(&start(b)));
            s.notes = order.iter().map(|&i| s.notes[i].clone()).collect();
            Some(order)
        });
        if let Some(order) = order.flatten() {
            let moved = |i: Option<usize>| i.and_then(|i| order.iter().position(|&o| o == i));
            (self.sel, self.editing) = (moved(self.sel), moved(self.editing));
        }
    }

    /// A pin standing for several notes: zoom to them, or step through them when they can't be
    /// told apart any closer.
    pub fn spread(&mut self, notes: &[usize], window: &mut Window, cx: &mut Context<Self>) {
        let start = |i: &usize| self.item(cx).and_then(|s| s.notes.get(*i)?.mark.time()).map(|t| t.0);
        let (Some(a), Some(b)) = (notes.first().and_then(start), notes.last().and_then(start)) else { return };
        let v = self.deck.view;
        if v.closest() || b - a < 0.05 {
            let next = self.sel.and_then(|s| notes.iter().position(|&n| n == s)).map_or(0, |p| (p + 1) % notes.len());
            self.pick(notes[next], window, cx);
            return;
        }
        self.deck.view = v.around((a + b) / 2., ((b - a) * 1.5).min(v.span() / 1.5));
        self.deck.follow = false;
        cx.notify();
    }

    // -------------------------------------------------------------- zooming and panning

    /// Zoom by `by` (None shows the whole clip) about `t`, the playhead or the middle.
    pub fn zoom_clip(&mut self, by: Option<f64>, t: Option<f64>, cx: &mut Context<Self>) {
        let v = self.deck.view;
        let t = t.unwrap_or(if v.shows(self.deck.t) { self.deck.t } else { v.a + v.span() / 2. });
        self.deck.view = by.map_or(View::whole(v.dur), |by| v.zoomed(by, t));
        if !self.deck.view.shows(self.deck.t) {
            self.deck.follow = false;
        }
        cx.notify();
    }

    /// Z: the view closes in on the note.
    pub fn zoom_to_note(&mut self, i: Option<usize>, cx: &mut Context<Self>) {
        let Some((a, b)) = i.and_then(|i| self.item(cx)?.notes.get(i)?.mark.time()) else {
            return self.toast("Select a note first.", cx);
        };
        let (mid, secs) = b.map_or((a, 4.), |b| ((a + b) / 2., (b - a) * 1.25));
        self.deck.view = self.deck.view.around(mid, secs);
        if !self.deck.view.shows(self.deck.t) {
            self.deck.follow = false;
        }
        cx.notify();
    }

    /// A wheel or trackpad over the waveform, its ruler or the strip (`strip`). ⌘ zooms about
    /// the pointer and sideways pans; scrolling up and down is left alone (false).
    pub fn clip_wheel(&mut self, ev: &ScrollWheelEvent, strip: bool, cx: &mut Context<Self>) -> bool {
        let d = ev.delta.pixel_delta(px(super::WHEEL_LINE));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if ev.modifiers.platform || ev.modifiers.control {
            let t = self.time_at(ev.position, strip);
            self.zoom_clip(Some((dy.clamp(-60., 60.) as f64 * 0.01).exp()), t, cx);
            return true;
        }
        let dx = if ev.modifiers.shift && dx == 0. { dy } else { dx };
        let Some(b) = self.wave.get() else { return false };
        if self.deck.view.fits() || (!ev.modifiers.shift && dx.abs() <= dy.abs()) {
            return false;
        }
        self.deck.follow = false;
        self.deck.view = self.deck.view.panned(self.deck.view.a - (dx / f32::from(b.size.width)) as f64 * self.deck.view.span());
        self.deck.hover = self.time_at(ev.position, false);
        cx.notify();
        true
    }

    pub fn clip_pinch(&mut self, ev: &PinchEvent, strip: bool, cx: &mut Context<Self>) {
        let t = self.time_at(ev.position, strip);
        self.zoom_clip(Some((1. + ev.delta).max(0.1) as f64), t, cx);
    }

    // -------------------------------------------------------------- the pointer

    /// The time under `p` on the waveform, or on the strip, which is the whole clip. Not kept
    /// within the clip.
    fn time_at(&self, p: Point<Pixels>, strip: bool) -> Option<f64> {
        let b = if strip { self.overview.get() } else { self.wave.get() }?;
        let f = f32::from(p.x - b.origin.x) as f64 / f32::from(b.size.width).max(1.) as f64;
        let v = self.deck.view;
        Some(if strip { f * v.dur } else { v.a + f * v.span() })
    }

    /// The time under `p` on the waveform, kept within the clip.
    pub fn time_under(&self, p: Point<Pixels>) -> Option<f64> {
        self.time_at(p, false).map(|t| t.clamp(0., self.deck.view.dur))
    }

    /// The pointer is over the waveform or ruler at `p`, or has left.
    pub fn hover_clip(&mut self, p: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let t = p.and_then(|p| self.time_at(p, false)).filter(|&t| self.deck.view.shows(t));
        if self.deck.drag.is_none() && self.deck.hover != t {
            self.deck.hover = t;
            cx.notify();
        }
    }

    /// The pointer went down on the waveform.
    pub fn wave_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pan = ev.modifiers.alt || ev.button == MouseButton::Middle;
        let Some(t) = self.time_at(ev.position, false) else { return };
        let a = self.deck.view.a;
        let dur = self.deck.view.dur;
        self.grab(if pan { Grab::Pan { a } } else { Grab::Mark { a: t.clamp(0., dur), b: None } }, ev.position, window, cx);
    }

    pub fn grab(&mut self, grab: Grab, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        // A grip belongs to the selected note, which stays selected; so does a pan's.
        self.commit(window, cx);
        if self.deck.drag.is_some() {
            return;
        }
        self.focus.focus(window, cx);
        let (was_playing, items) = (self.deck.playing, matches!(grab, Grab::Grip { .. }).then(|| self.step(cx)).flatten());
        let before = (self.deck.t, self.deck.view, self.deck.follow);
        self.deck.until = None;
        let scrub = matches!(grab, Grab::Ruler | Grab::Strip);
        if scrub && was_playing {
            self.deck.pause();
        }
        self.deck.drag = Some(Dragging { grab, from: p, at: p, before, was_playing, items });
        if scrub {
            self.clip_move(p, cx);
        }
        cx.notify();
    }

    pub fn clip_move(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(t), Some(strip)) = (self.time_at(p, false), self.time_at(p, true)) else { return };
        let width = self.wave.get().map_or(1., |b| f32::from(b.size.width));
        let v = self.deck.view;
        let t = t.clamp(0., v.dur);
        let Some(d) = &mut self.deck.drag else { return };
        d.at = p;
        let moved = f32::from(p.x - d.from.x);
        match &mut d.grab {
            Grab::Mark { b, .. } => {
                if moved.abs() > DRAG_MIN || b.is_some() {
                    *b = Some(t);
                    self.deck.hover = Some(t);
                }
            }
            Grab::Grip { start } => {
                let start = *start;
                let Some(i) = self.sel else { return };
                let Some((a, Some(b))) = self.item(cx).and_then(|s| s.notes.get(i)?.mark.time()) else { return };
                let mark = if start { Mark::Range { a: t.min(b - RANGE_MIN).max(0.), b } } else { Mark::Range { a, b: t.max(a + RANGE_MIN).min(v.dur) } };
                // Put in order when it's let go, so the note being dragged keeps its place.
                self.update_item(cx, |s| s.notes[i].mark = mark);
                self.deck.hover = Some(t);
            }
            Grab::Pan { a } => {
                self.deck.view = v.panned(*a - (moved / width) as f64 * v.span());
                self.deck.follow = false;
            }
            Grab::Ruler => {
                self.deck.t = t.clamp(v.a, v.end());
                self.deck.hover = Some(self.deck.t);
                self.deck.scrub_sound();
            }
            Grab::Strip => {
                self.deck.t = strip.clamp(0., v.dur);
                self.deck.follow = true;
                let m = v.span() * 0.1;
                let a = if self.deck.t < v.a + m { self.deck.t - m } else if self.deck.t > v.end() - m { self.deck.t - v.span() + m } else { v.a };
                self.deck.view = v.panned(a);
                self.deck.hover = Some(self.deck.t);
                self.deck.scrub_sound();
            }
            Grab::Edge { left, from } => {
                let (o, least) = (strip.clamp(0., v.dur), v.dur / v.max_zoom());
                self.deck.view = if *left { v.between(o.min(from.end() - least), from.end()) } else { v.between(from.a, o.max(from.a + least)) };
                self.deck.follow = false;
            }
        }
        cx.notify();
    }

    /// A drag held past the edge of a zoomed waveform pulls the view along.
    fn pull_past_edge(&mut self, dt: f64, cx: &mut Context<Self>) -> bool {
        let (Some(d), Some(b)) = (&self.deck.drag, self.wave.get()) else { return false };
        let at = d.at;
        let over = f32::from(if at.x < b.left() { at.x - b.left() } else { (at.x - b.right()).max(px(0.)) });
        if over == 0. || self.deck.view.fits() || !matches!(d.grab, Grab::Mark { .. } | Grab::Grip { .. } | Grab::Ruler) {
            return false;
        }
        let v = self.deck.view;
        self.deck.view = v.panned(v.a + (over / 60.).clamp(-1., 1.) as f64 * v.span() * 1.2 * dt);
        self.clip_move(at, cx);
        true
    }

    pub fn clip_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.deck.drag.take() else { return };
        match d.grab {
            Grab::Mark { a, b } => self.note_at(a, b.filter(|b| (b - a).abs() >= RANGE_MIN), window, cx),
            Grab::Grip { .. } => {
                let now = self.step(cx);
                if let (Some(before), Some(now)) = (d.items, now) && !before.same(&now) {
                    self.keep_step(before);
                }
                self.sort_notes(cx);
                self.sync(cx);
            }
            Grab::Ruler | Grab::Strip => {
                self.deck.hover = None;
                self.deck.follow = true;
                if d.was_playing {
                    self.deck.play();
                }
            }
            Grab::Pan { .. } | Grab::Edge { .. } => {}
        }
        cx.notify();
    }

    /// Esc during a drag puts the times, the view and the playhead back as they were.
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.deck.drag.take() else { return false };
        if let Some(before) = d.items {
            self.update_draft(cx, |draft| draft.items = before.items);
        }
        (self.deck.t, self.deck.view, self.deck.follow) = d.before;
        self.deck.hover = None;
        if d.was_playing && !self.deck.playing {
            let (follow, view) = (self.deck.follow, self.deck.view);
            self.deck.play();
            (self.deck.follow, self.deck.view) = (follow, view);
        }
        cx.notify();
        true
    }

    // -------------------------------------------------------------- the transcript

    /// Try again, after it failed.
    pub fn retry_transcript(&mut self, cx: &mut Context<Self>) {
        if let Some((clip, path)) = self.item(cx).and_then(|s| Some((s.clip()?.clone(), s.path.clone()))) {
            clip.transcribe(&path, cx);
            self.sync(cx);
            cx.notify();
        }
    }

    // -------------------------------------------------------------- recording

    /// ⇧⌘R and the Record buttons: start recording, once macOS lets Midna hear.
    pub fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() || self.target.is_none() {
            return;
        }
        self.commit(window, cx);
        self.deck.pause();
        self.said = None;
        match crate::audio::mic_allowed() {
            Some(true) => self.start_recording(cx),
            Some(false) => {
                self.pane = Pane::NoMic;
                cx.notify();
            }
            None => {
                let (tx, rx) = async_channel::bounded(1);
                crate::audio::ask_for_mic(move |ok| {
                    let _ = tx.try_send(ok);
                });
                cx.spawn_in(window, async move |this, cx| {
                    let ok = rx.recv().await.unwrap_or(false);
                    let _ = this.update_in(cx, |v, _, cx| {
                        // The sheet may have been closed while macOS was asking.
                        if !v.is_open() {
                        } else if ok {
                            v.start_recording(cx);
                        } else {
                            v.pane = Pane::NoMic;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn start_recording(&mut self, cx: &mut Context<Self>) {
        let path = match recording_path() {
            Ok(p) => p,
            Err(e) => return self.toast(format!("Couldn't start recording: {e}"), cx),
        };
        match Recorder::start(path) {
            Ok(rec) => {
                self.pane = Pane::Items;
                self.recording = Some(Recording { rec, marks: vec![] });
            }
            Err(e) => self.toast(format!("Couldn't start recording: {e}"), cx),
        }
        cx.notify();
    }

    /// N while recording: an empty note at this moment.
    pub fn mark_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.recording {
            let t = r.rec.secs();
            r.marks.push(t);
            cx.notify();
        }
    }

    /// Space, Stop, or the sheet closing: keep the recording as a clip.
    pub fn stop_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_recording(true, window, cx);
    }

    pub fn discard_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_recording(false, window, cx);
    }

    fn finish_recording(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Recording { rec, marks }) = self.recording.take() else { return };
        let path = rec.path.clone();
        let live = rec.peaks();
        let secs = rec.stop();
        cx.notify();
        if secs < if keep { RECORD_MIN } else { DISCARD_UNDO } {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let Some(dur) = crate::audio::length(&path) else {
            return self.toast("The recording couldn't be read.", cx);
        };
        let n = 1 + self.draft(cx).map_or(0, |d| d.items.iter().filter(|i| i.name.starts_with("Recording ")).count());
        let clip = Clip::new(dur, live);
        clip.transcribe(&path, cx);
        self.redraw_waveform(path.clone(), cx);
        let notes = marks.into_iter().map(|t| Note { mark: Mark::Moment(t.min(dur)), text: String::new() }).collect();
        let item = Item { name: format!("Recording {n}.m4a"), path, kind: Kind::Clip(clip), notes };
        if keep {
            self.keep(cx);
            let at = self.update_draft(cx, |d| {
                d.items.push(item);
                d.items.len() - 1
            });
            self.select_item(at.unwrap_or(0), window, cx);
            self.sync(cx);
        } else if let Some(mut step) = self.step(cx) {
            // Undo brings it back as if it had been kept.
            step.cur = step.items.len();
            step.items.push(item);
            self.keep_step(step);
            self.said = Some("Recording discarded.".into());
        }
    }
}

impl AnnotateView {
    /// Draw the recording at `path` from the file rather than the levels seen while it ran.
    /// Reading a long one takes seconds, so it starts with the levels.
    fn redraw_waveform(&self, path: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let file = path.clone();
            let Some((_, peaks)) = cx.background_executor().spawn(async move { crate::audio::read(&file) }).await else { return };
            let peaks = Arc::new(peaks);
            let redraw = |items: &mut Vec<Item>| {
                for i in items.iter_mut().filter(|i| i.path == path) {
                    if let Kind::Clip(c) = &mut i.kind {
                        c.peaks = peaks.clone();
                    }
                }
            };
            let _ = this.update(cx, |v, cx| {
                cx.update_global::<super::Drafts, _>(|d, _| d.0.values_mut().for_each(|d| redraw(&mut d.items)));
                v.history.values_mut().flat_map(|h| h.undo.iter_mut().chain(&mut h.redo)).for_each(|s| redraw(&mut s.items));
                cx.notify();
            });
        })
        .detach();
    }
}

/// `$TMPDIR/midna-audio/`, beside the images.
pub fn audio_dir() -> std::io::Result<PathBuf> {
    let d = std::env::temp_dir().join("midna-audio");
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

fn recording_path() -> std::io::Result<PathBuf> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(audio_dir()?.join(format!("recording-{ms}.m4a")))
}

pub fn looks_like_audio(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    matches!(ext.as_str(), "m4a" | "mp3" | "wav" | "aif" | "aiff" | "aifc" | "caf" | "aac" | "flac" | "m4b" | "ogg" | "oga" | "opus" | "amr" | "au")
}

/// Whether the file at `p` is audio the sheet can take: it must open, whatever it's called. Only
/// files named like audio are tried, so a dropped video or archive isn't read.
pub fn is_audio_file(p: &Path) -> bool {
    looks_like_audio(p) && crate::audio::is_audio_file(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Word;
    use ::core::prelude::v1::test;

    fn note(a: f64, b: Option<f64>, text: &str) -> Note {
        Note { mark: b.map_or(Mark::Moment(a), |b| Mark::Range { a, b }), text: text.into() }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn times() {
        assert_eq!((clock(0.), clock(19.9), clock(75.), clock(4500.)), ("0:00".into(), "0:19".into(), "1:15".into(), "75:00".into()));
        assert_eq!((clock_tenths(9.34), clock_tenths(59.96)), ("0:09.3".into(), "1:00.0".into()));
    }

    #[test]
    fn zooms_about_the_pointer_and_stays_in_the_clip() {
        let v = View::whole(48.).zoomed(4., 24.);
        assert!(near(v.span(), 12.) && near(v.a, 18.), "{v:?}");
        assert!(near(v.x(24.) as f64, 0.5));
        // At the start, the view can't go before it.
        assert!(near(View::whole(48.).zoomed(4., 0.).a, 0.));
        // No closer than two seconds, no further than the whole clip.
        assert!(near(View::whole(48.).zoomed(1e6, 10.).span(), 2.));
        assert_eq!(v.zoomed(0.001, 20.), View::whole(48.));
        // A clip shorter than that doesn't zoom.
        assert!(View::whole(1.5).zoomed(9., 1.).fits());
    }

    #[test]
    fn long_clips() {
        let hour = View::whole(3600.);
        assert_eq!(hour.zoomed(1e9, 0.).label(), "1800×");
        assert_eq!((hour.label(), hour.zoomed(1.5, 0.).label(), hour.zoomed(12., 0.).label()), ("Fit".into(), "150%".into(), "12×".into()));
        for (dur, z) in [(3600., 1.), (3600., 40.), (3600., 1800.), (4. * 3600., 1.), (20. * 3600., 1.), (48., 1.), (0.5, 1.)] {
            let v = View::whole(dur).zoomed(z, dur / 2.);
            let ticks = v.ticks(700.);
            assert!((1..=10).contains(&ticks.len()), "{dur} at {z}: {ticks:?}");
            assert!(ticks.iter().all(|(t, _)| *t >= v.a - 0.01 && *t <= v.end() + 0.01));
        }
        assert_eq!(hour.ticks(700.)[1], (600., "10:00".into()));
    }

    #[test]
    fn crowded_pins_share_one() {
        let v = View::whole(100.);
        let notes: Vec<Note> = [10., 12., 14., 50., 52., 90.].iter().map(|&t| note(t, None, "")).collect();
        let g = pin_groups(&notes, &v, 1000.);
        assert_eq!(g.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>(), [vec![0, 1, 2], vec![3, 4], vec![5]]);
        // Closer, they come apart; those out of view are gone.
        assert_eq!(pin_groups(&notes, &v.around(12., 10.), 1000.).len(), 3);
        // A range that began before the view keeps its pin at the edge.
        assert_eq!(pin_groups(&[note(10., Some(60.), "")], &v.panned(0.).around(50., 10.), 1000.), [(0., vec![0])]);
    }

    #[test]
    fn what_the_agent_gets() {
        let clip = Clip::new(48., Peaks::default());
        let mut item = Item { name: "bug.m4a".into(), path: "/tmp/bug.m4a".into(), kind: Kind::Clip(clip.clone()), notes: vec![note(9.3, None, "Here"), note(19., Some(27.), " ")] };
        let head = "Audio: bug.m4a\n/tmp/bug.m4a\n\nNotes (times are minutes:seconds into the clip):\n1. [0:09.3] Here\n2. [0:19.0-0:27.0] (marked, no note)";
        assert_eq!(clip_text(&item, &clip), format!("{head}\n\nTranscript:\n(still being written)"));
        let w = |t0: f64, text: &str| Word { t0, t1: t0 + 0.2, text: text.into() };
        clip.set_transcript(Transcript::Lines(Arc::new(vec![vec![w(1.2, "It"), w(1.5, "spins.")], vec![w(65., "Again.")]])));
        assert_eq!(clip_text(&item, &clip), format!("{head}\n\nTranscript:\n[0:01] It spins.\n[1:05] Again."));
        // Nothing said, or it failed: the notes go on their own.
        clip.set_transcript(Transcript::NoSpeech);
        assert_eq!(clip_text(&item, &clip), head);
        item.notes.clear();
        assert_eq!(clip_text(&item, &clip), "Audio: bug.m4a\n/tmp/bug.m4a");
    }
}
