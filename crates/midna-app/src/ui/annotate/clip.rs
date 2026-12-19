//! The attach sheet's clip: playing it, its waveform, ruler and overview, its transcript, and a
//! recording under way. State and behavior live in `crate::annotate::clip`.
use super::{badge, button, kbd, small, zoom_bar};
use crate::annotate::clip::{Grab, View, ZOOM_STEP, clock, clock_tenths, pin_groups};
use crate::annotate::{AnnotateView, Clip, Mark, MenuOf, Note};
use crate::audio::{LEVELS_PER_SEC, Peaks, Transcript, Word};
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::a11y::Node;
use crate::ui::header::{tip, tip_fixed};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

const BARS: usize = 150;
const OVERVIEW_BARS: usize = 180;
const THUMB_BARS: usize = 26;
/// A recording shows its last seconds, in this many bars.
const LIVE_SECS: f64 = 12.;
const LIVE_BARS: usize = 70;
/// The quietest a bar gets, so silence still reads as part of the clip.
const QUIET: f32 = 0.04;
const PIN: f32 = 24.;
/// The side margin of the waveform, and how far into it pins and grips at the ends may reach.
const BLEED: f32 = 12.;
/// Room over the waveform for the upper half of a selected pin and its ring.
const TOP: f32 = 16.;

/// `n` bars across `a..b` seconds, as loud as `amp` says, up to `end`. Bars sit on a fixed grid
/// of time, so panning slides them instead of reshaping them. Up to `played` they're drawn in
/// its color.
fn bars(amp: impl Fn(f64, f64) -> f32 + 'static, (a, b): (f64, f64), n: usize, end: f64, color: Hsla, played: Option<(f64, Hsla)>) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |at, _, window, _| {
            let (s, w, h) = ((b - a) / n as f64, f32::from(at.size.width) / n as f32, f32::from(at.size.height));
            let head = played.map(|(t, c)| ((((t - a) / (b - a)) as f32) * f32::from(at.size.width), c));
            let first = (a / s).floor() as i64;
            for i in first..=first + n as i64 {
                let t = i as f64 * s;
                if t < -s / 2. || t >= end {
                    continue;
                }
                let tall = (amp(t, t + s).min(1.) * 0.98).max(QUIET) * h;
                let x = ((i as f64 - a / s) as f32 + 0.2) * w;
                let mut bar = |from: f32, to: f32, c: Hsla| {
                    if to > from {
                        window.paint_quad(fill(Bounds::new(point(at.left() + px(from), at.top() + px((h - tall) / 2.)), size(px(to - from), px(tall))), c));
                    }
                };
                let (x1, split) = (x + 0.6 * w, head.map_or(x, |(p, _)| p.clamp(x, x + 0.6 * w)));
                if let Some((_, c)) = head {
                    bar(x, split, c);
                }
                bar(split, x1, color);
            }
        },
    )
}

fn loudness(peaks: &Arc<Peaks>) -> impl Fn(f64, f64) -> f32 + 'static {
    let peaks = peaks.clone();
    move |a, b| peaks.over(a, b)
}

/// All of a clip in a thumbnail.
pub(super) fn mini(c: &Clip, color: Hsla) -> impl IntoElement + use<> {
    bars(loudness(&c.peaks), (0., c.dur), THUMB_BARS, c.dur, color, None).size_full()
}

/// `0:09.3`, or `0:19.0–0:27.0`.
pub(super) fn at(m: &Mark) -> String {
    match m.time() {
        Some((a, None)) => clock_tenths(a),
        Some((a, Some(b))) => format!("{}–{}", clock_tenths(a), clock_tenths(b)),
        None => String::new(),
    }
}

fn selected(a: &AnnotateView, i: usize) -> bool {
    a.sel == Some(i) || a.editing == Some(i)
}

