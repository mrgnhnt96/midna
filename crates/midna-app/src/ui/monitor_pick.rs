//! WATCHES: which projects a monitor grant watches (the Monitor projects canvas,
//! https://claude.ai/artifact/8P4G3eCSkw6zmULJksq5mj). The same picker sits at the top of the
//! grant submenu ("Monitor other tabs ›") and in the popover a live grant's [label ▾] opens.
//!
//! A search field over pills ("midna 2"): the first is All ("Root (All)" at the root), set apart
//! by a thin rule, then the ticked projects (the monitor's own first), then the rest a–z. The
//! order is fixed when the picker opens, so a tick never moves a pill, and a pill keeps its size
//! ticked or not (an empty ring or a tick). In the grant menu a project monitor watching only its
//! own project folds to that one pill and "+ Add"; either unfolds it. The popover applies each
//! tick to the live grant at once (midnad keeps the grant and tells its agent in one line).
use crate::app::{MainWindow, Menu};
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::text_input::{FieldChanged, TextField};
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::{MonitorProjects, ROOT_PROJECT_ID};

/// A project as a pill shows it: its id, name and how many other tabs it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Proj {
    pub id: String,
    pub name: String,
    pub count: usize,
}

/// A pill: All, or the project at that index of [`Pick::projects`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    All,
    Project(usize),
}

/// The picker's ticks while it's open.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// The monitor terminal.
    pub session: String,
    /// Its project; `None` at the root.
    pub home: Option<String>,
    /// Every project but the root, in pill order.
    pub projects: Vec<Proj>,
    /// Every other tab (the All pill's count).
    pub total: usize,
    on: Vec<bool>,
    all: bool,
    /// The ticks from before All went on, which turning it off puts back.
    prev: Option<Vec<bool>>,
    /// Unfolded in this opening: it stays so, and a control that has focus never vanishes.
    pub expanded: bool,
    pub query: String,
    /// The grant menu folds; the popover never does.
    foldable: bool,
}

impl Pick {
    pub fn new(session: &str, home: Option<&str>, mut projects: Vec<Proj>, total: usize, now: &MonitorProjects, foldable: bool) -> Pick {
        let home = home.filter(|h| *h != ROOT_PROJECT_ID && projects.iter().any(|p| p.id == *h)).map(str::to_string);
        let ticked = |id: &str| now.is_all() || matches!(now, MonitorProjects::Only(ids) if ids.iter().any(|x| x == id));
        // Ticked first (the home project first of them), then the rest, each a–z.
        projects.sort_by_cached_key(|p| {
            let on = ticked(&p.id);
            (!on, !(on && home.as_deref() == Some(p.id.as_str())), p.name.to_lowercase())
        });
        let on = projects.iter().map(|p| ticked(&p.id)).collect();
        let mut p = Pick { session: session.to_string(), home, projects, total, on, all: now.is_all(), prev: None, expanded: false, query: String::new(), foldable };
        p.expanded = !p.folded();
        p
    }

    pub fn ticked(&self, item: Item) -> bool {
        match item {
            Item::All => self.all,
            Item::Project(i) => self.on[i],
        }
    }

    pub fn is_home(&self, item: Item) -> bool {
        match item {
            Item::All => self.home.is_none(),
            Item::Project(i) => self.home.as_deref() == Some(self.projects[i].id.as_str()),
        }
    }

