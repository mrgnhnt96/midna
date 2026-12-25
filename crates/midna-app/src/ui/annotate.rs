//! The attach sheet (design: design/audio-notes) and the "added, not sent yet" tray under the
//! terminal. State and behavior live in `crate::annotate`; this draws `AnnotateView`, and
//! `clip.rs` draws its audio.
mod clip;

use crate::actions::{glyph_keys, overlay, overlay_context, pick};
use crate::annotate::{self as an, AnnotateView, Kind, Mark, MenuOf, Outbox, Pane};
use crate::icons::Icon;
use crate::theme::{Theme, ThemeMode};
use crate::ui::a11y::Node;
use crate::ui::header::{tip, tip_fixed};
use crate::ui::sidebar::{menu_box, menu_item};
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::wording::os;

const RAIL_W: f32 = 300.;
/// Below this window width (a pop-out) the sheet has less margin and a shorter hint.
const NARROW: f32 = 960.;
/// Below this one, the waveform and the notes tighten.
const TIGHT: f32 = 840.;
/// Below this one, so do the items.
const TIGHTER: f32 = 768.;
/// Below this window height, what's shown scrolls as one.
const SHORT: f32 = 620.;

fn width(window: &Window) -> f32 {
    window.viewport_size().width.into()
}

/// The space around the sheet.
fn scrim_pad(window: &Window) -> f32 {
    if width(window) < NARROW { 12. } else { 36. }
}

fn kbd(t: &Theme, s: impl Into<SharedString>, on_accent: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .font_family(t.mono_font.clone())
        .text_size(px(11.))
        .text_color(if on_accent { t.accent_fg } else { t.dim })
        .child(s.into())
}

fn button(t: &Theme, id: &'static str, label: &str, primary: bool) -> Stateful<Div> {
    let raised = t.raised;
    let d = div()
        .id(id)
        .node(Role::Button, id, label.to_string())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(34.))
        .px(px(14.))
        .rounded(px(8.))
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.to_string());
    if primary {
        d.bg(t.accent).text_color(t.accent_fg).font_weight(FontWeight::BOLD).hover(|s| s.opacity(0.92))
    } else {
        d.border_1().border_color(t.line).hover(move |s| s.bg(raised))
    }
}

/// A small, quiet button. The caller fills it in.
fn small(t: &Theme, id: &'static str, label: &str) -> Stateful<Div> {
    let (raised, fg) = (t.raised, t.fg);
    div()
        .id(id)
        .node(Role::Button, id, label.to_string())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .min_h(px(30.))
        .px(px(10.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .text_size(px(12.))
        .text_color(t.dim)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(raised).text_color(fg))
}

/// −, how far in it is (a click fits it), and +. `ends` is whether it's all the way out and all
/// the way in; `on` gets -1, 0 (fit) or 1.
fn zoom_bar(t: &Theme, label: String, ends: (bool, bool), fit: &'static str, cx: &mut Context<AnnotateView>, on: impl Fn(&mut AnnotateView, i8, &mut Context<AnnotateView>) + Copy + 'static) -> Div {
    let part = |id: &'static str, name: &'static str, keys: &'static str, way: i8, off: bool, cx: &mut Context<AnnotateView>| {
        let (raised, fg) = (t.raised, t.fg);
        div()
            .id(id)
            .node(Role::Button, id, name)
            .flex()
            .items_center()
            .justify_center()
            .h(px(28.))
            .min_w(px(30.))
            .px(px(8.))
            .cursor_pointer()
            .when(off, |d| d.opacity(0.5).cursor_default())
            .when(!off, |d| d.hover(move |s| s.bg(raised).text_color(fg)))
            .tooltip(tip_fixed(name, keys))
            .on_click(cx.listener(move |v, _, _, cx| on(v, way, cx)))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.bg)
        .text_color(t.dim)
        .child(part("annot-zoom-out", "Zoom out", pick("⌘−", "Ctrl+−"), -1, ends.0, cx).rounded_l(px(7.)).child("−"))
        .child(part("annot-zoom-fit", fit, pick("⌘0", "Ctrl+0"), 0, false, cx).min_w(px(64.)).border_l_1().border_r_1().border_color(t.line).font_family(t.mono_font.clone()).text_size(px(12.)).text_color(t.fg).child(label))
        .child(part("annot-zoom-in", "Zoom in", pick("⌘+", "Ctrl++"), 1, ends.1, cx).rounded_r(px(7.)).child("+"))
}