pub(super) fn stage(a: &AnnotateView, clip: &Clip, t: &Theme, window: &mut Window, cx: &mut Context<AnnotateView>) -> AnyElement {
    let (w, h) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
    let (short, side) = (h < super::SHORT, if w < super::TIGHT { 16. } else { 24. });
    let notes = a.item(cx).map(|i| i.notes.clone()).unwrap_or_default();
    let tall = if short { 88. } else { ((h - 2. * super::scrim_pad(window)) * 0.24).clamp(88., 240.) };
    let (clip, t) = (clip.clone(), t.clone());
    let head = move |a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>| {
        div().flex().flex_col().flex_none().child(playback(a, &clip, t, w < super::TIGHT, side, cx)).child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(px(side))
                .pt(px(4.))
                .pb(px(16.))
                .child(waveform(a, &clip, &notes, t, tall, cx))
                .child(ruler(a, t, cx))
                .child(overview(a, &clip, &notes, t, cx)),
        )
    };
    let (bg, line) = (t.term, t.line);
    let above = (!short).then(|| head(a, &t, cx));
    let row = move |a: &mut AnnotateView, i: usize, _: &mut Window, cx: &mut Context<AnnotateView>| match i.checked_sub(usize::from(short)) {
        None => head(a, &t, cx).into_any_element(),
        Some(0) => div().px(px(side)).pt(px(12.)).pb(px(4.)).when(short, |d| d.border_t_1().border_color(t.line)).child(crate::ui::caps_label(&t, "Transcript")).into_any_element(),
        Some(i) => div().px(px(side)).children(transcript(a, i - 1, &t, cx)).into_any_element(),
    };
    div()
        .id("annot-clip")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .bg(bg)
        .children(above)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .when(!short, |d| d.border_t_1().border_color(line))
                .child(list(a.words_list.clone(), cx.processor(row)).flex_1().min_h_0().pb(px(24.))),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ playing

fn playback(a: &AnnotateView, clip: &Clip, t: &Theme, tight: bool, side: f32, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let d = &a.deck;
    let (playing, line) = (d.playing, t.line);
    let v = d.view;
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap_x(px(12.))
        .gap_y(px(8.))
        .px(px(side))
        .py(px(12.))
        .child(
            div()
                .id("annot-play")
                .node(Role::Button, "annot-play", if playing { "Pause" } else { "Play" })
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(36.))
                .rounded_full()
                .border_1()
                .border_color(t.line)
                .bg(t.raised)
                .cursor_pointer()
                .hover(move |s| s.bg(line))
                .tooltip(tip_fixed(if playing { "Pause" } else { "Play" }, "Space"))
                .on_click(cx.listener(|v, _, _, cx| v.play_pause(cx)))
                .child(if playing { Icon::Pause } else { Icon::PlayFill }.el(16., t.fg)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .min_w(px(136.))
                .font_family(t.mono_font.clone())
                .text_size(px(13.))
                .child(clock_tenths(d.t))
                .child(div().text_color(t.dim).whitespace_nowrap().child(format!(" / {}", clock_tenths(clip.dur)))),
        )
        .child(
            small(t, "annot-speed", "Playback speed")
                .tooltip(tip("Playback speed"))
                .on_click(cx.listener(|v, _, _, cx| v.next_speed(cx)))
                .child(format!("{}×", d.speed)),
        )
        .child(div().flex_1())
        .when(playing && !d.follow, |x| {
            x.child(small(t, "annot-follow", "Follow playhead").on_click(cx.listener(|v, _, _, cx| v.seek(v.deck.t, cx))).child("Follow playhead"))
        })
        .child(zoom_bar(t, v.label(), (v.fits(), v.closest()), "Fit the whole clip", cx, |v, way, cx| {
            let by = match way {
                0 => None,
                w if w > 0 => Some(ZOOM_STEP),
                _ => Some(1. / ZOOM_STEP),
            };
            v.zoom_clip(by, None, cx)
        }))
        .child(
            small(t, "annot-note-here", "Note here")
                .tooltip(tip_fixed("Note the moment at the playhead", "N"))
                .on_click(cx.listener(|v, _, w, cx| v.note_at(v.deck.t, None, w, cx)))
                .child(Icon::Plus.el(14., t.dim))
                .child("Note here")
                .when(!tight, |d| d.child(kbd(t, "N", false))),
        )
}