    /// "All" in a project, "Root (All)" at the root.
    pub fn all_label(&self) -> &'static str {
        if self.home.is_none() { "Root (All)" } else { "All" }
    }

    pub fn label(&self, item: Item) -> &str {
        match item {
            Item::All => self.all_label(),
            Item::Project(i) => &self.projects[i].name,
        }
    }

    pub fn count(&self, item: Item) -> usize {
        match item {
            Item::All => self.total,
            Item::Project(i) => self.projects[i].count,
        }
    }

    /// All on ticks every project; off puts back the picks from before it (or just the home).
    /// Unticking a project turns All off; ticking the last one turns it back on.
    pub fn toggle(&mut self, item: Item) {
        match item {
            Item::All if !self.all => {
                self.prev = Some(self.on.clone());
                self.on.fill(true);
                self.all = true;
            }
            Item::All => {
                self.on = match self.prev.take() {
                    Some(on) => on,
                    None => self.projects.iter().map(|p| self.home.as_deref() == Some(p.id.as_str())).collect(),
                };
                self.all = false;
            }
            Item::Project(i) => {
                let before = self.on.clone();
                self.on[i] = !self.on[i];
                if !self.on[i] {
                    self.all = false;
                    self.prev = None;
                } else if self.on.iter().all(|x| *x) && !self.all {
                    self.all = true;
                    self.prev = Some(before);
                }
            }
        }
        if !self.folded() {
            self.expanded = true;
        }
    }

    /// What the grant watches, for `session.monitor_grant`.
    pub fn watches(&self) -> MonitorProjects {
        if self.all {
            return MonitorProjects::All;
        }
        MonitorProjects::Only(self.projects.iter().zip(&self.on).filter(|(_, on)| **on).map(|(p, _)| p.id.clone()).collect())
    }

    /// Nothing ticked: the grant would watch no one yet.
    pub fn none(&self) -> bool {
        !self.all && !self.on.contains(&true)
    }

    /// Folded to the home pill and "+ Add": a project monitor on its default, in the grant menu.
    pub fn folded(&self) -> bool {
        self.foldable
            && !self.expanded
            && !self.all
            && self.home.as_ref().is_some_and(|h| self.projects.iter().zip(&self.on).all(|(p, on)| *on == (p.id == *h)))
    }

    pub fn unfold(&mut self) {
        self.expanded = true;
    }

    /// The WATCHES caption's count (" · 2 of 9", "all, incl. new", amber "nothing yet").
    pub fn count_text(&self) -> Option<(String, bool)> {
        let k = self.on.iter().filter(|x| **x).count();
        match () {
            _ if self.folded() => None,
            _ if self.none() => Some(("nothing yet".into(), true)),
            _ if k == 0 => None,
            _ if self.all => Some(("all, incl. new".into(), false)),
            _ => Some((format!("{k} of {}", self.projects.len()), false)),
        }
    }

    /// The pills the search leaves: All only for 2+ letters that start "all" or "root".
    pub fn visible(&self) -> Vec<Item> {
        let q = self.query.trim().to_lowercase();
        let all = q.is_empty() || (q.chars().count() >= 2 && ("all".starts_with(&q) || "root".starts_with(&q)));
        let projects = self.projects.iter().enumerate().filter(|(_, p)| q.is_empty() || p.name.to_lowercase().contains(&q)).map(|(i, _)| Item::Project(i));
        all.then_some(Item::All).into_iter().chain(projects).collect()
    }

    /// What Enter acts on: the first project match, All only when it's the only one.
    pub fn enter_target(&self) -> Option<Item> {
        if self.query.trim().is_empty() {
            return None;
        }
        let v = self.visible();
        v.iter().copied().find(|i| matches!(i, Item::Project(_))).or(v.first().copied())
    }

    /// Enter in the search: tick or untick the first match. Empty, it changes nothing.
    pub fn enter(&mut self) -> bool {
        let Some(item) = self.enter_target() else { return false };
        self.toggle(item);
        true
    }

    /// The field's hint while typing ("↵ watch api", "↵ unwatch midna").
    pub fn hint(&self) -> Option<String> {
        let item = self.enter_target()?;
        Some(format!("↵ {} {}", if self.ticked(item) { "unwatch" } else { "watch" }, self.label(item)))
    }

    /// The names it watches, the home project first, then a–z; `None` for every project.
    pub fn names(&self) -> Option<Vec<String>> {
        names_of(&self.watches(), self.home.as_deref(), self.projects.iter().map(|p| (p.id.as_str(), p.name.as_str())))
    }
}

/// The names `w` watches, `home` first, then a–z; `None` for every project. Ids no longer in
/// `projects` (a removed project) are left out.
pub fn names_of<'a>(w: &MonitorProjects, home: Option<&str>, projects: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Vec<String>> {
    let MonitorProjects::Only(ids) = w else { return None };
    let mut on: Vec<(bool, String)> = projects.filter(|(id, _)| ids.iter().any(|x| x == id)).map(|(id, name)| (Some(id) != home, name.to_string())).collect();
    on.sort_by_cached_key(|(away, n)| (*away, n.to_lowercase()));
    Some(on.into_iter().map(|(_, n)| n).collect())
}

