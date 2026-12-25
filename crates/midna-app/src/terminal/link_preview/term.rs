//! A terminal id's card (board `design/terminal-links`, concept A): the link card for another
//! terminal's id, open or closed, and for this terminal's own id. An open terminal's comes from
//! `session.get`, a closed one's from its project's Summary record (`summary.get`).
//!
//! A closed terminal's card opens it again (`summary.resume`) or shows its record in the
//! Summary; an open one's goes to it. A plain click on a closed id, or on this terminal's own,
//! holds the card (`TerminalView::preview_pin`); ⌘-click on a closed id opens it again.
use super::{Body, Card, Link, Preview};
use crate::backend::Backend;
use crate::icons::Icon;
use crate::model::Glyph;
use crate::theme::Theme;
use crate::ui::screen_kit::{clock_short, day_label};
use crate::terminal::TerminalView;
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::wording::os;
use midna_proto::time::parse_rfc3339;
use midna_proto::{ActorKind, AgentKind, ClosedTerminal, SessionKind, StatusState, SummaryPanel};
use serde_json::{Value, json};

/// Which terminal an id names: `session.link_at`'s kind `session` or `closed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::terminal) enum TermKind {
    Open,
    Closed,
}

/// Where the terminal is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::terminal) enum At {
    Open,
    /// The terminal the id is printed in.
    Me,
    Closed,
}

/// One line of facts: an icon, a path (mono) when there is one, then the rest.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::terminal) struct Fact {
    pub(in crate::terminal) icon: Icon,
    pub(in crate::terminal) mono: Option<String>,
    pub(in crate::terminal) text: String,
}

/// What a terminal id's card shows.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::terminal) struct Term {
    pub(in crate::terminal) at: At,
    pub(in crate::terminal) name: String,
    pub(in crate::terminal) project_id: Option<String>,
    /// Its status now, or when it closed.
    pub(in crate::terminal) state: StatusState,
    /// The pill's text: `working · 12m`, `done · 11:14 AM`, `Closed`.
    pub(in crate::terminal) pill: String,
    /// Beside the pill: `✳ claude · purah`, or who closed it and how it ended.
    pub(in crate::terminal) line: String,
    pub(in crate::terminal) glyph: Option<Glyph>,
    pub(in crate::terminal) panel: Option<(String, SummaryPanel)>,
    pub(in crate::terminal) facts: Vec<Fact>,
    pub(in crate::terminal) prompt: Option<String>,
    /// Closed: when (`5m ago`), for the link menu's header.
    pub(in crate::terminal) closed_ago: Option<String>,
}

/// The card's Open again: running, or how it failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::terminal) enum Reopen {
    #[default]
    Idle,
    Opening,
    Failed(String),
}

/// Load an id's card. `me`: this terminal's id. Never fails: a terminal that's gone says so.
pub(in crate::terminal) fn load(backend: &dyn Backend, link: &Link, me: &str) -> Body {
    let projects = backend.call("project.list", json!({})).ok();
    let project = |pid: Option<&str>| -> Option<String> {
        let list = projects.as_ref()?.as_array()?;
        list.iter().find(|p| p.get("id").and_then(Value::as_str) == pid).and_then(|p| p.get("name")).and_then(Value::as_str).map(str::to_string)
    };
    match link.term {
        Some(TermKind::Closed) => match backend.call("summary.get", json!({ "id": link.target })) {
            Ok(v) => match serde_json::from_value::<ClosedTerminal>(v.get("closed").cloned().unwrap_or(Value::Null)) {
                Ok(c) => Body::Term(Box::new(closed(&c, project(Some(&c.project_id)).as_deref(), now()))),
                Err(_) => Body::Note("This terminal's record couldn't be read.".into()),
            },
            Err(_) => Body::Note("This terminal is gone from its project's Summary.".into()),
        },
        _ => match backend.call("session.get", json!({ "id": link.target })) {
            Ok(s) => {
                let id = s.get("id").and_then(Value::as_str).unwrap_or(&link.target).to_string();
                let prompts = backend.call("session.prompts", json!({ "id": id })).ok();
                let last = prompts.as_ref().and_then(|p| p.get("prompts")).and_then(Value::as_array).and_then(|a| a.last()).and_then(|p| p.get("text")).and_then(Value::as_str);
                let turns = prompts.as_ref().and_then(|p| p.get("prompts")).and_then(Value::as_array).map_or(0, |a| a.len() as u32);
                let pid = s.get("project_id").and_then(Value::as_str);
                Body::Term(Box::new(open(&s, id == me, project(pid).as_deref(), last, turns, now())))
            }
            Err(_) => Body::Note("This terminal is closed.".into()),
        },
    }
}