/// Note badge: its number, or `1–3` on a pin for several.
fn badge(t: &Theme, n: impl ToString, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.accent)
        .text_color(t.accent_fg)
        .text_size(px(if size > 23. { 13. } else { 12. }))
        .font_weight(FontWeight::BOLD)
        .child(n.to_string())
}

/// An area note's badge in the notes rail: a dashed square, drawn like the box on the image.
fn area_badge(t: &Theme, n: usize, size: f32) -> Div {
    badge(t, n, size).rounded(px(4.)).border_2().border_dashed().border_color(t.accent).bg(t.accent.opacity(0.18)).text_color(t.accent)
}

impl Render for AnnotateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.clip_frame(window, cx);
        self.keep_in_view(f32::from(window.viewport_size().height) < SHORT, cx);
        let t = crate::theme::of(window, cx).clone();
        sheet(self, &t, window, cx)
    }
}

fn sheet(a: &AnnotateView, t: &Theme, window: &mut Window, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let scrim = if t.mode == ThemeMode::Dark { hsla(228. / 360., 0.33, 0.03, 0.62) } else { hsla(228. / 360., 0.23, 0.15, 0.32) };
    let d = a.draft(cx);
    let (any, attached) = (d.is_some_and(|d| !d.items.is_empty()), d.is_some_and(|d| d.attached));
    let recording = a.recording.is_some();
    let showing = any && !recording && a.pane == Pane::Items;
    let attach_key = crate::actions::label(cx, "keys.approve");

    let hint = div().flex().items_center().min_h(px(17.)).text_size(px(12.)).text_color(t.dim);
    let hint = match &a.said {
        Some(said) => hint.child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(said.clone())).child(
            div()
                .id("annot-undo")
                .node(Role::Button, "annot-undo", "Undo")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(px(24.))
                .my(px(-4.))
                .px(px(4.))
                .text_color(t.fg)
                .underline()
                .cursor_pointer()
                .on_click(cx.listener(|v, _, w, cx| {
                    v.undo(false, w, cx);
                }))
                .child("Undo")
                .child(kbd(t, glyph_keys("⌘Z"), false)),
        ),
        None if !showing => hint,
        None if a.clip(cx).is_none() => hint.child("Click to pin a note, drag to mark an area."),
        None if width(window) < NARROW => hint.child("Click: note · Drag: range · Ruler or strip: scrub"),
        None => hint.child("Click to pin a note, drag to mark a range. Drag the ruler or the strip below it to scrub."),
    };
    let header = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .h(px(64.))
        .pl(px(22.))
        .pr(px(16.))
        .border_b_1()
        .border_color(t.line)
        .child(div().flex().flex_col().flex_1().min_w_0().child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).child(an::ADD)).child(hint))
        .map(|h| {
            // Attached already, so every change is in: all there is to do is leave.
            if attached {
                return h.child(button(t, "annot-close", "Done", true).child(kbd(t, "esc", true)).on_click(cx.listener(|v, _, w, cx| v.close(w, cx))));
            }
            h.child(button(t, "annot-close", "Close", false).child(kbd(t, "esc", false)).on_click(cx.listener(|v, _, w, cx| v.close(w, cx)))).child(
                button(t, "annot-attach", "Add to chat", true)
                    .when(!showing, |d| d.opacity(0.5).cursor_default())
                    .child(kbd(t, attach_key, true))
                    .on_click(cx.listener(|v, _, w, cx| v.attach(w, cx))),
            )
        });

    let middle = match &a.pane {
        _ if recording => clip::recording(a, t, cx),
        Pane::NoMic => no_mic(t, cx),
        Pane::Unreadable(name) => unreadable(name, t, cx),
        Pane::Items if !any => empty(a, t, cx),
        Pane::Items => match a.clip(cx).cloned() {
            Some(c) => clip::stage(a, &c, t, window, cx),
            None => stage(a, t, cx),
        },
    };
    let body = div()
        .flex()
        .flex_1()
        .min_h_0()
        .when(any || recording, |d| d.child(strip(a, t, width(window) < TIGHTER, cx)))
        .child(middle)
        .when(showing, |d| d.child(rail(a, t, window, cx)));

    let dialog = div()
        .id("annotate")
        .key_context(overlay_context(crate::actions::Kind::Modal, overlay::ANNOTATE))
        .track_focus(&a.focus)
        .capture_key_down(cx.listener(AnnotateView::capture_key))
        .on_key_down(cx.listener(AnnotateView::on_key))
        .on_action(cx.listener(|v, _: &crate::actions::Dismiss, w, cx| v.escape(w, cx)))
        .on_action(cx.listener(|v, _: &an::RemoveImage, w, cx| {
            if v.draft(cx).is_some_and(|d| !d.items.is_empty()) {
                v.remove_item(v.cur, w, cx);
            } else {
                v.close(w, cx);
            }
        }))
        .on_action(cx.listener(|v, _: &an::AttachImages, w, cx| v.attach(w, cx)))
        .on_drop(cx.listener(|v, paths: &ExternalPaths, w, cx| v.add(paths.paths().iter().cloned().map(an::Source::Path).collect(), w, cx)))
        // A click anywhere but a note card (they stop the event) finishes the note being edited.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|v, _, w, cx| {
                cx.stop_propagation();
                v.commit(w, cx);
            }),
        )
        .size_full()
        .max_w(px(1240.))
        .flex()
        .flex_col()
        .rounded(px(14.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .overflow_hidden()
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(80.), spread_radius: px(0.), inset: false }])
        .child(header)
        .child(body);

    div()
        .id("annotate-scrim")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .justify_center()
        .p(px(scrim_pad(window)))
        .bg(scrim)
        // the terminal under it isn't hovered, so a file dragged over the sheet stays here
        .occlude()
        .on_mouse_down(MouseButton::Left, cx.listener(|v, _, w, cx| v.close(w, cx)))
        .child(dialog)
        .children(menu(a, t, cx))
}