// ------------------------------------------------------------------ the waveform

/// Follows a drag anywhere in the window, and tells `cell` where this is. Listened for on every
/// frame, so a press let go before the next one still counts; without a drag, the calls do
/// nothing.
fn tracked(cell: &Rc<std::cell::Cell<Option<Bounds<Pixels>>>>, drags: bool, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let (cell, entity) = (cell.clone(), cx.entity());
    canvas(
        move |b, window, _| {
            if cell.get() != Some(b) {
                cell.set(Some(b));
                window.refresh();
            }
        },
        move |_, _, window, _| {
            if !drags {
                return;
            }
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && matches!(ev.pressed_button, Some(MouseButton::Left | MouseButton::Middle)) {
                    e.update(cx, |v, cx| v.clip_move(ev.position, cx));
                }
            });
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                if phase == DispatchPhase::Bubble && matches!(ev.button, MouseButton::Left | MouseButton::Middle) {
                    e.update(cx, |v, cx| v.clip_up(w, cx));
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A full-height line `w` wide, centred on `x`.
fn line(x: f32, w: f32, color: Hsla) -> Div {
    div().absolute().top_0().bottom_0().left(px(x - w / 2.)).w(px(w)).bg(color)
}

fn waveform(a: &AnnotateView, clip: &Clip, notes: &[Note], t: &Theme, tall: f32, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let d = &a.deck;
    let v = d.view;
    let w = a.wave.get().map_or(600., |b| f32::from(b.size.width));
    let x = |at: f64| v.x(at) * w;

    let mut marks: Vec<AnyElement> = vec![];
    let span = |from: f64, to: f64, on: bool| {
        // Cut a little past the edges, so a range that goes on has no side there.
        let (l, r) = (x(from).max(-4.), x(to).min(w + 4.));
        div().absolute().top_0().bottom_0().left(px(l)).w(px((r - l).max(2.))).border_2().border_dashed().border_color(t.accent).rounded(px(3.)).bg(t.accent.opacity(if on { 0.26 } else { 0.14 }))
    };
    let mut grips: Vec<AnyElement> = vec![];
    for (i, n) in notes.iter().enumerate() {
        let Some((from, to)) = n.mark.time() else { continue };
        if to.unwrap_or(from) < v.a || from > v.end() {
            continue;
        }
        let Some(to) = to else {
            marks.push(line(x(from), 2., t.accent).into_any_element());
            continue;
        };
        marks.push(span(from, to, selected(a, i)).into_any_element());
        if selected(a, i) {
            for (start, at) in [(true, from), (false, to)].into_iter().filter(|(_, at)| v.shows(*at)) {
                let id = if start { "annot-grip-start" } else { "annot-grip-end" };
                let accent = t.accent;
                grips.push(
                    line(x(at) + BLEED, 12., transparent_black())
                        .id(id)
                        .node(Role::Splitter, id, if start { "Start of the note" } else { "End of the note" })
                        .cursor_ew_resize()
                        .hover(move |s| s.bg(accent.opacity(0.4)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                                cx.stop_propagation();
                                v.grab(Grab::Grip { start }, ev.position, w, cx);
                            }),
                        )
                        .into_any_element(),
                );
            }
        }
    }
    if let Some((from, to)) = d.ghost() {
        marks.push(span(from, to, true).into_any_element());
    }
    if let Some(h) = d.hover.filter(|h| v.shows(*h)) {
        marks.push(line(x(h), 1., t.dim).into_any_element());
    }
    if v.shows(d.t) {
        marks.push(line(x(d.t), 2., t.fg).into_any_element());
    }

    let mut pins: Vec<AnyElement> = vec![];
    for (at, is) in pin_groups(notes, &v, w) {
        if is.len() > 2 {
            let on = is.iter().any(|&i| selected(a, i));
            let (first, last) = (is[0] + 1, is[is.len() - 1] + 1);
            let label = format!("{first}–{last}");
            let wide = 14. + 7.5 * label.chars().count() as f32;
            pins.push(
                pin(("annot-pins", first), format!("annot-pins-{first}"), format!("Notes {first} to {last}, zoom to them"), at, 0., wide, px(PIN / 2.), on, t)
                    .tooltip(tip("Zoom to these notes"))
                    .on_click(cx.listener(move |v, _, w, cx| v.spread(&is, w, cx)))
                    .child(badge(t, label, PIN).w(px(wide)))
                    .into_any_element(),
            );
            continue;
        }
        for (k, i) in is.into_iter().enumerate() {
            let on = selected(a, i);
            // A range's pin is square, as its badge in the notes is.
            let corner = px(if matches!(notes[i].mark, Mark::Range { .. }) { 4. } else { PIN / 2. });
            let at = if k == 0 { at } else { v.x(notes[i].mark.time().map_or(0., |m| m.0)).max(0.) * w };
            pins.push(
                pin(("annot-pin", i), format!("annot-pin-{}", i + 1), format!("Note {} at {}", i + 1, self::at(&notes[i].mark)), at, 15. * k as f32, PIN, corner, on, t)
                    .on_click(cx.listener(move |v, _, w, cx| v.edit(i, w, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            v.open_menu(MenuOf::Note(i), ev.position, w, cx);
                        }),
                    )
                    .child(badge(t, i + 1, PIN).rounded(corner))
                    .into_any_element(),
            );
        }
    }

    let panning = matches!(d.dragging(), Some(Grab::Pan { .. }));
    let sizing = matches!(d.dragging(), Some(Grab::Grip { .. }));
    let wave = div()
        .id("annot-wave")
        .node(Role::Image, "annot-wave", "Waveform")
        .relative()
        .w_full()
        .h(px(tall))
        .map(|d| if panning { d.cursor_grabbing() } else if sizing { d.cursor_ew_resize() } else { d.cursor_crosshair() })
        .on_mouse_down(MouseButton::Left, cx.listener(|v, ev: &MouseDownEvent, w, cx| v.wave_down(ev, w, cx)))
        .on_mouse_down(MouseButton::Middle, cx.listener(|v, ev: &MouseDownEvent, w, cx| v.wave_down(ev, w, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|v, ev: &MouseDownEvent, w, cx| {
                if let Some(t) = v.time_under(ev.position) {
                    v.open_menu(MenuOf::Wave(t), ev.position, w, cx);
                }
            }),
        )
        .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, _, cx| v.hover_clip(Some(ev.position), cx)))
        .on_hover(cx.listener(|v, over: &bool, _, cx| {
            if !over {
                v.hover_clip(None, cx);
            }
        }))
        .child(tracked(&a.wave, true, cx))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .child(bars(loudness(&clip.peaks), (v.a, v.end()), BARS, v.dur, t.dim.opacity(0.75), Some((d.t, t.accent))).size_full())
                .children(marks),
        );
    // Pins and grips at the very ends reach into the side margin; anything further is cut.
    div()
        .relative()
        .mx(px(-BLEED))
        .px(px(BLEED))
        .mt(px(-2.))
        .pt(px(TOP))
        .overflow_hidden()
        .on_scroll_wheel(cx.listener(|v, ev: &ScrollWheelEvent, _, cx| {
            if v.clip_wheel(ev, false, cx) {
                cx.stop_propagation();
            }
        }))
        .id("annot-wave-box")
        .on_pinch(cx.listener(|v, ev: &PinchEvent, _, cx| {
            cx.stop_propagation();
            v.clip_pinch(ev, false, cx);
        }))
        .child(wave)
        .child(div().absolute().top(px(TOP)).bottom_0().left_0().w_full().children(grips))
        .children(pins)
}