fn now() -> i64 {
    midna_proto::time::now_unix()
}

fn glyph(kind: Option<SessionKind>, agent: Option<AgentKind>) -> Glyph {
    match (kind, agent) {
        (_, Some(AgentKind::Claude)) => Glyph::Claude,
        (_, Some(AgentKind::Codex)) => Glyph::Codex,
        (Some(SessionKind::Monitor), _) => Glyph::Monitor,
        _ => Glyph::Shell,
    }
}

fn agent_name(agent: Option<AgentKind>) -> Option<&'static str> {
    match agent? {
        AgentKind::Claude => Some("claude"),
        AgentKind::Codex => Some("codex"),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

fn state_word(s: StatusState) -> &'static str {
    match s {
        StatusState::Working => "working",
        StatusState::NeedsYou => "needs you",
        StatusState::Done => "done",
        StatusState::Failed => "failed",
        StatusState::Exited => "exited",
        StatusState::Idle => "idle",
    }
}

/// `12m`, `2h 5m`, `3d`.
fn span(secs: i64) -> String {
    let d = secs.max(0);
    match d {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", d / 60),
        3600..=86_399 if d % 3600 < 60 => format!("{}h", d / 3600),
        3600..=86_399 => format!("{}h {}m", d / 3600, d % 3600 / 60),
        _ => format!("{}d", d / 86_400),
    }
}

/// `just now`, `5m ago`, `3h ago`, `2d ago`.
fn ago(secs: i64) -> String {
    match secs.max(0) {
        0..=44 => "just now".into(),
        d => format!("{} ago", span(d.max(60))),
    }
}

/// A time today as `11:14 AM`, another day as `26 Oct`.
fn when(ts: &str) -> String {
    let day = day_label(ts);
    if day.starts_with("today") { clock_short(ts) } else { day }
}

fn tilde(path: &str) -> String {
    crate::commands::tilde(path)
}