/// The middle of the sheet when it isn't an image or a clip: a few centred lines.
fn middle(t: &Theme) -> Div {
    div().flex().flex_col().flex_1().min_w_0().items_center().justify_center().gap(px(16.)).p(px(24.)).text_center().bg(t.term)
}

fn buttons() -> Div {
    div().flex().flex_wrap().justify_center().gap(px(10.))
}

fn big(text: impl Into<SharedString>) -> Div {
    div().text_size(px(20.)).line_height(px(26.)).font_weight(FontWeight::BOLD).child(text.into())
}

/// Paste, choose or record: every way in but dropping.
fn ways_in(t: &Theme, cx: &mut Context<AnnotateView>) -> Div {
    buttons()
        .child(button(t, "annot-paste", "Paste", false).child(kbd(t, glyph_keys("⌘V"), false)).on_click(cx.listener(|v, _, w, cx| v.paste(w, cx))))
        .child(button(t, "annot-choose", "Choose file…", false).on_click(cx.listener(|v, _, w, cx| v.pick_files(w, cx))))
        .when(crate::audio::AVAILABLE, |d| {
            d.child(
                button(t, "annot-record", "", false)
                    .aria_label("Record")
                    .child(Icon::Mic.el(16., t.err))
                    .child("Record")
                    .child(kbd(t, glyph_keys("⇧⌘R"), false))
                    .on_click(cx.listener(|v, _, w, cx| v.record(w, cx))),
            )
        })
}

fn empty(a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>) -> AnyElement {
    middle(t)
        .child((if crate::audio::AVAILABLE { Icon::Audio } else { Icon::Image }).el(56., t.accent))
        .child(big(if a.loading > 0 { "Reading…".to_string() } else { format!("Paste, choose or drop an {}", an::TAKES) }))
        .child(ways_in(t, cx))
        .into_any_element()
}

fn unreadable(name: &str, t: &Theme, cx: &mut Context<AnnotateView>) -> AnyElement {
    middle(t)
        .child(big(format!("{name} can't be opened")))
        .child(div().text_color(t.dim).child(format!("It isn't an {} format that {} can read.", an::TAKES, os("macOS", "Midna"))))
        .child(ways_in(t, cx))
        .into_any_element()
}

const PANE_MIC: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