/// A note's pin over the waveform's top edge, centred on `at`.
fn pin(id: (&'static str, usize), node: String, label: String, at: f32, down: f32, wide: f32, corner: Pixels, on: bool, t: &Theme) -> Stateful<Div> {
    let halo = |out: f32, c: Hsla| div().absolute().top(px(-out)).left(px(-out)).w(px(wide + 2. * out)).h(px(PIN + 2. * out)).rounded(corner + px(out)).bg(c);
    div()
        .id(id)
        .node(Role::Button, node, label)
        .absolute()
        .top(px(TOP - PIN / 2. + down))
        .left(px(BLEED + at - PIN / 2.))
        .w(px(wide))
        .h(px(PIN))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, _, cx| {
            // ⌥ pans, from the waveform.
            if !ev.modifiers.alt {
                cx.stop_propagation();
            }
        })
        .when(on, |d| d.child(halo(4., t.fg)))
        .child(halo(2., white()).shadow(vec![super::drop()]))
}

// ------------------------------------------------------------------ the ruler and the overview

fn ruler(a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let d = &a.deck;
    let v = d.view;
    let w = a.wave.get().map_or(600., |b| f32::from(b.size.width));
    let dragging = matches!(d.dragging(), Some(Grab::Ruler));
    let mut row = div()
        .id("annot-ruler")
        .group("annot-ruler")
        .node(Role::Slider, "annot-ruler", format!("Playhead at {}", clock_tenths(d.t)))
        .relative()
        .flex_none()
        .w_full()
        .h(px(32.))
        .border_t_1()
        .border_color(t.line)
        .cursor_ew_resize()
        .font_family(t.mono_font.clone())
        .text_size(px(11.))
        .line_height(px(11.))
        .text_color(t.dim)
        .on_mouse_down(MouseButton::Left, cx.listener(|v, ev: &MouseDownEvent, w, cx| v.grab(Grab::Ruler, ev.position, w, cx)))
        .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, _, cx| v.hover_clip(Some(ev.position), cx)))
        .on_hover(cx.listener(|v, over: &bool, _, cx| {
            if !over {
                v.hover_clip(None, cx);
            }
        }))
        .on_scroll_wheel(cx.listener(|v, ev: &ScrollWheelEvent, _, cx| {
            if v.clip_wheel(ev, false, cx) {
                cx.stop_propagation();
            }
        }));
    for (at, label) in v.ticks(w) {
        let x = v.x(at);
        row = row.child(div().absolute().top_0().left(px((x * w).min(w - 1.))).w(px(1.)).h(px(6.)).bg(t.dim));
        // Centred on the tick, except at the ends, where it stays inside.
        let (wide, left) = (80., x * w);
        let label = div().absolute().top(px(17.)).w(px(wide)).flex().whitespace_nowrap().child(label);
        row = row.child(match x {
            x if x < 0.02 => label.left(px(left)),
            x if x > 0.98 => label.left(px(left - wide)).justify_end(),
            _ => label.left(px(left - wide / 2.)).justify_center(),
        });
    }
    if v.shows(d.t) {
        let accent = t.accent;
        row = row.child(
            div()
                .absolute()
                .top_0()
                .left(px(v.x(d.t) * w - 7.))
                .size(px(14.))
                .rounded_t(px(2.))
                .rounded_b(px(7.))
                .bg(if dragging { t.accent } else { t.fg })
                .group_hover("annot-ruler", move |s| s.bg(accent)),
        );
    }
    if let Some(h) = d.hover.filter(|h| v.shows(*h)) {
        let wide = 70.;
        row = row.child(
            div().absolute().top(px(4.)).left(px(v.x(h).clamp(0.04, 0.96) * w - wide / 2.)).w(px(wide)).flex().justify_center().child(
                div().px(px(6.)).py(px(4.)).rounded(px(4.)).border_1().border_color(t.line).bg(t.raised).text_color(t.fg).child(clock_tenths(h)),
            ),
        );
    }
    row
}