/// "Watches every project", "Watches only midna", "Watches midna, api, kass", "Watches midna,
/// api and 3 more", "Watches nothing yet".
pub fn summary(names: Option<&[String]>) -> String {
    match names {
        None => "Watches every project".into(),
        Some([]) => "Watches nothing yet".into(),
        Some([one]) => format!("Watches only {one}"),
        Some(n) if n.len() <= 3 => format!("Watches {}", n.join(", ")),
        Some(n) => format!("Watches {}, {} and {} more", n[0], n[1], n.len() - 2),
    }
}

/// The live row's label: "all", "nothing", or the first name clipped and "+N" for the rest.
pub fn short(names: Option<&[String]>) -> (String, Option<String>) {
    match names {
        None => ("all".into(), None),
        Some([]) => ("nothing".into(), None),
        Some(n) => (clip(&n[0]), (n.len() > 1).then(|| format!("+{}", n.len() - 1))),
    }
}

/// A long name keeps its start and end ("customer…line-2").
pub fn clip(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    if c.len() <= 14 {
        return name.to_string();
    }
    format!("{}…{}", c[..8].iter().collect::<String>(), c[c.len() - 6..].iter().collect::<String>())
}

/// The picker on the main window: its search field and, while open, its ticks.
pub struct Picker {
    pub input: Entity<TextField>,
    pub focus: FocusHandle,
    /// The grant menu's "Until…" field ("5pm", "90m", "tomorrow 9am").
    pub until: Entity<TextField>,
    pub until_focus: FocusHandle,
    pub pick: Option<Pick>,
    scroll: ScrollHandle,
    /// The popover's last tick is on its way to midnad; `again` sends the newest after it.
    sending: bool,
    again: bool,
}

impl Picker {
    pub fn new(cx: &mut App) -> Picker {
        let input = cx.new(|cx| TextField::new(cx, false, "Find a project"));
        let focus = input.read(cx).focus.clone();
        let until = cx.new(|cx| TextField::new(cx, false, "Until… 5pm, 90m, tomorrow 9am"));
        let until_focus = until.read(cx).focus.clone();
        Picker { input, focus, until, until_focus, pick: None, scroll: ScrollHandle::new(), sending: false, again: false }
    }
}