fn no_mic(t: &Theme, cx: &mut Context<AnnotateView>) -> AnyElement {
    middle(t)
        .child(Icon::Mic.el(56., t.accent))
        .child(big("Midna can't use the microphone"))
        .child(div().text_color(t.dim).child("Turn it on in System Settings › Privacy & Security › Microphone, then record again."))
        .child(
            buttons()
                .child(button(t, "annot-mic-settings", "Open System Settings", false).on_click(|_, _, cx| cx.open_url(PANE_MIC)))
                .child(button(t, "annot-mic-back", "Back", false).on_click(cx.listener(|v, _, _, cx| {
                    v.pane = Pane::Items;
                    cx.notify();
                }))),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ left: the items

/// An item's picture: the image, or the clip's waveform in `wave`.
fn picture(kind: &Kind, wave: Hsla, pad: (f32, f32)) -> AnyElement {
    match kind {
        Kind::Image { image, .. } => img(image.clone()).size_full().object_fit(ObjectFit::Cover).into_any_element(),
        Kind::Clip(c) => div().size_full().px(px(pad.0)).py(px(pad.1)).child(clip::mini(c, wave)).into_any_element(),
    }
}

fn strip(a: &AnnotateView, t: &Theme, tight: bool, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let items = a.draft(cx).map(|d| d.items.clone()).unwrap_or_default();
    let recording = a.recording.is_some();
    let (strip_w, thumb_w, thumb_h, side) = if tight { (84., 62., 44., 10.) } else { (128., 104., 65., 12.) };
    let frame = |on: bool| div().w(px(thumb_w)).h(px(thumb_h)).rounded(px(6.)).overflow_hidden().bg(t.term).border_2().border_color(if on { t.accent } else { t.line });
    let name = |on: bool, s: String| div().w_full().text_center().text_size(px(11.)).text_color(if on { t.fg } else { t.dim }).overflow_hidden().text_ellipsis().whitespace_nowrap().child(s);
    let mut col = div().id("annot-strip").flex().flex_col().flex_none().w(px(strip_w)).h_full().gap(px(12.)).px(px(side)).py(px(16.)).border_r_1().border_color(t.line).overflow_y_scroll();
    for (i, s) in items.iter().enumerate() {
        let on = i == a.cur && !recording;
        let count = s.notes.len();
        col = col.child(
            div()
                .id(("annot-thumb", i))
                .node(Role::Button, format!("annot-thumb-{}", i + 1), s.name.clone())
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(thumb_w))
                .gap(px(4.))
                .group("annot-thumb")
                .when(recording, |d| d.opacity(0.5))
                .when(!recording, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |v, _, w, cx| v.select_item(i, w, cx))).on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, ev: &MouseDownEvent, w, cx| v.open_menu(MenuOf::Item(i), ev.position, w, cx)),
                    )
                })
                .child(frame(on).child(picture(&s.kind, if on { t.accent } else { t.dim }, (8., 12.))))
                .child(name(on, s.name.clone()))
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-4.))
                            .min_w(px(20.))
                            .h(px(20.))
                            .px(px(4.))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::BOLD)
                            .map(|d| if on { d.bg(t.accent).text_color(t.accent_fg) } else { d.bg(t.raised).border_1().border_color(t.line) })
                            .child(count.to_string()),
                    )
                })
                // Always in the tree, shown on hover by style: an on_hover flag drops to false
                // as the mouse moves with the button down, so the ✕ vanished mid-click.
                .when(!recording, |d| {
                    d.child(
                        div()
                            .id(("annot-thumb-remove", i))
                            .node(Role::Button, format!("annot-thumb-remove-{}", i + 1), format!("Remove {}", s.name))
                            .when(!on, |d| d.opacity(0.).group_hover("annot-thumb", |s| s.opacity(1.)))
                            .absolute()
                            .top(px(-8.))
                            .left(px(-8.))
                            .size(px(24.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(t.raised)
                            .border_1()
                            .border_color(t.line)
                            .cursor_pointer()
                            .tooltip(tip(format!("Remove {}", s.name)))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                v.remove_item(i, w, cx);
                            }))
                            .child(Icon::Cross.el(11., t.fg)),
                    )
                }),
        );
    }
    if recording {
        return col.child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(thumb_w))
                .gap(px(4.))
                .child(frame(true).child(div().size_full().px(px(8.)).py(px(12.)).children(clip::live_mini(a, t.err).map(|c| c.size_full()))))
                .child(name(true, "Recording…".into())),
        );
    }
    let add = |id: &'static str, label: &'static str| {
        let (raised, fg) = (t.raised, t.fg);
        div()
            .id(id)
            .node(Role::Button, id, label)
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(thumb_w))
            .h(px(56.))
            .rounded(px(6.))
            .border_1()
            .border_dashed()
            .border_color(t.line)
            .text_size(px(11.))
            .text_color(t.dim)
            .cursor_pointer()
            .hover(move |s| s.bg(raised).text_color(fg))
    };
    col.child(
        add("annot-add", "Add file")
            .tooltip(tip("Choose a file, or paste or drop one here"))
            .on_click(cx.listener(|v, _, w, cx| v.pick_files(w, cx)))
            .child(Icon::Plus.el(16., t.dim))
            .child(if a.loading > 0 { "Reading…" } else { "Add file…" }),
    )
    .when(crate::audio::AVAILABLE, |d| {
        d.child(
            add("annot-strip-record", "Record")
                .on_click(cx.listener(|v, _, w, cx| v.record(w, cx)))
                .child(Icon::Mic.el(16., t.err))
                .child("Record"),
        )
    })
}

// ------------------------------------------------------------------ middle: the image