fn overview(a: &AnnotateView, clip: &Clip, notes: &[Note], t: &Theme, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let d = &a.deck;
    let v = d.view;
    let w = a.overview.get().map_or(600., |b| f32::from(b.size.width));
    let x = |at: f64| (at / v.dur) as f32 * w;
    let (l, r) = (x(v.a), x(v.end()));
    // A tooltip would cover the strip while the playhead moves along it.
    let dragging = d.dragging().is_some();
    let edge = |left: bool, cx: &mut Context<AnnotateView>| {
        let id = if left { "annot-edge-left" } else { "annot-edge-right" };
        div()
            .id(id)
            .node(Role::Splitter, id, if left { "Start of the view" } else { "End of the view" })
            .absolute()
            .top(px(-15.))
            .left(px(if left { l - 16. } else { r }))
            .w(px(16.))
            .h(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_ew_resize()
            .when(!dragging, |d| d.tooltip(tip("Drag to zoom")))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    v.grab(Grab::Edge { left, from: v.deck.view }, ev.position, w, cx);
                }),
            )
            .child(div().size(px(10.)).rounded(px(3.)).bg(t.fg).border_1().border_color(t.panel))
    };
    let edges = (!v.fits()).then(|| [edge(true, cx), edge(false, cx)]);
    div()
        .id("annot-overview")
        .node(Role::Slider, "annot-overview", "Whole clip")
        .relative()
        .flex_none()
        .w_full()
        .h(px(32.))
        .mt(px(16.))
        .rounded(px(6.))
        .bg(t.panel)
        .when(!dragging, |d| d.tooltip(tip("Drag to scrub the whole clip")))
        .on_mouse_down(MouseButton::Left, cx.listener(|v, ev: &MouseDownEvent, w, cx| v.grab(Grab::Strip, ev.position, w, cx)))
        .on_scroll_wheel(cx.listener(|v, ev: &ScrollWheelEvent, _, cx| {
            if v.clip_wheel(ev, true, cx) {
                cx.stop_propagation();
            }
        }))
        .on_pinch(cx.listener(|v, ev: &PinchEvent, _, cx| {
            cx.stop_propagation();
            v.clip_pinch(ev, true, cx);
        }))
        .child(tracked(&a.overview, false, cx))
        .child(bars(loudness(&clip.peaks), (0., v.dur), OVERVIEW_BARS, v.dur, t.dim.opacity(0.6), None).absolute().top(px(4.)).left_0().w_full().h(px(24.)))
        .children(notes.iter().filter_map(|n| n.mark.time()).map(|(from, to)| {
            let wide = (x(to.unwrap_or(from)) - x(from)).max(3.);
            div().absolute().bottom_0().left(px(x(from).min(w - wide))).w(px(wide)).h(px(3.)).bg(t.accent)
        }))
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(l))
                .w(px(r - l))
                .border_1()
                .rounded(px(6.))
                .map(|d| if v.fits() { d.border_color(t.line) } else { d.border_color(t.dim).bg(t.fg.opacity(0.1)) }),
        )
        .child(line(x(d.t), 2., t.fg))
        .child(div().absolute().top(px(-3.)).left(px(x(d.t) - 4.)).size(px(8.)).rounded_full().bg(t.fg))
        .children(edges.into_iter().flatten())
}