/// Keep the query in sync with the field, and redraw the "Until…" field's reading as it's typed:
/// call once from MainWindow::new.
pub fn wire(p: &Picker, cx: &mut Context<MainWindow>) {
    cx.subscribe(&p.until, |_, _, _: &FieldChanged, cx| cx.notify()).detach();
    cx.subscribe(&p.input, |m, field, _: &FieldChanged, cx| {
        let text = field.read(cx).text().to_string();
        if let Some(p) = m.watch.pick.as_mut().filter(|p| p.query != text) {
            p.query = text;
            m.watch.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    })
    .detach();
}

/// Whether the picker offers a project: only what the sidebar shows (pinned, or a terminal open
/// in it), so folders midna added for an agent's job ("13ffc084…fea_cj") stay out. The monitor's
/// own project and any it already watches stay too, so a tick can always be taken back.
fn offered(pinned: bool, has_tab: bool, id: &str, home: Option<&str>, now: &MonitorProjects) -> bool {
    pinned || has_tab || home == Some(id) || matches!(now, MonitorProjects::Only(ids) if ids.iter().any(|x| x == id))
}

/// Start the picker for terminal `id`, on what it watches `now` (folding in the grant menu).
pub fn open(m: &mut MainWindow, id: &str, now: &MonitorProjects, foldable: bool, window: &mut Window, cx: &mut Context<MainWindow>) {
    let Some(me) = m.sessions.iter().find(|s| s.id == id) else { return };
    let home = me.project_id.clone();
    let others: Vec<_> = m.sessions.iter().filter(|s| s.id != id).collect();
    let projects = m
        .projects
        .iter()
        .filter(|p| p.id != ROOT_PROJECT_ID)
        .filter(|p| offered(p.pinned, m.sessions.iter().any(|s| s.project_id.as_deref() == Some(p.id.as_str())), &p.id, home.as_deref(), now))
        .map(|p| Proj { id: p.id.clone(), name: p.name.clone(), count: others.iter().filter(|s| s.project_id.as_deref() == Some(p.id.as_str())).count() })
        .collect();
    let pick = Pick::new(id, home.as_deref(), projects, others.len(), now, foldable);
    let folded = pick.folded();
    m.watch.pick = Some(pick);
    m.watch.input.update(cx, |f, cx| f.clear(cx));
    m.watch.until.update(cx, |f, cx| f.clear(cx));
    m.watch.scroll.set_offset(point(px(0.), px(0.)));
    if !folded {
        m.watch.focus.focus(window, cx);
    }
}

/// The menu holding the picker closed: the terminal gets the keys back if a field had them.
pub fn closed(m: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    if m.watch.focus.is_focused(window) || m.watch.until_focus.is_focused(window) {
        m.focus_terminal(window, cx);
    }
}

/// A tick changed the picks: the popover applies them to the live grant now.
fn changed(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    cx.notify();
    if matches!(m.menu, Menu::RowWatches(_)) {
        send(m, cx);
    }
}

/// Re-grant with the picks, keeping the grant's mode and end (one call at a time, newest last).
fn send(m: &mut MainWindow, cx: &mut Context<MainWindow>) {
    if m.watch.sending {
        m.watch.again = true;
        return;
    }
    let Some(p) = &m.watch.pick else { return };
    let now = midna_proto::time::now_unix();
    let Some(g) = m.sessions.iter().find(|s| s.id == p.session).and_then(|s| super::monitor::live(s, now)) else { return };
    let until = g.until.as_deref().and_then(midna_proto::time::parse_rfc3339);
    let params = super::monitor::grant_params(&p.session, g.scope, until, Some(&p.watches()));
    m.watch.sending = true;
    m.rpc("session.monitor_grant", params, cx, |m, v, _, cx| {
        super::monitor::apply(m, &v);
        m.watch.sending = false;
        if std::mem::take(&mut m.watch.again) {
            send(m, cx);
        }
        cx.notify();
    });
}

fn on_key(m: &mut MainWindow, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<MainWindow>) {
    let Some(p) = m.watch.pick.as_mut() else { return };
    match ev.keystroke.key.as_str() {
        "enter" => {
            cx.stop_propagation();
            if p.enter() {
                changed(m, cx);
            }
        }
        "escape" => {
            cx.stop_propagation();
            if p.query.is_empty() {
                m.menu = Menu::None;
                m.focus_terminal(window, cx);
            } else {
                m.watch.input.update(cx, |f, cx| f.clear(cx));
            }
            cx.notify();
        }
        _ => {}
    }
}

/// The WATCHES caption, with its count in the grant menu.
pub fn caption(m: &MainWindow, t: &Theme, count: bool) -> Div {
    let c = m.watch.pick.as_ref().filter(|_| count).and_then(Pick::count_text);
    div()
        .flex()
        .px(px(10.))
        .pt(px(6.))
        .pb(px(2.))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(t.dim)
        .child("WATCHES")
        .children(c.map(|(text, none)| div().font_weight(FontWeight::SEMIBOLD).when(none, |d| d.text_color(t.need)).child(format!(" · {text}"))))
}

/// The picker: folded (the home pill and "+ Add"), or the search over the pills. `mode` (the
/// popover) adds the summary line, "Watches only midna · prompts + approvals".
pub fn body(m: &MainWindow, t: &Theme, mode: Option<&str>, cx: &mut Context<MainWindow>) -> Option<Stateful<Div>> {
    let p = m.watch.pick.as_ref()?;
    let mut b = div()
        .id("monitor-pick")
        .key_context(crate::actions::overlay_context(crate::actions::Kind::Popover, crate::actions::overlay::MONITOR))
        .on_key_down(cx.listener(on_key))
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(4.))
        .pt(px(4.))
        .pb(px(2.));
    if p.folded() {
        let home = p.projects.iter().position(|x| Some(&x.id) == p.home.as_ref()).map(Item::Project).unwrap_or(Item::All);
        let unfold = |m: &mut MainWindow, w: &mut Window, cx: &mut Context<MainWindow>| {
            if let Some(p) = m.watch.pick.as_mut() {
                p.unfold();
            }
            m.watch.focus.focus(w, cx);
            cx.notify();
        };
        let add = div()
            .id("monitor-pick-add")
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(26.))
            .px(px(10.))
            .rounded(px(13.))
            .border_1()
            .border_color(t.dim)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.bg(t.accent_soft))
            .tooltip(super::header::tip("Add projects"))
            .child("+ Add")
            .on_click(cx.listener(move |m, _: &ClickEvent, w, cx| unfold(m, w, cx)));
        let pill = pill(p, home, t, Some("Change projects")).on_click(cx.listener(move |m, _: &ClickEvent, w, cx| unfold(m, w, cx)));
        return Some(b.child(div().flex().items_center().gap(px(6.)).child(pill).child(add)));
    }
    let hint = p.hint();
    let search = div()
        .relative()
        .flex()
        .items_center()
        .h(px(28.))
        .pl(px(27.))
        .pr(px(if hint.is_some() { 116. } else { 8. }))
        .rounded(px(7.))
        .border_1()
        .border_color(t.dim.opacity(0.75))
        .bg(t.bg.opacity(0.6))
        .text_size(px(12.))
        .text_color(t.fg)
        .child(div().absolute().left(px(8.)).child(Icon::Search.el(13., t.dim)))
        .child(div().flex().flex_1().min_w_0().items_center().overflow_hidden().child(m.watch.input.clone()))
        .children(hint.map(|h| div().absolute().right(px(8.)).max_w(px(100.)).truncate().text_size(px(11.)).text_color(t.dim).child(h)));
    b = b.child(search);
    let items = p.visible();
    if items.is_empty() {
        b = b.child(div().px(px(2.)).py(px(4.)).text_size(px(11.5)).text_color(t.dim).child(format!("No project matches “{}”", p.query.trim())));
    } else {
        let mut pills = div()
            .id("monitor-pick-pills")
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(6.))
            .p(px(6.))
            .rounded(px(8.))
            .bg(t.fg.opacity(0.04))
            .max_h(px(124.))
            .overflow_y_scroll()
            .track_scroll(&m.watch.scroll);
        for item in items {
            let el = pill(p, item, t, None).on_click(cx.listener(move |m, _: &ClickEvent, _, cx| {
                if let Some(p) = m.watch.pick.as_mut() {
                    p.toggle(item);
                }
                changed(m, cx);
            }));
            pills = match item {
                // All is a switch, not a project: a thin rule sets it apart.
                Item::All => pills.child(div().flex().items_center().gap(px(6.)).child(el).child(div().w(px(1.)).h(px(18.)).bg(t.line))),
                Item::Project(_) => pills.child(el),
            };
        }
        b = b.child(pills);
    }
    if let Some(mode) = mode {
        let names = p.names();
        let none = p.none();
        let color = if none { t.need } else { t.dim };
        let text = match none {
            true => summary(names.as_deref()),
            false => format!("{} · {mode}", summary(names.as_deref())),
        };
        b = b.child(
            div().flex().items_start().gap(px(8.)).px(px(2.)).pb(px(2.)).min_h(px(32.)).text_size(px(11.5)).text_color(color).child(div().mt(px(2.)).child(Icon::Eye.el(12., color))).child(div().flex_1().child(text)),
        );
    }
    Some(b)
}