fn stage(a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>) -> AnyElement {
    let Some((shot, Kind::Image { image: picture, w, h })) = a.item(cx).map(|s| (s.clone(), s.kind.clone())) else {
        return div().flex_1().into_any_element();
    };
    let scale = a.current_scale(cx);
    let (dw, dh) = ((w as f32 * scale).max(1.), (h as f32 * scale).max(1.));

    let zoom_label = match a.zoom {
        None => "Fit".to_string(),
        Some(z) => format!("{:.0}%", z * 100.),
    };
    let toolbar = div().flex().flex_none().items_center().child(div().flex_1()).child(zoom_bar(t, zoom_label, (false, false), "Fit the image", cx, |v, way, cx| {
        let by = match way {
            0 => None,
            w if w > 0 => Some(1.25),
            _ => Some(0.8),
        };
        v.zoom(by, cx)
    }));

    // ---- the image with its marks
    let mut marks: Vec<AnyElement> = vec![];
    for (i, n) in shot.notes.iter().enumerate() {
        let selected = a.sel == Some(i) || a.editing == Some(i);
        if let Mark::Area { x0, y0, x1, y1 } = n.mark {
            marks.push(
                div()
                    .absolute()
                    .left(px(x0 * dw))
                    .top(px(y0 * dh))
                    .w(px((x1 - x0) * dw))
                    .h(px((y1 - y0) * dh))
                    .border_2()
                    .border_dashed()
                    .border_color(t.accent)
                    .rounded(px(3.))
                    .bg(t.accent.opacity(if selected { 0.22 } else { 0.12 }))
                    .into_any_element(),
            );
        }
        let (x, y) = n.mark.anchor();
        let size = if selected { 28. } else { 24. };
        marks.push(
            div()
                .id(("annot-pin", i))
                .absolute()
                .left(px(x * dw - size / 2.))
                .top(px(y * dh - size / 2.))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                        // ⌥ pans, from the viewport.
                        if !ev.modifiers.alt {
                            cx.stop_propagation();
                            v.edit(i, w, cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        v.open_menu(MenuOf::Note(i), ev.position, w, cx);
                    }),
                )
                .child(badge(t, i + 1, size).border_2().border_color(if selected { t.accent_fg } else { white() }).shadow(vec![drop()]))
                .into_any_element(),
        );
    }
    if a.drag_is_area()
        && let Some((p, q)) = a.drag
        && let Mark::Area { x0, y0, x1, y1 } = Mark::area(p, q)
    {
        marks.push(div().absolute().left(px(x0 * dw)).top(px(y0 * dh)).w(px((x1 - x0) * dw)).h(px((y1 - y0) * dh)).border_2().border_dashed().border_color(t.accent).bg(t.accent.opacity(0.12)).into_any_element());
    }
    let stage_cell = a.stage.clone();
    let panning = a.pan.is_some();
    let entity = cx.entity();
    let image = div()
        .id("annot-image")
        .relative()
        .flex_none()
        .w(px(dw))
        .h(px(dh))
        .map(|d| if panning { d.cursor_grabbing() } else { d.cursor_crosshair() })
        .shadow(vec![ring(t.line, 1.)])
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|v, ev: &MouseDownEvent, w, cx| {
                // ⌥-drag pans, from the viewport.
                if !ev.modifiers.alt {
                    v.pointer_down(ev.position, w, cx);
                }
            }),
        )
        .child(img(picture).size_full())
        .child(
            canvas(
                move |b, _, _| stage_cell.set(Some(b)),
                move |_, _, window, _| {
                    // A drag follows moves and releases anywhere in the window, so letting go
                    // past the image's edge still ends the box (clamped to the edge). Listened
                    // for on every frame, not just once a drag has painted: a click released
                    // before the next frame (a big image draws slowly) was lost otherwise.
                    // Without a drag, `pointer_move` and `pointer_up` do nothing.
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && ev.pressed_button == Some(MouseButton::Left) {
                            e.update(cx, |v, cx| v.pointer_move(ev.position, cx));
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                            e.update(cx, |v, cx| v.pointer_up(ev.position, w, cx));
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .children(marks);

    // The viewport clips the image and places it itself (`image_origin`), so panning and
    // zooming about the pointer match what's on screen; its size drives the fit. A wheel or
    // two-finger scroll pans both ways, ⌘-scroll or a pinch zooms about the pointer, and
    // ⌥-drag or a middle-drag pans.
    let vp_cell = a.viewport.clone();
    let entity = cx.entity();
    let origin = a.image_origin(cx);
    let viewport = div()
        .id("annot-viewport")
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .when(panning, |d| d.cursor_grabbing())
        .on_scroll_wheel(cx.listener(|v, ev: &ScrollWheelEvent, _, cx| {
            cx.stop_propagation();
            v.wheel(ev, cx);
        }))
        .on_pinch(cx.listener(|v, ev: &PinchEvent, _, cx| {
            cx.stop_propagation();
            v.pinch(ev, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|v, ev: &MouseDownEvent, w, cx| {
                if ev.modifiers.alt {
                    cx.stop_propagation();
                    v.pan_start(ev.position, w, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|v, ev: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                v.pan_start(ev.position, w, cx);
            }),
        )
        .child(
            canvas(
                move |b, window, _| {
                    if vp_cell.get() != Some(b) {
                        vp_cell.set(Some(b));
                        window.refresh();
                    }
                },
                move |_, _, window, _| {
                    // Like a drag, a pan follows the pointer anywhere in the window, and is
                    // listened for on every frame (`pan_move` / `pan_end` do nothing without one).
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |v, cx| v.pan_move(ev.position, cx));
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && matches!(ev.button, MouseButton::Left | MouseButton::Middle) {
                            e.update(cx, |v, cx| v.pan_end(cx));
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(div().absolute().left(origin.x).top(origin.y).child(image));

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(12.))
        .pt(px(14.))
        .px(px(18.))
        .pb(px(12.))
        .bg(t.term)
        .child(toolbar)
        .child(viewport)
        .into_any_element()
}

fn ring(c: Hsla, spread: f32) -> BoxShadow {
    BoxShadow { color: c, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false }
}

fn drop() -> BoxShadow {
    BoxShadow { color: hsla(0., 0., 0., 0.35), offset: point(px(0.), px(2.)), blur_radius: px(6.), spread_radius: px(0.), inset: false }
}

// ------------------------------------------------------------------ right: notes

fn rail(a: &AnnotateView, t: &Theme, window: &Window, cx: &mut Context<AnnotateView>) -> impl IntoElement + use<> {
    let Some(item) = a.item(cx).cloned() else {
        return div().into_any_element();
    };
    let (tight, on_clip) = (width(window) < TIGHT, item.clip().is_some());
    let mut list = div().id("annot-notes").flex().flex_col().flex_1().min_h_0().gap(px(6.)).px(px(if tight { 6. } else { 12. })).overflow_y_scroll().track_scroll(&a.notes_scroll);
    if item.notes.is_empty() {
        let how = if on_clip { "Click the waveform to pin a note, or drag to mark a range." } else { "Click the image to pin a note, or drag to mark an area." };
        list = list.child(div().px(px(6.)).py(px(4.)).text_color(t.dim).child(how));
    }
    for (i, n) in item.notes.iter().enumerate() {
        let editing = a.editing == Some(i);
        let selected = editing || a.sel == Some(i);
        let (raised, fg, bg) = (t.raised, t.fg, t.bg);
        let text = div().id(("annot-note-text", i)).min_h(px(24.)).cursor_text();
        let text = if editing {
            // A click in the field is the field's own.
            text.on_click(|_, _, cx| cx.stop_propagation()).child(a.field.clone())
        } else {
            let text = text.node(Role::Button, format!("annot-note-text-{}", i + 1), format!("Edit note {}: {}", i + 1, n.text)).on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                v.edit(i, w, cx);
            }));
            if n.text.trim().is_empty() {
                text.text_color(t.dim).child("No note yet")
            } else {
                // Wrapped as the field wraps it, so the words stay put when the field leaves.
                text.child(crate::ui::text_input::wrap_text(n.text.clone()))
            }
        };
        let play = on_clip.then(|| {
            div().flex().child(
                div()
                    .id(("annot-note-play", i))
                    .node(Role::Button, format!("annot-note-play-{}", i + 1), format!("Play {}", clip::at(&n.mark)))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_h(px(24.))
                    .mt(px(4.))
                    .ml(px(-4.))
                    .px(px(4.))
                    .rounded(px(4.))
                    .font_family(t.mono_font.clone())
                    .text_size(px(12.))
                    .text_color(t.dim)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg).bg(bg))
                    .tooltip(tip("Play this part"))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.play_part(i, w, cx);
                    }))
                    .child(Icon::PlayFill.el(10., t.dim))
                    .child(clip::at(&n.mark)),
            )
        });
        let num = if matches!(n.mark, Mark::Area { .. } | Mark::Range { .. }) { area_badge(t, i + 1, 20.) } else { badge(t, i + 1, 20.) };
        list = list.child(
            div()
                .id(("annot-note", i))
                .node(Role::ListItem, format!("annot-note-{}", i + 1), format!("Note {}", i + 1))
                .flex()
                .flex_none()
                .gap(px(if tight { 8. } else { 10. }))
                .px(px(if tight { 6. } else { 10. }))
                .py(px(if tight { 8. } else { 10. }))
                .rounded(px(8.))
                .map(|d| if selected { d.bg(t.raised).border_1().border_color(t.accent) } else { d.border_1().border_color(transparent_black()).hover(move |s| s.bg(raised)) })
                // Not the sheet's click-away: `pick` finishes the other note and keeps the numbering.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        v.open_menu(MenuOf::Note(i), ev.position, w, cx);
                    }),
                )
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.pick(i, w, cx);
                }))
                .group("annot-note")
                .child(num)
                .child(div().flex().flex_col().flex_1().min_w_0().child(text).children(play))
                // Always in the tree, shown on hover by style, like the thumbnails' ✕.
                .child(
                    div()
                        .id(("annot-note-trash", i))
                        .node(Role::Button, format!("annot-note-trash-{}", i + 1), format!("Remove note {}", i + 1))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .when(!selected, |d| d.opacity(0.).group_hover("annot-note", |s| s.opacity(1.)))
                        .cursor_pointer()
                        .tooltip(tip_fixed("Remove note", glyph_keys("⌫")))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            cx.stop_propagation();
                            v.remove_note(i, w, cx);
                        }))
                        .child(Icon::Trash.el(14., t.dim)),
                ),
        );
    }

    let d = a.draft(cx).cloned().unwrap_or_default();
    let open = a.show_text;
    let preview = open.then(|| {
        div()
            .id("annot-sends-text")
            .max_h(px(220.))
            .overflow_y_scroll()
            .px(px(12.))
            .pb(px(12.))
            .font_family(t.mono_font.clone())
            .text_size(px(11.))
            .line_height(px(17.))
            .text_color(t.dim)
            .child(d.preview())
    });
    let sends = div()
        .flex()
        .flex_col()
        .flex_none()
        .m(px(if tight { 8. } else { 12. }))
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.bg)
        .child(
            div()
                .id("annot-sends")
                .node(Role::Button, "annot-sends", "Sends as")
                .aria_expanded(open)
                .flex()
                .items_start()
                .gap(px(6.))
                .px(px(12.))
                .py(px(10.))
                .text_size(px(12.))
                .text_color(t.dim)
                .cursor_pointer()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.show_text = !v.show_text;
                    cx.notify();
                }))
                .child(div().flex_none().child(if open { "▾" } else { "▸" }))
                .child(div().flex_1().min_w_0().child(format!("Sends as · {}", d.counts().join(", ")))),
        )
        .children(preview);

    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(if tight { 200. } else { RAIL_W }))
        .h_full()
        .border_l_1()
        .border_color(t.line)
        .child(div().px(px(18.)).pt(px(14.)).pb(px(8.)).child(crate::ui::caps_label(t, "Notes")))
        .child(list)
        .child(sends)
        .into_any_element()
}