// ------------------------------------------------------------------ the transcript

/// Row `i` of the transcript, or what's there instead of one.
fn transcript(a: &AnnotateView, i: usize, t: &Theme, cx: &mut Context<AnnotateView>) -> Option<AnyElement> {
    let say = |text: &'static str| div().text_color(t.dim).child(text);
    let item = a.item(cx)?;
    Some(match item.clip()?.transcript() {
        Transcript::Lines(lines) => {
            let notes = item.notes.clone();
            spoken(a, i, lines.get(i)?, &notes, t, cx).into_any_element()
        }
        Transcript::Writing => div()
            .id("annot-writing")
            .node(Role::Status, "annot-writing", "Writing the transcript")
            .flex()
            .items_center()
            .gap(px(10.))
            .child(crate::icons::spinner("annot-writing-spin", 12., t.dim))
            .child(say("Writing the transcript on this Mac…"))
            .into_any_element(),
        Transcript::NoSpeech => say("No speech in this clip. Your notes still go with it.").into_any_element(),
        Transcript::TooOld => say("Transcripts need macOS 26. Your notes still go with the clip.").into_any_element(),
        Transcript::Failed => div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(say("The transcript couldn't be made. Your notes still go with the clip."))
            .child(small(t, "annot-retry", "Try again").on_click(cx.listener(|v, _, _, cx| v.retry_transcript(cx))).child("Try again"))
            .into_any_element(),
    })
}