/// A pill: tick (an empty ring when off, so ticking never changes its width), name, count,
/// and HERE on the monitor's own project.
fn pill(p: &Pick, item: Item, t: &Theme, tip: Option<&str>) -> Stateful<Div> {
    let on = p.ticked(item);
    let (accent, soft) = (t.accent, t.accent_soft);
    let id = match item {
        Item::All => "monitor-pick-all".to_string(),
        Item::Project(i) => format!("monitor-pick-{}", p.projects[i].id),
    };
    let tick = if on { div().size(px(10.)).flex_none().child(Icon::Check.el(10., t.accent)) } else { div().size(px(10.)).flex_none().rounded_full().border_1().border_color(t.dim) };
    let label = p.label(item).to_string();
    let tip = match (tip, item) {
        (Some(tip), _) => tip.to_string(),
        (None, Item::All) => format!("{label}: every project, including new ones"),
        (None, Item::Project(_)) => label.clone(),
    };
    div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(13.))
        .border_1()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .when(on, |d| d.bg(soft).border_color(accent.opacity(0.4)).hover(move |s| s.bg(accent.opacity(0.24))))
        .when(!on, |d| d.border_color(t.line).hover(|s| s.bg(t.fg.opacity(0.06))))
        .tooltip(super::header::tip(tip))
        .child(tick)
        .child(match item {
            Item::All => label,
            Item::Project(_) => clip(&label),
        })
        .child(div().text_size(px(11.)).font_weight(FontWeight::NORMAL).text_color(t.dim).child(p.count(item).to_string()))
        .when(p.is_home(item), |d| {
            d.child(div().flex_none().pl(px(5.)).border_l_1().border_color(t.accent.opacity(0.35)).text_size(px(10.)).text_color(t.accent).child("HERE"))
        })
}