// ------------------------------------------------------------------ the right-click menus

type Run = Box<dyn Fn(&mut AnnotateView, &mut Window, &mut Context<AnnotateView>)>;

fn menu(a: &AnnotateView, t: &Theme, cx: &mut Context<AnnotateView>) -> Option<AnyElement> {
    let (of, at) = a.menu?;
    // Label, keys, whether it can be chosen, and what it does. None is a line between them.
    let item = |label: String, keys: &'static str, on: bool, run: Run| Some((label, keys, on, run));
    let items = match of {
        MenuOf::Wave(s) => {
            let v = a.deck.view;
            let time = an::clip::clock_tenths(s);
            vec![
                item(format!("Play from {time}"), "", true, Box::new(move |v, _, cx| v.play_from(s, cx))),
                item(format!("Add note at {time}"), "", true, Box::new(move |v, w, cx| v.note_at(s, None, w, cx))),
                None,
                item("Zoom in".into(), "⌘+", !v.closest(), Box::new(move |v, _, cx| v.zoom_clip(Some(an::clip::ZOOM_STEP), Some(s), cx))),
                item("Zoom out".into(), "⌘−", !v.fits(), Box::new(move |v, _, cx| v.zoom_clip(Some(1. / an::clip::ZOOM_STEP), Some(s), cx))),
                item("Fit the whole clip".into(), "⌘0", !v.fits(), Box::new(|v, _, cx| v.zoom_clip(None, None, cx))),
            ]
        }
        MenuOf::Note(i) if a.clip(cx).is_some() => vec![
            item("Play this part".into(), "", true, Box::new(move |v, w, cx| v.play_part(i, w, cx))),
            item("Zoom to this part".into(), "Z", true, Box::new(move |v, _, cx| v.zoom_to_note(Some(i), cx))),
            None,
            item("Set start to playhead".into(), "I", true, Box::new(|v, w, cx| v.set_edge(true, w, cx))),
            item("Set end to playhead".into(), "O", true, Box::new(|v, w, cx| v.set_edge(false, w, cx))),
            None,
            item("Remove note".into(), "⌫", true, Box::new(move |v, w, cx| v.remove_note(i, w, cx))),
        ],
        MenuOf::Note(i) => vec![
            item("Edit note".into(), "↩", true, Box::new(move |v, w, cx| v.edit(i, w, cx))),
            item("Remove note".into(), "⌫", true, Box::new(move |v, w, cx| v.remove_note(i, w, cx))),
        ],
        MenuOf::Item(i) => vec![
            item("Open".into(), "", i != a.cur, Box::new(move |v, w, cx| v.select_item(i, w, cx))),
            item("Remove from the sheet".into(), "", true, Box::new(move |v, w, cx| v.remove_item(i, w, cx))),
        ],
    };
    let mut list = menu_box(t).id("annot-menu").occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    for (n, it) in items.into_iter().enumerate() {
        let Some((label, keys, on, run)) = it else {
            list = list.child(div().h(px(1.)).my(px(4.)).bg(t.line));
            continue;
        };
        let view = cx.entity();
        let row = menu_item(t, &format!("annot-menu-{n}"), &label, &glyph_keys(keys), move |_, w, cx| {
            if on {
                view.update(cx, |v, cx| {
                    v.menu = None;
                    run(v, w, cx);
                    cx.notify();
                });
            }
        });
        list = list.child(row.when(!on, |d| d.opacity(0.5).cursor_default()));
    }
    let away = |v: &mut AnnotateView, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<AnnotateView>| {
        cx.stop_propagation();
        v.menu = None;
        cx.notify();
    };
    // A press anywhere else only puts the menu away.
    let under = div().id("annot-menu-away").absolute().top_0().left_0().size_full().occlude().on_mouse_down(MouseButton::Left, cx.listener(away)).on_mouse_down(MouseButton::Right, cx.listener(away));
    let list = deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(list)).with_priority(1);
    Some(under.child(list).into_any_element())
}