fn plural(n: u32, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// An open terminal's card, from `session.get`. `me`: the id is this terminal's own.
pub(in crate::terminal) fn open(s: &Value, me: bool, project: Option<&str>, prompt: Option<&str>, turns: u32, now: i64) -> Term {
    let str_of = |k: &str| s.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string);
    let agent: Option<AgentKind> = s.get("agent").cloned().and_then(|v| serde_json::from_value(v).ok());
    let kind: Option<SessionKind> = s.get("kind").cloned().and_then(|v| serde_json::from_value(v).ok());
    let state: StatusState = s.get("status").and_then(|x| x.get("state")).cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or(StatusState::Idle);
    let since = s.get("status").and_then(|x| x.get("since")).and_then(Value::as_str).map(str::to_string);
    let pill = match (state, since.as_deref()) {
        (StatusState::Working | StatusState::NeedsYou, Some(t)) => format!("{} · {}", state_word(state), span(now - parse_rfc3339(t).unwrap_or(now))),
        (_, Some(t)) if !when(t).is_empty() => format!("{} · {}", state_word(state), when(t)),
        _ => state_word(state).to_string(),
    };
    let line = [agent_name(agent).map(str::to_string), project.map(str::to_string)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let branch = s.get("git").and_then(|g| g.get("branch")).and_then(Value::as_str).filter(|b| !b.is_empty());
    let mut facts = vec![];
    if let Some(cwd) = str_of("cwd") {
        facts.push(Fact { icon: Icon::Folder, mono: Some(tilde(&cwd)), text: branch.map(|b| format!(" · {b}")).unwrap_or_default() });
    }
    if me {
        let mut run = vec![];
        if let Some(t) = str_of("created_at") {
            run.push(format!("since {}", when(&t)));
        }
        if turns > 0 {
            run.push(plural(turns, "turn"));
        }
        if !run.is_empty() {
            facts.push(Fact { icon: Icon::RunQueued, mono: None, text: run.join(" · ") });
        }
    }
    Term {
        at: if me { At::Me } else { At::Open },
        name: str_of("name").unwrap_or_else(|| "terminal".into()),
        project_id: str_of("project_id"),
        state,
        pill,
        line,
        glyph: agent.map(|a| glyph(kind, Some(a))),
        panel: None,
        facts,
        prompt: prompt.filter(|p| !p.trim().is_empty()).map(str::to_string),
        closed_ago: None,
    }
}

/// Who closed it, after "5m ago": `by you`, `by its agent`, `by an agent`.
fn closed_by(c: &ClosedTerminal) -> String {
    if c.how == "exited" {
        return match c.exit_code {
            Some(code) => format!("its process exited ({code})"),
            None => "its process exited".into(),
        };
    }
    match (&c.by.kind, c.by.session.as_deref()) {
        (ActorKind::Human, _) => "by you".into(),
        (ActorKind::Agent, Some(s)) if s == c.id => "by its agent".into(),
        (ActorKind::Agent, _) => "by an agent".into(),
        (ActorKind::Trigger, _) => "by a trigger".into(),
        _ => "by midna".into(),
    }
}

/// How it ended: its status when it closed.
fn ended(c: &ClosedTerminal) -> Option<String> {
    match c.state {
        _ if c.how == "exited" => None,
        StatusState::Done => Some("its turn had finished".into()),
        StatusState::Working => Some("it was still working".into()),
        StatusState::NeedsYou => Some("it was waiting for you".into()),
        StatusState::Failed => Some(c.reason.clone().unwrap_or_else(|| "it had failed".into())),
        StatusState::Exited => Some("its process had exited".into()),
        StatusState::Idle => None,
    }
}

/// A closed terminal's card, from its Summary record.
pub(in crate::terminal) fn closed(c: &ClosedTerminal, project: Option<&str>, now: i64) -> Term {
    let at = |ts: &str| parse_rfc3339(ts).unwrap_or(now);
    let closed_ago = ago(now - at(&c.closed_at));
    let line = [Some(format!("{closed_ago} {}", closed_by(c))), ended(c)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let mut facts = vec![Fact { icon: Icon::Folder, mono: Some(tilde(&c.cwd)), text: c.branch.as_ref().map(|b| format!(" · {b}")).unwrap_or_default() }];
    let mut run = vec![format!("{} – {}", when(&c.opened_at), when(&c.closed_at))];
    if c.turns > 0 {
        run.push(plural(c.turns, "turn"));
    }
    if let Some(cost) = c.cost_usd.filter(|x| *x > 0.) {
        run.push(format!("${cost:.2}"));
    }
    if let Some(a) = agent_name(c.agent) {
        run.push(a.to_string());
    }
    facts.push(Fact { icon: Icon::RunQueued, mono: None, text: run.join(" · ") });
    if !c.links.is_empty() {
        let titles: Vec<&str> = c.links.iter().take(2).map(|l| if l.title.is_empty() { l.target.as_str() } else { l.title.as_str() }).collect();
        facts.push(Fact { icon: Icon::Link, mono: None, text: format!("{} · {}", plural(c.links.len() as u32, "link"), titles.join(", ")) });
    }
    let _ = project;
    Term {
        at: At::Closed,
        name: c.name.clone(),
        project_id: Some(c.project_id.clone()),
        state: c.state,
        pill: "Closed".into(),
        line,
        glyph: c.agent.map(|a| glyph(Some(c.kind), Some(a))),
        panel: c.apps.iter().next().map(|(owner, p)| (owner.clone(), p.clone())),
        facts,
        prompt: c.prompts.last().map(|p| p.text.clone()).filter(|p| !p.trim().is_empty()),
        closed_ago: Some(closed_ago),
    }
}

/// The pill's background and text colours.
fn pill_colors(t: &Theme, term: &Term) -> (Hsla, Hsla) {
    if term.at == At::Closed {
        return (t.dim, t.term);
    }
    match term.state {
        StatusState::Working => (t.work, t.accent_fg),
        StatusState::NeedsYou => (t.need, t.accent_fg),
        StatusState::Done => (t.ok, t.term),
        StatusState::Failed => (t.err, t.term),
        _ => (t.dim, t.term),
    }
}

/// The header icon's tint: the terminal's status colour; a closed one's is dim.
pub(super) fn tint(t: &Theme, body: &Body) -> Hsla {
    match body {
        Body::Term(term) if term.at != At::Closed => pill_colors(t, term).0,
        _ => t.dim,
    }
}

pub(super) fn render_body(term: &Term, t: &Theme) -> Div {
    let (bg, fg) = pill_colors(t, term);
    let pill = div().flex_none().px(px(8.)).py(px(1.)).rounded_full().bg(bg).text_color(fg).text_size(px(11.)).font_weight(FontWeight::BOLD).child(term.pill.clone());
    let status = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .mt(px(6.))
        .text_size(px(12.))
        .text_color(t.dim)
        .child(pill)
        .when(term.at != At::Closed && term.glyph.is_some(), |d| {
            d.child(div().flex().items_center().gap(px(4.)).children(term.glyph.map(|g| Icon::from_glyph(g).el(11., t.dim))).child(term.line.clone()))
        })
        .when(term.at == At::Closed || term.glyph.is_none(), |d| d.when(!term.line.is_empty(), |d| d.child(term.line.clone())));
    let head = div().child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).line_height(px(19.5)).child(term.name.clone())).child(status);

    let panel = term.panel.as_ref().map(|(owner, p)| {
        let color = p.color.as_deref().map_or(t.accent, |c| t.status_color(c));
        let app = p.app.clone().unwrap_or_else(|| owner.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .bg(t.panel)
            .border_1()
            .border_color(t.line)
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().text_color(t.dim).font_weight(FontWeight::SEMIBOLD).child(app))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(p.title.clone()))
                    .children(p.badge.clone().map(|b| div().flex_none().text_color(color).font_weight(FontWeight::BOLD).child(b))),
            )
            .children(p.subtitle.clone().map(|s| div().text_color(t.dim).child(s)))
    });

    let mut facts = div().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(t.dim);
    for f in &term.facts {
        facts = facts.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_none().w(px(16.)).flex().justify_center().child(f.icon.el(13., t.dim)))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .children(f.mono.clone().map(|m| div().min_w_0().overflow_hidden().text_ellipsis().font_family(t.mono_font.clone()).text_color(t.fg).child(m)))
                        .child(div().flex_none().child(f.text.clone())),
                ),
        );
    }

    let prompt = term.prompt.as_ref().map(|p| {
        let label = "Last prompt ";
        let text = format!("{label}{}", p.replace('\n', " "));
        let dim = HighlightStyle { color: Some(t.dim), ..Default::default() };
        div().pl(px(8.)).border_l_2().border_color(t.line).text_size(px(12.)).line_height(px(17.)).text_color(t.fg).line_clamp(2).child(StyledText::new(SharedString::from(text)).with_highlights([(0..label.len(), dim)]))
    });

    div().flex().flex_col().gap(px(10.)).px(px(14.)).py(px(12.)).child(head).children(panel).when(!term.facts.is_empty(), |d| d.child(facts)).children(prompt)
}