#[cfg(test)]
mod tests {
    use super::{Item, Pick, Proj, clip, names_of, offered, short, summary};
    use midna_proto::MonitorProjects;

    fn projects() -> Vec<Proj> {
        [("p_mid", "midna", 2), ("p_api", "api", 2), ("p_kass", "kass", 3), ("p_tb", "taskboard", 1)]
            .into_iter()
            .map(|(id, name, count)| Proj { id: id.into(), name: name.into(), count })
            .collect()
    }

    fn only(ids: &[&str]) -> MonitorProjects {
        MonitorProjects::Only(ids.iter().map(|s| s.to_string()).collect())
    }

    fn names(p: &Pick) -> Vec<&str> {
        p.projects.iter().map(|x| x.name.as_str()).collect()
    }

    #[test]
    fn only_projects_the_sidebar_shows_are_offered() {
        let all = MonitorProjects::All;
        assert!(offered(true, false, "p_tb", None, &all), "pinned");
        assert!(offered(false, true, "p_api", None, &all), "a terminal open in it");
        assert!(!offered(false, false, "p_cj", None, &all), "an agent's job folder with no terminal");
        assert!(offered(false, false, "p_cj", Some("p_cj"), &all), "the monitor's own project");
        assert!(offered(false, false, "p_cj", None, &only(&["p_cj"])), "already watched, so it can be unticked");
    }

    #[test]
    fn a_project_monitor_starts_folded_on_its_own_project() {
        let p = Pick::new("s1", Some("p_mid"), projects(), 9, &only(&["p_mid"]), true);
        assert!(p.folded());
        assert_eq!(p.count_text(), None);
        assert_eq!(names(&p), ["midna", "api", "kass", "taskboard"], "ticked first, then a–z");
        assert!(p.is_home(Item::Project(0)) && !p.is_home(Item::All));
        assert_eq!(p.all_label(), "All");
        // The popover never folds; the grant menu unfolds for good once asked.
        assert!(!Pick::new("s1", Some("p_mid"), projects(), 9, &only(&["p_mid"]), false).folded());
        let mut p = p;
        p.unfold();
        assert!(!p.folded());
        assert_eq!(p.count_text(), Some(("1 of 4".into(), false)));
    }

    #[test]
    fn at_the_root_all_is_ticked_and_named_root() {
        let p = Pick::new("s1", Some("root"), projects(), 9, &MonitorProjects::All, true);
        assert!(!p.folded() && p.ticked(Item::All) && p.is_home(Item::All));
        assert_eq!(p.all_label(), "Root (All)");
        assert_eq!(p.count_text(), Some(("all, incl. new".into(), false)));
        assert_eq!(p.watches(), MonitorProjects::All);
        assert_eq!(names(&p), ["api", "kass", "midna", "taskboard"]);
    }

    #[test]
    fn all_ticks_everything_and_off_puts_back_the_picks_before_it() {
        let mut p = Pick::new("s1", Some("p_mid"), projects(), 9, &only(&["p_mid", "p_kass"]), true);
        assert_eq!(names(&p), ["midna", "kass", "api", "taskboard"]);
        p.toggle(Item::All);
        assert_eq!(p.watches(), MonitorProjects::All);
        assert!((0..4).all(|i| p.ticked(Item::Project(i))));
        p.toggle(Item::All);
        assert_eq!(p.watches(), only(&["p_mid", "p_kass"]));
        // With no picks to go back to, All off leaves only the home project; at the root, nothing.
        let mut p = Pick::new("s1", Some("p_mid"), projects(), 9, &MonitorProjects::All, false);
        p.toggle(Item::All);
        assert_eq!(p.watches(), only(&["p_mid"]));
        let mut p = Pick::new("s1", None, projects(), 9, &MonitorProjects::All, false);
        p.toggle(Item::All);
        assert_eq!(p.watches(), only(&[]));
        assert!(p.none());
        assert_eq!(p.count_text(), Some(("nothing yet".into(), true)));
    }