// ------------------------------------------------------------------ the tray

/// Under a terminal pane while its terminal has an attachment waiting for ↩. Edit reopens the
/// window's sheet for it; `done` runs after Remove (refocus the terminal).
pub fn tray<V: 'static>(
    id: &str,
    t: &Theme,
    cx: &mut Context<V>,
    edit: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    done: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Option<AnyElement> {
    let out = cx.try_global::<Outbox>()?.0.get(id)?.clone();
    let held = an::is_held(id, cx);
    let when = match (out.writing, held) {
        (true, true) => "Sends as soon as the transcript is ready.",
        (true, false) => os("Still writing the transcript. ↩ sends as soon as it's ready.", "Still writing the transcript. Enter sends as soon as it's ready."),
        _ => os("Goes in with your next ↩. Nothing has been typed into the terminal yet.", "Goes in with your next Enter. Nothing has been typed into the terminal yet."),
    };
    let mut thumbs = div().flex().flex_none().gap(px(6.));
    for (i, kind) in out.thumbs.iter().take(4).enumerate() {
        thumbs = thumbs.child(div().id(("tray-thumb", i)).w(px(64.)).h(px(40.)).rounded(px(4.)).overflow_hidden().border_1().border_color(t.line).bg(t.term).child(picture(kind, t.accent, (5., 8.))));
    }
    let (eid, rid) = (id.to_string(), id.to_string());
    Some(
        div()
            .id(SharedString::from(format!("tray-{id}")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .mx(px(14.))
            .mb(px(14.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(t.panel)
            .border_1()
            .border_color(t.accent)
            .child(thumbs)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::BOLD).child(out.title))
                    .child(div().text_size(px(12.)).text_color(t.dim).child(when)),
            )
            .child(
                div()
                    .id("tray-edit")
                    .node(Role::Button, "tray-edit", "Edit")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.raised)
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, w, cx| edit(v, eid.clone(), w, cx)))
                    .child("Edit")
                    .child(kbd(t, os("⌘E", "Ctrl+Shift+E"), false)),
            )
            .child(
                div()
                    .id("tray-remove")
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_color(t.dim)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.fg))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        an::remove(&rid, cx);
                        done(v, w, cx);
                    }))
                    .child("Remove"),
            )
            .into_any_element(),
    )
}