fn button(t: &Theme, id: &'static str, label: &'static str, primary: bool, enabled: bool) -> Stateful<Div> {
    let d = div().id(id).h(px(28.)).px(px(12.)).flex().flex_none().items_center().rounded(px(6.)).whitespace_nowrap().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(label);
    let d = if primary { d.bg(t.accent).text_color(t.accent_fg) } else { d.border_1().border_color(t.line).bg(t.panel) };
    if !enabled {
        return d.opacity(0.55);
    }
    d.cursor_pointer().hover(move |s| if primary { s.opacity(0.9) } else { s.bg(t.term) })
}

impl TerminalView {
    /// Show a terminal id's card, from `seed` (the body a card or menu already loaded) when it
    /// has one.
    pub(in crate::terminal) fn preview_show_term(&mut self, link: Link, seed: Option<Body>, cx: &mut Context<Self>) {
        let seed = seed.filter(|b| matches!(b, Body::Term(_)));
        let load = match seed {
            Some(_) => Task::ready(()),
            None => {
                let (backend, me, l) = (self.backend.clone(), self.session_id.clone(), link.clone());
                cx.spawn(async move |this, cx| {
                    let what = l.clone();
                    let body = cx.background_executor().spawn(async move { load(&*backend, &what, &me) }).await;
                    let _ = this.update(cx, |t, cx| {
                        if let Some(c) = t.preview.card.as_mut().filter(|c| c.link == l) {
                            c.body = body;
                            cx.notify();
                        }
                    });
                })
            }
        };
        let p = &mut self.preview;
        p.grace = None;
        p.recover = None;
        p.menu = false;
        p.flash = None;
        p.pinned = false;
        p.reopen = Reopen::Idle;
        p.card = Some(Card { link, is_dir: false, project: None, name: String::new(), sub: String::new(), body: seed.unwrap_or(Body::Loading), ide: None, listed: false, there: false, _load: load });
        cx.notify();
    }