    #[test]
    fn unticking_a_project_turns_all_off_and_ticking_every_one_turns_it_on() {
        let mut p = Pick::new("s1", Some("p_mid"), projects(), 9, &MonitorProjects::All, false);
        p.toggle(Item::Project(1));
        assert!(!p.ticked(Item::All));
        assert_eq!(p.count_text(), Some(("3 of 4".into(), false)));
        p.toggle(Item::Project(1));
        assert_eq!(p.watches(), MonitorProjects::All);
        // All off now goes back to the three from just before.
        p.toggle(Item::All);
        assert_eq!(p.count_text(), Some(("3 of 4".into(), false)));
        // Ticking a pill never moves the pills.
        let before = names(&p).join(",");
        p.toggle(Item::Project(3));
        assert_eq!(names(&p).join(","), before);
    }

    #[test]
    fn a_folded_pick_unfolds_for_good_once_it_changes() {
        let mut p = Pick::new("s1", Some("p_mid"), projects(), 9, &only(&["p_mid"]), true);
        p.toggle(Item::Project(1));
        p.toggle(Item::Project(1));
        assert!(!p.folded(), "back on the default, it stays open");
    }

    #[test]
    fn the_search_finds_projects_and_all_by_all_or_root() {
        let mut p = Pick::new("s1", Some("p_mid"), projects(), 9, &only(&["p_mid"]), false);
        assert_eq!(p.visible().len(), 5);
        assert_eq!(p.hint(), None);
        p.query = "a".into();
        assert_eq!(p.visible(), [Item::Project(0), Item::Project(1), Item::Project(2), Item::Project(3)], "one letter never finds All");
        assert_eq!(p.hint().as_deref(), Some("↵ unwatch midna"));
        p.query = "ka".into();
        assert_eq!(p.visible(), [Item::Project(2)]);
        assert_eq!(p.hint().as_deref(), Some("↵ watch kass"));
        assert!(p.enter());
        assert_eq!(p.watches(), only(&["p_mid", "p_kass"]));
        p.query = "al".into();
        assert_eq!(p.visible(), [Item::All]);
        assert_eq!(p.enter_target(), Some(Item::All));
        p.query = "ro".into();
        assert_eq!(p.visible(), [Item::All]);
        p.query = "zz".into();
        assert!(p.visible().is_empty() && !p.enter());
        p.query = "  ".into();
        assert!(!p.enter(), "Enter on an empty search changes nothing");
    }

    #[test]
    fn a_search_that_finds_a_project_and_all_acts_on_the_project() {
        let mut v = projects();
        v.push(Proj { id: "p_all".into(), name: "allspice".into(), count: 0 });
        let p = Pick { query: "all".into(), ..Pick::new("s1", Some("p_mid"), v, 9, &only(&["p_mid"]), false) };
        assert_eq!(p.visible().len(), 2);
        assert_eq!(p.hint().as_deref(), Some("↵ watch allspice"));
    }

    #[test]
    fn summaries_and_labels_put_the_home_project_first() {
        let all = [("p_mid", "midna"), ("p_api", "api"), ("p_kass", "kass"), ("p_tb", "taskboard"), ("p_x", "customer-pipeline-2")];
        let n = |w: &MonitorProjects| names_of(w, Some("p_mid"), all.iter().copied());
        assert_eq!(n(&MonitorProjects::All), None);
        assert_eq!(n(&only(&["p_api", "p_mid", "p_gone"])), Some(vec!["midna".to_string(), "api".to_string()]));
        assert_eq!(summary(None), "Watches every project");
        assert_eq!(summary(Some(&[])), "Watches nothing yet");
        assert_eq!(summary(n(&only(&["p_mid"])).as_deref()), "Watches only midna");
        assert_eq!(summary(n(&only(&["p_tb", "p_api", "p_mid"])).as_deref()), "Watches midna, api, taskboard");
        assert_eq!(summary(n(&only(&["p_tb", "p_api", "p_mid", "p_kass"])).as_deref()), "Watches midna, api and 2 more");
        assert_eq!(short(None), ("all".into(), None));
        assert_eq!(short(Some(&[])), ("nothing".into(), None));
        assert_eq!(short(n(&only(&["p_api", "p_mid", "p_kass"])).as_deref()), ("midna".into(), Some("+2".into())));
        assert_eq!(short(n(&only(&["p_x"])).as_deref()), ("customer…line-2".into(), None));
        assert_eq!(clip("fourteen-chars"), "fourteen-chars");
    }
}