/// Whether notes cover `w`: in a range (what `.0` says), or with a moment in it.
fn noted(w: &Word, notes: &[Note]) -> (bool, bool) {
    let ranged = notes.iter().any(|n| matches!(n.mark, Mark::Range { a, b } if w.t1 > a + 0.12 && w.t0 < b - 0.12));
    (ranged, ranged || notes.iter().any(|n| matches!(n.mark, Mark::Moment(m) if m >= w.t0 && m < w.t1)))
}

/// One line of the transcript: when it starts, then its words. A word moves the playhead to it.
fn spoken(a: &AnnotateView, row: usize, words: &[Word], notes: &[Note], t: &Theme, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let start = words.first().map_or(0., |w| w.t0);
    let (mut text, mut at): (String, Vec<Range<usize>>) = (String::new(), vec![]);
    for w in words {
        if !text.is_empty() {
            text.push(' ');
        }
        at.push(text.len()..text.len() + w.text.len());
        text.push_str(&w.text);
    }
    // What's painted behind each word. (Not highlights: those fill the whole line's height.)
    #[derive(Clone, Copy)]
    struct Back {
        color: Option<Hsla>,
        noted: bool,
        /// The next word is in a range too, so the space between them is marked.
        joined: bool,
    }
    let marks: Vec<(bool, bool)> = words.iter().map(|w| noted(w, notes)).collect();
    let backs: Vec<Back> = words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let (ranged, noted) = marks[i];
            let color = if a.deck.t >= w.t0 && a.deck.t < w.t1 {
                Some(t.fg.opacity(0.18))
            } else if a.word == Some((row, i)) {
                Some(t.raised)
            } else if noted {
                Some(t.accent.opacity(0.24))
            } else {
                None
            };
            Back { color, noted, joined: ranged && marks.get(i + 1).is_some_and(|m| m.0) }
        })
        .collect();
    let styled = StyledText::new(text);
    let layout = styled.layout().clone();
    let (under, spans) = (t.accent, at.clone());
    let behind = canvas(
        |_, _, _| {},
        move |area, _, window, _| {
            // A word that starts a wrapped row is found at the end of the row before.
            let place = |r: &Range<usize>| {
                let (s, e) = (layout.position_for_index(r.start)?, layout.position_for_index(r.end)?);
                Some((if s.y < e.y { point(area.left(), e.y) } else { s }, e.x))
            };
            for (i, b) in backs.iter().enumerate().filter(|(_, b)| b.color.is_some() || b.noted) {
                let Some((from, mut to)) = place(&spans[i]) else { continue };
                let next = spans.get(i + 1).filter(|_| b.joined).and_then(place).filter(|(n, _)| n.y == from.y);
                if let Some((n, _)) = next {
                    to = n.x;
                }
                let at = |y: f32, h: f32| Bounds::new(point(from.x, from.y + px(y)), size(to - from.x, px(h)));
                if let Some(c) = b.color {
                    window.paint_quad(fill(at(4., 20.), c).corner_radii(px(if next.is_some() { 0. } else { 3. })));
                }
                if b.noted {
                    window.paint_quad(fill(at(22., 2.), under));
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let view = cx.entity();
    let (seek, hover, starts) = (view.clone(), view, words.iter().map(|w| w.t0).collect::<Vec<_>>());
    let spans = at.clone();
    let text = InteractiveText::new(("annot-words", row), styled)
        .on_click(at, move |i, _, cx| seek.update(cx, |v, cx| v.seek(starts[i], cx)))
        .on_hover(move |ix, _, _, cx| {
            let word = ix.and_then(|ix| spans.iter().position(|r| r.contains(&ix))).map(|i| (row, i));
            hover.update(cx, |v, cx| {
                if v.word != word && (word.is_some() || v.word.is_some_and(|w| w.0 == row)) {
                    v.word = word;
                    cx.notify();
                }
            });
        });
    let fg = t.fg;
    div()
        .flex()
        .flex_none()
        .gap(px(12.))
        .max_w(px(640.))
        .line_height(px(28.))
        .child(
            div()
                .id(("annot-line", row))
                .node(Role::Button, format!("annot-line-{}", row + 1), format!("Go to {}", clock(start)))
                .flex_none()
                .min_w(px(48.))
                .font_family(t.mono_font.clone())
                .text_size(px(12.))
                .text_color(t.dim)
                .cursor_pointer()
                .hover(move |s| s.text_color(fg))
                .on_click(cx.listener(move |v, _, _, cx| v.seek(start, cx)))
                .child(clock(start)),
        )
        .child(div().relative().flex_1().min_w_0().child(behind).child(text))
}

// ------------------------------------------------------------------ recording

/// The recording's own thumbnail.
pub(super) fn live_mini(a: &AnnotateView, color: Hsla) -> Option<Canvas<()>> {
    live(a, color, THUMB_BARS).map(|(c, _)| c)
}

/// The last seconds heard, and the first second shown.
fn live(a: &AnnotateView, color: Hsla, n: usize) -> Option<(Canvas<()>, View)> {
    let rec = &a.recording.as_ref()?.rec;
    let now = rec.levels.len() as f64 / LEVELS_PER_SEC;
    let from = now - LIVE_SECS;
    let skip = (from.max(0.) * LEVELS_PER_SEC) as usize;
    let heard: Vec<f32> = rec.levels[skip..].to_vec();
    let amp = move |a: f64, b: f64| {
        let i = |t: f64| ((t * LEVELS_PER_SEC).max(0.) as usize).saturating_sub(skip).min(heard.len());
        heard[i(a)..i(b).max((i(a) + 1).min(heard.len()))].iter().copied().fold(0., f32::max)
    };
    Some((bars(amp, (from, now), n, now, color, None), View { dur: LIVE_SECS, z: 1., a: from }))
}

pub(super) fn recording(a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>) -> AnyElement {
    let (Some(r), Some((wave, view))) = (&a.recording, live(a, t.err, LIVE_BARS)) else { return div().into_any_element() };
    let marks = match r.marks.len() {
        0 => String::new(),
        1 => " · 1 mark".into(),
        n => format!(" · {n} marks"),
    };
    super::middle(t)
        .child(
            div()
                .id("annot-rec-clock")
                .node(Role::Timer, "annot-rec-clock", "Recording")
                .flex()
                .items_center()
                .gap(px(12.))
                .font_family(t.mono_font.clone())
                .text_size(px(32.))
                .line_height(px(32.))
                .child(div().size(px(12.)).rounded_full().bg(t.err))
                .child(clock(r.rec.secs())),
        )
        .child(
            div()
                .relative()
                .w(relative(0.9))
                .max_w(px(560.))
                .h(px(96.))
                .overflow_hidden()
                .child(wave.size_full())
                .children(r.marks.iter().filter(|m| view.x(**m) >= 0.).map(|m| div().absolute().top_0().bottom_0().left(relative(view.x(*m))).w(px(2.)).bg(t.accent))),
        )
        .child(div().text_color(t.dim).child(format!("{}{marks}", r.rec.mic)))
        .child(
            super::buttons()
                .child(button(t, "annot-rec-discard", "Discard", false).on_click(cx.listener(|v, _, w, cx| v.discard_recording(w, cx))))
                .child(
                    button(t, "annot-rec-mark", "", false)
                        .aria_label("Mark this moment")
                        .child(Icon::Plus.el(14., t.dim))
                        .child("Mark this moment")
                        .child(kbd(t, "N", false))
                        .on_click(cx.listener(|v, _, _, cx| v.mark_recording(cx))),
                )
                .child(button(t, "annot-rec-stop", "Stop", true).child(kbd(t, "Space", true)).on_click(cx.listener(|v, _, w, cx| v.stop_recording(w, cx)))),
        )
        .into_any_element()
}