    /// A click on a closed terminal's id or this terminal's own: its card, held open until it's
    /// closed. `seed`: the card that was showing when the click came.
    pub(in crate::terminal) fn preview_pin(&mut self, link: Link, seed: Option<(Link, Body)>, cx: &mut Context<Self>) {
        self.preview.pending = None;
        if self.preview.card.as_ref().is_none_or(|c| c.link != link) {
            let seed = seed.filter(|(l, _)| *l == link).map(|(_, b)| b);
            self.preview_show_term(link, seed, cx);
        }
        self.preview_hold(cx);
        self.preview.grace = None;
        self.preview.pinned = true;
        cx.notify();
    }

    /// The pointer is on the terminal id whose card is up.
    pub(in crate::terminal) fn preview_on_term_link(&self) -> bool {
        let p = &self.preview;
        p.card.as_ref().is_some_and(|c| c.link.term.is_some() && p.hot.as_ref() == Some(&c.link))
    }

    /// A terminal id's card (header, body, footer) in the card's frame.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_term_card(&self, c: &Card, t: &Theme, width: Pixels, pane_h: f32, edge: f32, held: bool, cx: &mut Context<Self>) -> AnyElement {
        let me = match &c.body {
            Body::Term(term) => term.at == At::Me,
            _ => c.link.target == self.session_id,
        };
        let close = div()
            .id("lp-close")
            .flex_none()
            .ml_auto()
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(t.panel))
            .tooltip(crate::ui::header::tip("Close"))
            .on_click(cx.listener(|t, _, _, cx| t.preview_close(cx)))
            .child(Icon::Cross.el(11., t.dim));
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(8.))
            .py(px(8.))
            .border_b_1()
            .border_color(t.line)
            .child(Icon::Shell.el(14., tint(t, &c.body)))
            .child(div().flex_none().font_weight(FontWeight::BOLD).child(if me { "This terminal" } else { "Terminal" }))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(t.mono_font.clone()).text_size(px(12.)).text_color(t.dim).child(c.link.target.clone()))
            .child(close);
        let body = match &c.body {
            Body::Term(term) => render_body(term, t),
            Body::Note(s) => div().px(px(14.)).py(px(12.)).text_color(t.dim).child(s.clone()),
            _ => div().px(px(14.)).py(px(12.)).text_color(t.dim).child("Loading…"),
        };
        let body = div().id("lp-term-body").flex_1().min_h_0().overflow_y_scroll().child(body);
        let footer = self.render_term_footer(c, t, cx).flex_none();
        let max_h = ((edge - 12.).max(120.)).min(pane_h * 0.62);
        let card = self.preview_frame(t, width, pane_h, edge, max_h, held, cx).w(px(460.)).child(header).child(body).child(footer);
        self.preview_fade(card, pane_h - edge)
    }

    /// The footer of a terminal id's card.
    pub(super) fn render_term_footer(&self, c: &Card, t: &Theme, cx: &mut Context<Self>) -> Div {
        let term = match &c.body {
            Body::Term(term) => Some(&**term),
            _ => None,
        };
        let at = term.map(|x| x.at).unwrap_or(match c.link.term {
            Some(TermKind::Closed) => At::Closed,
            _ => At::Open,
        });
        let loaded = term.is_some();
        let p = &self.preview;
        let mut row = div().flex().flex_wrap().items_center().gap(px(8.)).px(px(12.)).py(px(10.)).border_t_1().border_color(t.line);
        let copy = button(t, "lp-copy-id", "Copy id", false, true).on_click(cx.listener(|t, _, _, cx| t.preview_copy(cx)));
        let dim_note = |text: &str| div().ml_auto().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(11.)).text_color(t.dim).child(text.to_string());
        match at {
            At::Closed => {
                let open = match &p.reopen {
                    Reopen::Failed(_) => button(t, "lp-reopen", "Try again", false, true),
                    Reopen::Opening => button(t, "lp-reopen", "Open again", true, false),
                    Reopen::Idle => button(t, "lp-reopen", "Open again", true, loaded),
                };
                let open = match (&p.reopen, loaded) {
                    (Reopen::Opening, _) | (Reopen::Idle, false) => open,
                    _ => open.tooltip(crate::ui::header::tip(os("Open again (⌘-click the id)", "Open again (Ctrl-click the id)"))).on_click(cx.listener(|t, _, _, cx| t.preview_reopen(cx))),
                };
                row = row
                    .child(open)
                    .child(
                        button(t, "lp-summary", "Show in Summary", false, loaded)
                            .tooltip(crate::ui::header::tip(os("Show in Summary (⌥⌘Y)", "Show in Summary (Ctrl+Alt+Y)")))
                            .when(loaded, |b| b.on_click(cx.listener(|t, _, window, cx| t.preview_show_summary(window, cx)))),
                    )
                    .child(copy);
                row = match (&p.reopen, &p.flash) {
                    (Reopen::Opening, _) => row.child(dim_note("Opening again…").text_color(t.ok)),
                    (_, Some((text, err))) => row.child(dim_note(text).text_color(if *err { t.err } else { t.ok })),
                    (Reopen::Idle, None) if loaded && (p.over || p.pinned) => row.child(dim_note(os("⌘-click the id to open it again", "Ctrl-click the id to open it again"))),
                    _ => row,
                };
                if let Reopen::Failed(e) = &p.reopen {
                    row = row.child(div().w_full().text_size(px(12.)).text_color(t.err).child(e.clone()));
                }
            }
            At::Open => {
                row = row.child(button(t, "lp-goto", "Go to terminal", true, true).tooltip(crate::ui::header::tip("Go to terminal (click the id)")).on_click(cx.listener(|t, _, _, cx| t.preview_go_to(cx)))).child(copy);
                if let Some((text, err)) = &p.flash {
                    row = row.child(dim_note(text).text_color(if *err { t.err } else { t.ok }));
                }
            }
            At::Me => {
                row = row.child(copy);
                row = match &p.flash {
                    Some((text, err)) => row.child(dim_note(text).text_color(if *err { t.err } else { t.ok })),
                    None => row.child(dim_note("You're in this terminal")),
                };
            }
        }
        row
    }

    /// Bring the card's terminal to the front.
    fn preview_go_to(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.card_link() else { return };
        if crate::dev::var_os("MIDNA_DEBUG_TERM").is_some() {
            eprintln!("midna-app debug-term: go to terminal {}", l.target);
        } else {
            let backend = self.backend.clone();
            cx.background_executor().spawn(async move { backend.call("session.focus", json!({ "id": l.target })) }).detach();
        }
        self.preview_close(cx);
    }

    /// Open the card's closed terminal again; the card says so while it opens, and why when it
    /// couldn't.
    pub(in crate::terminal) fn preview_reopen(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.card_link().filter(|l| l.term == Some(TermKind::Closed)) else { return };
        if self.preview.reopen == Reopen::Opening {
            return;
        }
        self.preview.reopen = Reopen::Opening;
        self.preview.flash = None;
        cx.notify();
        if crate::dev::var_os("MIDNA_DEBUG_TERM").is_some() {
            eprintln!("midna-app debug-term: open again {}", l.target);
            return;
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let id = l.target.clone();
            let r = cx.background_executor().spawn(async move { resume(&*backend, &id) }).await;
            let _ = this.update(cx, |t, cx| {
                if t.card_link().as_ref() != Some(&l) {
                    return;
                }
                match r {
                    Ok(()) => t.preview_close(cx),
                    Err(e) => {
                        t.preview.reopen = Reopen::Failed(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Open the Summary of the card's closed terminal's project, with its record selected.
    fn preview_show_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.preview.card.as_ref() else { return };
        let Body::Term(term) = &c.body else { return };
        let Some(project) = term.project_id.clone() else { return };
        let id = c.link.target.clone();
        self.preview_close(cx);
        window.dispatch_action(Box::new(crate::ui::summary::ShowSummaryRecord { project, id }), cx);
    }
}

/// `summary.resume` a closed terminal and bring the new one to the front. The error is said
/// for the card, without the RPC's code.
pub(in crate::terminal) fn resume(backend: &dyn Backend, id: &str) -> Result<(), String> {
    match backend.call("summary.resume", json!({ "id": id })) {
        Ok(v) => {
            let new = v.get("session").and_then(|s| s.get("id")).or_else(|| v.get("id")).and_then(Value::as_str).map(str::to_string);
            if let Some(new) = new {
                let _ = backend.call("session.focus", json!({ "id": new }));
            }
            Ok(())
        }
        Err(e) => Err(plain_error(&e.to_string())),
    }
}

/// `rpc error 3: no such record` → `No such record`.
fn plain_error(e: &str) -> String {
    let rest = e.strip_prefix("rpc error ").and_then(|r| r.split_once(": ")).map_or(e, |(_, m)| m).trim();
    let mut c = rest.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Couldn't open it again".into(),
    }
}

impl Preview {
    pub(super) fn held(&self) -> bool {
        self.over || self.menu || self.pinned
    }
}

#[cfg(test)]
mod tests {
    use super::{At, closed, open, plain_error};
    use midna_proto::time::parse_rfc3339;
    use midna_proto::{Actor, ActorKind, AgentKind, ClosedTerminal, Link as SLink, LinkKind, LinkSource, PromptMark, SessionKind, StatusState};
    use serde_json::json;

    fn rec() -> ClosedTerminal {
        ClosedTerminal {
            id: "3a9e9acf".into(),
            project_id: "p1".into(),
            name: "DriverKit entitlements".into(),
            kind: SessionKind::Agent,
            agent: Some(AgentKind::Claude),
            cwd: "/tmp/purah".into(),
            conversation_id: Some("c1".into()),
            agent_args: vec![],
            worktree: None,
            branch: Some("main".into()),
            opened_at: "2026-12-14T11:05:00Z".into(),
            closed_at: "2026-12-14T11:10:00Z".into(),
            how: "close".into(),
            by: Actor { kind: ActorKind::Agent, session: Some("ffff0000".into()), name: None, trigger: None, via: None, peer: None, client: None },
            state: StatusState::Done,
            exit_code: None,
            reason: None,
            prompts: vec![PromptMark { n: 1, text: "first".into(), at: "2026-12-14T11:05:00Z".into(), conversation: None, on_screen: true }, PromptMark { n: 2, text: "the last one".into(), at: "2026-12-14T11:06:00Z".into(), conversation: None, on_screen: true }],
            turns: 2,
            cost_usd: Some(2.19),
            links: vec![],
            apps: Default::default(),
        }
    }

    #[test]
    fn a_closed_card_says_who_closed_it_and_how_it_ended() {
        let now = parse_rfc3339("2026-12-14T11:15:00Z").unwrap();
        let t = closed(&rec(), Some("purah"), now);
        assert_eq!(t.at, At::Closed);
        assert_eq!(t.pill, "Closed");
        assert_eq!(t.line, "5m ago by an agent · its turn had finished");
        assert_eq!(t.prompt.as_deref(), Some("the last one"));
        assert_eq!(t.facts[0].mono.as_deref(), Some("/tmp/purah"));
        assert_eq!(t.facts[0].text, " · main");
        assert!(t.facts[1].text.ends_with(" · 2 turns · $2.19 · claude"), "{}", t.facts[1].text);
        assert_eq!(t.facts.len(), 2, "no links, no links line");
    }

    #[test]
    fn a_closed_card_counts_its_links_and_names_the_first_two() {
        let link = |title: &str| SLink { id: "l".into(), kind: LinkKind::Pr, target: "https://x/1".into(), title: title.into(), source: LinkSource::Tool, via: None, mentions: 1, first_at: "2026-12-14T11:05:00Z".into(), last_at: "2026-12-14T11:05:00Z".into(), turn: None, turns: vec![], pinned: false, pinned_by: None, note: None };
        let c = ClosedTerminal { links: vec![link("plan"), link("PR #212"), link("third")], ..rec() };
        let t = closed(&c, None, parse_rfc3339("2026-12-14T11:15:00Z").unwrap());
        assert_eq!(t.facts[2].text, "3 links · plan, PR #212");
    }

    #[test]
    fn an_exited_or_human_closed_terminal_says_so() {
        let now = parse_rfc3339("2026-12-14T13:10:00Z").unwrap();
        let human = ClosedTerminal { by: Actor::human(), ..rec() };
        assert_eq!(closed(&human, None, now).line, "2h ago by you · its turn had finished");
        let exited = ClosedTerminal { how: "exited".into(), exit_code: Some(1), state: StatusState::Exited, ..rec() };
        assert_eq!(closed(&exited, None, now).line, "2h ago its process exited (1)");
    }

    #[test]
    fn an_open_card_shows_its_status_agent_and_project() {
        let now = parse_rfc3339("2026-12-14T11:20:00Z").unwrap();
        let mut s = json!({ "id": "9c41d2e7", "project_id": "p1", "name": "lens review", "kind": "agent", "agent": "claude", "cwd": "/tmp/purah" });
        s["status"] = json!({ "state": "working", "since": "2026-12-14T11:08:00Z" });
        s["created_at"] = json!("2026-12-14T11:00:00Z");
        s["git"] = json!({ "branch": "main" });
        let t = open(&s, false, Some("purah"), Some("Review the lens"), 3, now);
        assert_eq!(t.at, At::Open);
        assert_eq!(t.pill, "working · 12m");
        assert_eq!(t.line, "claude · purah");
        assert_eq!(t.facts.len(), 1, "only this terminal's card has the since line");
        assert_eq!(t.facts[0].text, " · main");
        let me = open(&s, true, Some("purah"), None, 3, now);
        assert_eq!(me.at, At::Me);
        assert!(me.facts[1].text.ends_with(" · 3 turns"), "{}", me.facts[1].text);
        assert_eq!(me.prompt, None);
    }

    #[test]
    fn rpc_errors_read_as_a_sentence() {
        assert_eq!(plain_error("rpc error 3: no such record"), "No such record");
        assert_eq!(plain_error("the folder is gone"), "The folder is gone");
    }
}
