//! Monitor grants (the Monitor grant canvas, options B and C,
//! https://claude.ai/artifact/V8QTV2YcVeeSXXqjCkXkyY): a terminal whose agent may answer other
//! terminals' prompts and approvals, until a time or until it's revoked.
//!
//! A row's right-click menu grants one ("Monitor other tabs ›": what it answers, then for how
//! long), and so does ⌘K ("monitor 2am", `commands::monitor_rows`). A live grant gets a line of
//! its own on the row (an eye, the time left and what it answers) with Revoke always showing.
//! Granting and revoking are human-only calls; the app makes them as the human.
use crate::app::{MainWindow, Menu, refresh};
use crate::icons::Icon;
use crate::model::Session;
use crate::theme::Theme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use midna_proto::{MonitorGrant, MonitorProjects, MonitorScope, ROOT_PROJECT_ID, time};
use serde_json::{Value, json};

/// With less than this left, the row's grant line takes the needs-you colour.
const SOON_SECS: i64 = 15 * 60;

/// The grant `s` has in force at unix time `now`.
pub fn live(s: &Session, now: i64) -> Option<&MonitorGrant> {
    s.monitor_grant.as_ref().filter(|g| g.live_at(now))
}

/// What a grant answers, as the row says it.
pub fn scope_label(scope: MonitorScope) -> &'static str {
    match scope {
        MonitorScope::All => "prompts + approvals",
        MonitorScope::Prompts => "prompts",
        MonitorScope::Approvals => "approvals",
    }
}

/// "45m", "4h", "4h 52m", "2d 3h" (rounded up to the minute).
pub fn span(secs: i64) -> String {
    let mins = (secs.max(0) + 59) / 60;
    match (mins / 1440, mins % 1440 / 60, mins % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// The row's grant line ("4h 52m · prompts + approvals", "8m left · prompts" near its end,
/// "no end · approvals"), and whether it ends soon.
pub fn line_text(g: &MonitorGrant, now: i64) -> (String, bool) {
    let (time, soon) = time_text(g, now);
    (format!("{time} · {}", scope_label(g.scope)), soon)
}

/// The time a grant has left ("4h 52m", "8m left" near its end, "no end"), and whether it ends
/// soon.
pub fn time_text(g: &MonitorGrant, now: i64) -> (String, bool) {
    match g.until.as_deref().and_then(time::parse_rfc3339) {
        None => ("no end".into(), false),
        Some(t) if t - now < SOON_SECS => (format!("{} left", span(t - now)), true),
        Some(t) => (span(t - now), false),
    }
}

/// "10:08 PM" (local), with the weekday ("Wed 10:08 PM") when it's a day or more after `now`.
pub fn clock(t: i64, now: i64) -> String {
    clock_at(t, now, time::local_offset_at(t))
}

/// `clock` at `offset` seconds east of UTC.
pub fn clock_at(t: i64, now: i64, offset: i64) -> String {
    let (day, secs) = ((t + offset).div_euclid(86_400), (t + offset).rem_euclid(86_400));
    let (h, mi) = (secs / 3600, secs % 3600 / 60);
    let (h12, half) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    // 1 January 1970 was a Thursday.
    let wd = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(day + 4).rem_euclid(7) as usize];
    let day = if t - now >= 86_400 { format!("{wd} ") } else { String::new() };
    format!("{day}{h12}:{mi:02} {half}")
}

/// A typed end: a length from `now` ("8h", "90m", "1h30m", "2d") or a time of day ("2am",
/// "5:30pm", "17:30", "noon"), the next time the local clock reads it. `offset` is seconds
/// east of UTC.
pub fn parse_until(word: &str, now: i64, offset: i64) -> Option<i64> {
    if let Some(secs) = length(word) {
        return (secs > 0).then_some(now + secs);
    }
    let mins = midna_proto::keep_awake::parse_time(word).ok()?;
    let day = (now + offset).div_euclid(86_400) * 86_400 - offset;
    let t = day + i64::from(mins) * 60;
    Some(if t <= now { t + 86_400 } else { t })
}

/// What the grant menu's "Until…" field takes, as a unix time: a length ("90m", "1h 30m",
/// "2 hours", "in 45 min", "an hour") or a time of day ("5pm", "17:30", "noon", "tomorrow 9am"),
/// with "until", "for", "in" or "at" in front if you like. A time that has passed today is
/// tomorrow's.
pub fn parse_when(text: &str, now: i64, offset: i64) -> Option<i64> {
    let mut s = text.trim().to_ascii_lowercase();
    for lead in ["until ", "till ", "til ", "for ", "in ", "at "] {
        if let Some(rest) = s.strip_prefix(lead) {
            s = rest.trim_start().to_string();
        }
    }
    if let Some(rest) = s.strip_prefix("tomorrow") {
        let rest = rest.trim();
        let rest = rest.strip_prefix("at ").unwrap_or(rest);
        let mins = midna_proto::keep_awake::parse_time(rest).ok()?;
        let today = (now + offset).div_euclid(86_400) * 86_400 - offset;
        return Some(today + 86_400 + i64::from(mins) * 60);
    }
    for (a, one) in [("an ", "1"), ("a ", "1")] {
        if let Some(rest) = s.strip_prefix(a) {
            s = format!("{one}{rest}");
        }
    }
    let mut compact: String = s.split_whitespace().filter(|w| *w != "and").collect();
    for (word, unit) in [("hours", "h"), ("hour", "h"), ("hrs", "h"), ("hr", "h"), ("minutes", "m"), ("minute", "m"), ("mins", "m"), ("min", "m"), ("days", "d"), ("day", "d")] {
        compact = compact.replace(word, unit);
    }
    if compact.is_empty() {
        return None;
    }
    parse_until(&compact, now, offset).or_else(|| parse_until(&s, now, offset))
}

/// "8h", "90m", "1h30m", "2d" in seconds; None for anything else (a bare number is a time).
pub fn length(word: &str) -> Option<i64> {
    let (mut total, mut num, mut unit) = (0i64, String::new(), false);
    for c in word.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let secs = match c {
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => return None,
        };
        total += num.parse::<i64>().ok()? * secs;
        num.clear();
        unit = true;
    }
    (unit && num.is_empty()).then_some(total)
}

/// The params `session.monitor_grant` takes. Without `projects`, midnad picks the default
/// (the monitor's own project, or every project at the root).
pub fn grant_params(id: &str, scope: MonitorScope, until: Option<i64>, projects: Option<&MonitorProjects>) -> Value {
    let mut p = json!({"id": id, "scope": scope.as_str()});
    if let Some(t) = until {
        p["until"] = json!(time::format_unix(t));
    }
    if let Some(w) = projects {
        p["projects"] = json!(w);
    }
    p
}

/// What `s` watches: its live grant's projects, or the default a new grant gets.
pub fn watching(s: &Session, now: i64) -> MonitorProjects {
    match live(s, now) {
        Some(g) => g.projects.clone(),
        None => MonitorProjects::default_for(s.project_id.as_deref().unwrap_or(ROOT_PROJECT_ID)),
    }
}

/// The names `s`'s grant watches (its own project first), or `None` for every project.
pub fn watched_names(m: &MainWindow, s: &Session, g: &MonitorGrant) -> Option<Vec<String>> {
    super::monitor_pick::names_of(&g.projects, s.project_id.as_deref(), m.projects.iter().map(|p| (p.id.as_str(), p.name.as_str())))
}

/// Grant terminal `id` (the app is the human, so midnad takes it at once).
pub fn grant(m: &mut MainWindow, id: &str, scope: MonitorScope, until: Option<i64>, projects: Option<MonitorProjects>, cx: &mut Context<MainWindow>) {
    let name = m.sessions.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
    let what = match scope {
        MonitorScope::All => "other tabs".to_string(),
        s => format!("other tabs' {}", scope_label(s)),
    };
    let when = match until {
        Some(t) => format!("until {}", clock(t, time::now_unix())),
        None => "until you revoke it".into(),
    };
    m.rpc("session.monitor_grant", grant_params(id, scope, until, projects.as_ref()), cx, move |m, v, _, cx| {
        apply(m, &v);
        m.request_refresh(refresh::SESSIONS, cx);
        m.toast(format!("{name} can answer {what} {when}"), cx);
    });
}

/// End terminal `id`'s grant now.
pub fn revoke(m: &mut MainWindow, id: &str, cx: &mut Context<MainWindow>) {
    let name = m.sessions.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
    m.rpc("session.monitor_revoke", json!({"id": id}), cx, move |m, v, _, cx| {
        apply(m, &v);
        m.request_refresh(refresh::SESSIONS, cx);
        m.toast(format!("{name} can no longer answer other tabs"), cx);
    });
}

/// Show the session a grant or revoke returned now; the event's refresh confirms it.
pub fn apply(m: &mut MainWindow, v: &Value) {
    let Some(id) = v.get("id").and_then(Value::as_str) else {
        return;
    };
    let grant = v.get("monitor_grant").cloned().and_then(|g| serde_json::from_value(g).ok());
    if let Some(s) = m.sessions.iter_mut().find(|s| s.id == id) {
        s.monitor_grant = grant;
    }
}

/// The row's grant line: an eye, [what it watches ▾] (opens the WATCHES popover), the time
/// left, and Revoke.
pub fn row_line(m: &MainWindow, s: &Session, t: &Theme, cx: &mut Context<MainWindow>) -> Option<Div> {
    let now = time::now_unix();
    let g = live(s, now)?;
    let (text, soon) = time_text(g, now);
    let color = if soon { t.need } else { t.accent };
    let ends = match g.until.as_deref().and_then(time::parse_rfc3339) {
        Some(u) => format!("until {}", clock(u, now)),
        None => "until you revoke it".into(),
    };
    let names = watched_names(m, s, g);
    let none = names.as_ref().is_some_and(Vec::is_empty);
    let (label, more) = super::monitor_pick::short(names.as_deref());
    let tip = format!("{} · its agent can answer other tabs' {} {ends}", super::monitor_pick::summary(names.as_deref()), scope_label(g.scope));
    let open = m.menu == Menu::RowWatches(s.id.clone());
    let wcolor = if none { t.need } else { color };
    let hover = if none { t.need.opacity(0.12) } else { t.accent_soft };
    let (id, wid, soft, fg) = (s.id.clone(), s.id.clone(), t.accent_soft, t.fg);
    let watch = div()
        .id(SharedString::from(format!("row-monitor-watches-{}", s.id)))
        .flex()
        .flex_none()
        .max_w(px(150.))
        .min_w_0()
        .items_center()
        .gap(px(3.))
        .h(px(24.))
        .my(px(-4.))
        .pl(px(6.))
        .pr(px(5.))
        .rounded(px(6.))
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(wcolor)
        .when(open, |d| d.bg(hover))
        .hover(move |st| st.bg(hover))
        .when(!open, |d| d.tooltip(super::header::tip(tip.clone())))
        .child(div().min_w_0().truncate().child(label))
        .children(more.map(|n| div().flex_none().ml(px(3.)).child(n)))
        .child(div().flex_none().opacity(0.8).child(Icon::ChevronDown.el(9., wcolor)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |m, e: &ClickEvent, w, cx| {
            cx.stop_propagation();
            if m.menu == Menu::RowWatches(wid.clone()) {
                super::monitor_pick::closed(m, w, cx);
                m.menu = Menu::None;
            } else {
                let now = time::now_unix();
                let Some(s) = m.sessions.iter().find(|s| s.id == wid) else { return };
                let watching = watching(s, now);
                m.status_menu_at = e.position();
                m.menu = Menu::RowWatches(wid.clone());
                super::monitor_pick::open(m, &wid, &watching, false, w, cx);
            }
            cx.notify();
        }));
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(21.))
            .text_size(px(12.))
            .text_color(color)
            .child(Icon::Eye.el(12., color))
            .child(watch)
            .child(div().id(SharedString::from(format!("row-monitor-{}", s.id))).flex_none().whitespace_nowrap().tooltip(super::header::tip(tip)).child(text))
            .child(div().flex_1())
            .child(
                div()
                    .id(SharedString::from(format!("row-monitor-revoke-{}", s.id)))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(24.))
                    .px(px(8.))
                    .my(px(-4.))
                    .mr(px(-6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.dim)
                    .hover(move |st| st.bg(soft).text_color(fg))
                    .tooltip(super::header::tip("Revoke the monitor grant"))
                    .child("Revoke")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |m, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        revoke(m, &id, cx);
                    })),
            ),
    )
}

/// The popover a live grant's [label ▾] opens: the WATCHES picker, each tick applied to the
/// grant at once.
pub fn watches_popover(m: &MainWindow, s: &Session, t: &Theme, cx: &mut Context<MainWindow>) -> Option<impl IntoElement + use<>> {
    if m.menu != Menu::RowWatches(s.id.clone()) {
        return None;
    }
    let g = live(s, time::now_unix())?;
    let body = super::monitor_pick::body(m, t, Some(scope_label(g.scope)), cx)?;
    let pop = super::sidebar::menu_box(t)
        .occlude()
        .w(px(300.))
        .child(super::monitor_pick::caption(m, t, false))
        .child(body)
        .child(div().px(px(6.)).pt(px(6.)).pb(px(2.)).text_size(px(11.)).text_color(t.dim).child("Each tick applies to the live grant now."));
    let at = m.status_menu_at + point(px(-40.), px(16.));
    Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(pop)).with_priority(1))
}

/// Right-click on a row: its menu opens at the pointer (a second right-click closes it).
pub fn open_menu(m: &mut MainWindow, id: &str, at: Point<Pixels>, cx: &mut Context<MainWindow>) {
    let open = matches!(&m.menu, Menu::Row(x) | Menu::RowMonitor(x, _) | Menu::RowWatches(x) if x == id);
    m.status_menu_at = at;
    m.menu = if open { Menu::None } else { Menu::Row(id.to_string()) };
    cx.notify();
}

/// Item height in `sidebar::menu_item` (8px padding round 13px text), to line the submenu up
/// with "Monitor other tabs".
const ITEM_H: f32 = 33.;

/// The row's right-click menu: Rename, Move to background, Monitor other tabs ›, Revoke (while
/// a grant is live), the moves, Move to New Window and the other windows, and Close terminal. "Monitor other tabs" opens its submenu beside it.
pub fn row_menu(m: &MainWindow, s: &Session, t: &Theme, cx: &mut Context<MainWindow>) -> Option<impl IntoElement + use<>> {
    let sub = match &m.menu {
        Menu::Row(id) if *id == s.id => None,
        Menu::RowMonitor(id, scope) if *id == s.id => Some(*scope),
        _ => return None,
    };
    let now = time::now_unix();
    let granted = live(s, now).is_some();
    let id = s.id.clone();
    let mut list = super::sidebar::menu_box(t).occlude();
    let rid = id.clone();
    list = list.child(super::sidebar::menu_item(t, &format!("row-menu-rename-{id}"), "Rename", "", cx.listener(move |m, _: &ClickEvent, w, cx| {
        m.menu = Menu::None;
        crate::ui::rename::start(m, &rid, crate::ui::rename::At::Sidebar, w, cx);
    })));
    let (bid, bg) = (id.clone(), !s.background);
    list = list.child(super::sidebar::menu_item(t, &format!("row-menu-bg-{id}"), if bg { "Move to background" } else { "Move to foreground" }, "", cx.listener(move |m, _: &ClickEvent, _, cx| {
        m.menu = Menu::None;
        m.rpc("session.set_background", json!({"id": bid.clone(), "background": bg}), cx, |m: &mut MainWindow, _, _, cx| m.request_refresh(refresh::SESSIONS, cx));
        cx.notify();
    })));
    // A shell has no agent to answer with; a grant it already has can still be revoked.
    let mut row_of_monitor = None;
    if s.agent.is_some() {
        let (cid, hid, accent_soft) = (id.clone(), id.clone(), t.accent_soft);
        row_of_monitor = Some(2.);
        list = list.child(
            super::sidebar::menu_item(t, &format!("row-menu-monitor-{id}"), "Monitor other tabs", "›", cx.listener(move |m, _: &ClickEvent, w, cx| {
                if matches!(m.menu, Menu::RowMonitor(..)) {
                    super::monitor_pick::closed(m, w, cx);
                    m.menu = Menu::Row(cid.clone());
                } else {
                    open_submenu(m, &cid, w, cx);
                }
                cx.notify();
            }))
            .when(sub.is_some(), |d| d.bg(accent_soft))
            .on_hover(cx.listener(move |m, over: &bool, w, cx| {
                if *over && m.menu == Menu::Row(hid.clone()) {
                    open_submenu(m, &hid, w, cx);
                    cx.notify();
                }
            })),
        );
    }
    if granted {
        let vid = id.clone();
        list = list.child(super::sidebar::menu_item(t, &format!("row-menu-revoke-{id}"), "Revoke monitor grant", "", cx.listener(move |m, _: &ClickEvent, _, cx| {
            m.menu = Menu::None;
            revoke(m, &vid, cx);
            cx.notify();
        })));
    }
    // Moving it within its project without a drag (`ui::row_drag`): only the moves it can make.
    use crate::ui::row_drag::{Step, can_step, step};
    let moves = [
        (Step::Up, "up", "Move up", m.key_label("keys.move_terminal_up")),
        (Step::Down, "down", "Move down", m.key_label("keys.move_terminal_down")),
        (Step::Top, "top", "Move to top", String::new()),
        (Step::Bottom, "bottom", "Move to bottom", String::new()),
    ];
    for (to, key, label, hint) in moves.into_iter().filter(|mv| can_step(m, &id, mv.0)) {
        let mid = id.clone();
        list = list.child(super::sidebar::menu_item(t, &format!("row-menu-move-{key}-{id}"), label, &hint, cx.listener(move |m, _: &ClickEvent, _, cx| {
            m.menu = Menu::None;
            step(m, &mid, to, cx);
        })));
    }
    // To another window (`ui::window_move`); Undo in the toast there puts it back.
    use crate::ui::window_move::{Dest, send, targets};
    let nid = id.clone();
    list = list.child(sep(t)).child(super::sidebar::menu_item(t, &format!("row-menu-new-window-{id}"), "Move to New Window", &m.key_label("keys.move_to_new_window"), cx.listener(move |m, _: &ClickEvent, w, cx| {
        m.menu = Menu::None;
        let ids = crate::ui::window_move::moving(m, &nid);
        send(m, ids, Dest::New(None), w, cx);
    })));
    list = list.child(cap(t, "MOVE TO WINDOW"));
    let others = targets(m, s, cx);
    if others.is_empty() {
        list = list.child(div().px(px(10.)).py(px(8.)).text_color(t.dim).child("No other windows"));
    }
    for (i, (to, label)) in others.into_iter().enumerate() {
        let wid = id.clone();
        list = list.child(super::sidebar::menu_item(t, &format!("row-menu-window-{i}-{id}"), &label, "", cx.listener(move |m, _: &ClickEvent, w, cx| {
            m.menu = Menu::None;
            let ids = crate::ui::window_move::moving(m, &wid);
            send(m, ids, Dest::Window(to, None), w, cx);
        })));
    }
    let xid = id.clone();
    list = list.child(sep(t)).child(super::sidebar::menu_item(t, &format!("row-menu-close-{id}"), "Close terminal…", "", cx.listener(move |m, _: &ClickEvent, _, cx| {
        m.menu = Menu::None;
        crate::ui::row_close::toggle(m, &xid, cx);
        cx.notify();
    })));
    let side = sub.zip(row_of_monitor).map(|(scope, at)| submenu(m, s, scope, now, t, cx).mt(px(at * ITEM_H)));
    Some(deferred(anchored().position(m.status_menu_at).snap_to_window_with_margin(px(8.)).child(div().flex().items_start().gap(px(4.)).child(list).children(side))).with_priority(1))
}

/// Open "Monitor other tabs ›" for terminal `id`, its picker on what it watches now.
fn open_submenu(m: &mut MainWindow, id: &str, w: &mut Window, cx: &mut Context<MainWindow>) {
    let Some(s) = m.sessions.iter().find(|s| s.id == id) else { return };
    let watching = watching(s, time::now_unix());
    m.menu = Menu::RowMonitor(id.to_string(), MonitorScope::All);
    super::monitor_pick::open(m, id, &watching, true, w, cx);
}

/// "Monitor other tabs ›": which projects it watches, what it answers (choices kept while the
/// menu is open), then how long, each of which grants at once. Nothing watched, nothing grants.
fn submenu(m: &MainWindow, s: &Session, scope: MonitorScope, now: i64, t: &Theme, cx: &mut Context<MainWindow>) -> Div {
    let mut b = super::sidebar::menu_box(t).occlude().w(px(300.)).child(super::monitor_pick::caption(m, t, true));
    b = b.children(super::monitor_pick::body(m, t, None, cx));
    b = b.child(sep(t)).child(cap(t, "IT ANSWERS"));
    let none = m.watch.pick.as_ref().is_some_and(super::monitor_pick::Pick::none);
    for (sc, label) in [(MonitorScope::All, "Prompts and approvals"), (MonitorScope::Prompts, "Prompts only"), (MonitorScope::Approvals, "Approvals only")] {
        let id = s.id.clone();
        b = b.child(
            choice(t, &format!("row-monitor-scope-{}-{}", sc.as_str(), s.id), label, sc == scope).on_click(cx.listener(move |m, _: &ClickEvent, _, cx| {
                m.menu = Menu::RowMonitor(id.clone(), sc);
                cx.notify();
            })),
        );
    }
    b = b.child(sep(t)).child(cap(t, "GRANT"));
    let offset = time::local_offset_secs();
    let eight = parse_until("8am", now, offset).unwrap_or(now + 8 * 3600);
    let lengths: [(&str, String, Option<i64>); 4] = [
        ("For 1 hour", format!("until {}", clock(now + 3600, now)), Some(3600)),
        ("For 4 hours", format!("until {}", clock(now + 4 * 3600, now)), Some(4 * 3600)),
        ("Until 8 AM", span(eight - now), None),
        ("Until I revoke it", String::new(), None),
    ];
    for (n, (label, hint, secs)) in lengths.into_iter().enumerate() {
        let id = s.id.clone();
        let item = super::sidebar::menu_item(t, &format!("row-monitor-grant-{n}-{}", s.id), label, &hint, cx.listener(move |m, _: &ClickEvent, w, cx| {
            if m.watch.pick.as_ref().is_some_and(super::monitor_pick::Pick::none) {
                return;
            }
            let watches = m.watch.pick.as_ref().map(super::monitor_pick::Pick::watches);
            super::monitor_pick::closed(m, w, cx);
            m.menu = Menu::None;
            let now = time::now_unix();
            let until = match (n, secs) {
                (_, Some(secs)) => Some(now + secs),
                (2, None) => parse_until("8am", now, time::local_offset_secs()),
                _ => None,
            };
            grant(m, &id, scope, until, watches, cx);
            cx.notify();
        }));
        b = b.child(item.when(none, |d| d.opacity(0.45).cursor_default().tooltip(super::header::tip("Tick a project to watch first"))));
    }
    b.child(until_field(m, s, scope, now, none, t, cx))
}

/// "Until…": type a time or a length, see when it ends, ↩ grants.
fn until_field(m: &MainWindow, s: &Session, scope: MonitorScope, now: i64, none: bool, t: &Theme, cx: &mut Context<MainWindow>) -> Stateful<Div> {
    let text = m.watch.until.read(cx).text().to_string();
    let at = parse_when(&text, now, time::local_offset_secs());
    let hint = match at {
        Some(at) => Some((format!("{} · {}  {}", clock(at, now), span(at - now), midna_proto::wording::ENTER), false)),
        None if !text.trim().is_empty() => Some(("Try 5pm or 90m".to_string(), true)),
        None => None,
    };
    let (kid, cid) = (s.id.clone(), s.id.clone());
    let field = div()
        .relative()
        .flex()
        .items_center()
        .h(px(30.))
        .pl(px(10.))
        .pr(px(if hint.is_some() { 150. } else { 10. }))
        .rounded(px(7.))
        .border_1()
        .border_color(t.dim.opacity(0.75))
        .bg(t.bg.opacity(0.6))
        .text_size(px(12.5))
        .text_color(t.fg)
        .cursor_text()
        .on_mouse_down(MouseButton::Left, cx.listener(|m, _: &MouseDownEvent, w, cx| m.watch.until_focus.focus(w, cx)))
        .child(div().flex().flex_1().min_w_0().items_center().overflow_hidden().child(m.watch.until.clone()))
        .children(hint.map(|(h, bad)| {
            div()
                .id("row-monitor-until-hint")
                .absolute()
                .right(px(8.))
                .max_w(px(140.))
                .truncate()
                .text_size(px(11.5))
                .text_color(if bad { t.need } else { t.dim })
                .when(!bad, |d| d.cursor_pointer().hover(|s| s.text_color(t.fg)).on_click(cx.listener(move |m, _: &ClickEvent, w, cx| grant_typed(m, &cid, scope, w, cx))))
                .child(h)
        }));
    div()
        .id(SharedString::from(format!("row-monitor-grant-at-{}", s.id)))
        .key_context(crate::actions::overlay_context(crate::actions::Kind::Popover, crate::actions::overlay::MONITOR))
        .px(px(4.))
        .pt(px(4.))
        .pb(px(2.))
        .on_key_down(cx.listener(move |m, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "enter" {
                cx.stop_propagation();
                grant_typed(m, &kid, scope, w, cx);
            }
        }))
        .child(field)
        .when(none, |d| d.opacity(0.45).tooltip(super::header::tip("Tick a project to watch first")))
}

/// Grant until what the "Until…" field says; nothing while it doesn't read as a time.
fn grant_typed(m: &mut MainWindow, id: &str, scope: MonitorScope, w: &mut Window, cx: &mut Context<MainWindow>) {
    if m.watch.pick.as_ref().is_some_and(super::monitor_pick::Pick::none) {
        return;
    }
    let now = time::now_unix();
    let text = m.watch.until.read(cx).text().to_string();
    let Some(until) = parse_when(&text, now, time::local_offset_secs()) else { return };
    let watches = m.watch.pick.as_ref().map(super::monitor_pick::Pick::watches);
    super::monitor_pick::closed(m, w, cx);
    m.menu = Menu::None;
    grant(m, id, scope, Some(until), watches, cx);
    cx.notify();
}

/// A submenu caption ("IT ANSWERS").
fn cap(t: &Theme, text: &'static str) -> Div {
    div().px(px(10.)).pt(px(6.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.dim).child(text)
}

fn sep(t: &Theme) -> Div {
    div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(t.line)
}

/// A radio item: a check beside the one picked.
fn choice(t: &Theme, id: &str, label: &str, on: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|s| s.bg(t.accent_soft))
        .child(div().w(px(14.)).flex_none().when(on, |d| d.child(Icon::Check.el(14., t.accent))))
        .child(div().flex_1().child(label.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{clock_at, grant_params, line_text, live, parse_until, parse_when, span};
    use crate::model::Session;
    use midna_proto::{MonitorGrant, MonitorScope, time};
    use serde_json::json;

    // 2026-11-23T22:30:00Z
    const NOW: i64 = 1_795_473_000;

    fn grant(scope: MonitorScope, until: Option<i64>) -> MonitorGrant {
        MonitorGrant { scope, projects: Default::default(), granted_at: time::format_unix(NOW - 60), until: until.map(time::format_unix) }
    }

    #[test]
    fn spans_round_up_to_the_minute() {
        assert_eq!(span(30), "1m");
        assert_eq!(span(45 * 60), "45m");
        assert_eq!(span(4 * 3600), "4h");
        assert_eq!(span(4 * 3600 + 52 * 60 - 20), "4h 52m");
        assert_eq!(span(2 * 86_400 + 3 * 3600), "2d 3h");
        assert_eq!(span(-5), "0m");
    }

    #[test]
    fn the_row_line_says_time_left_and_what_it_answers() {
        assert_eq!(line_text(&grant(MonitorScope::All, Some(NOW + 4 * 3600 + 52 * 60)), NOW), ("4h 52m · prompts + approvals".into(), false));
        assert_eq!(line_text(&grant(MonitorScope::Prompts, Some(NOW + 8 * 60)), NOW), ("8m left · prompts".into(), true));
        assert_eq!(line_text(&grant(MonitorScope::Approvals, None), NOW), ("no end · approvals".into(), false));
    }

    #[test]
    fn only_a_grant_still_in_force_shows() {
        let mut s = Session { monitor_grant: Some(grant(MonitorScope::All, Some(NOW + 60))), ..Default::default() };
        assert!(live(&s, NOW).is_some());
        assert!(live(&s, NOW + 60).is_none());
        s.monitor_grant = None;
        assert!(live(&s, NOW).is_none());
    }

    #[test]
    fn typed_ends_are_lengths_or_the_next_time_the_clock_reads_it() {
        assert_eq!(parse_until("8h", NOW, 0), Some(NOW + 8 * 3600));
        assert_eq!(parse_until("90m", NOW, 0), Some(NOW + 90 * 60));
        assert_eq!(parse_until("1h30m", NOW, 0), Some(NOW + 5400));
        // 22:30 UTC: 2am is tomorrow; 11pm is in half an hour.
        assert_eq!(parse_until("2am", NOW, 0), time::parse_rfc3339("2026-11-24T02:00:00Z"));
        assert_eq!(parse_until("11pm", NOW, 0), time::parse_rfc3339("2026-11-23T23:00:00Z"));
        // UTC-7: it's 15:30 there, so 5pm is today.
        assert_eq!(parse_until("5pm", NOW, -7 * 3600), time::parse_rfc3339("2026-11-24T00:00:00Z"));
        for word in ["prompts", "approvals", "revoke", "fix", "0m", ""] {
            assert_eq!(parse_until(word, NOW, 0), None, "{word}");
        }
    }

    #[test]
    fn clock_labels_say_the_weekday_a_day_or_more_ahead() {
        assert_eq!(clock_at(NOW, NOW, 0), "10:30 PM");
        assert_eq!(clock_at(NOW + 3 * 3600 + 1800, NOW, 0), "2:00 AM");
        assert_eq!(clock_at(NOW + 13 * 3600 + 30 * 60, NOW, 0), "12:00 PM");
        // 2026-11-23 is a Monday.
        assert_eq!(clock_at(NOW + 86_400, NOW, 0), "Tue 10:30 PM");
        assert_eq!(clock_at(NOW, NOW, -7 * 3600), "3:30 PM");
    }

    #[test]
    fn the_until_field_reads_lengths_and_times() {
        // NOW is 2026-11-23 22:30 UTC; offset 0.
        assert_eq!(parse_when("90m", NOW, 0), Some(NOW + 5400));
        assert_eq!(parse_when("1h 30m", NOW, 0), Some(NOW + 5400));
        assert_eq!(parse_when("in 2 hours", NOW, 0), Some(NOW + 7200));
        assert_eq!(parse_when("for 45 min", NOW, 0), Some(NOW + 2700));
        assert_eq!(parse_when("an hour", NOW, 0), Some(NOW + 3600));
        assert_eq!(parse_when("1 hour and 15 minutes", NOW, 0), Some(NOW + 4500));
        assert_eq!(parse_when("2 days", NOW, 0), Some(NOW + 2 * 86_400));
        assert_eq!(parse_when("11pm", NOW, 0), Some(NOW + 1800));
        assert_eq!(parse_when("until 11:45 PM", NOW, 0), Some(NOW + 4500));
        assert_eq!(parse_when("at 5pm", NOW, 0), Some(NOW + 18 * 3600 + 1800));
        assert_eq!(parse_when("noon", NOW, 0), Some(NOW + 13 * 3600 + 1800));
        assert_eq!(parse_when("midnight", NOW, 0), Some(NOW + 3600 + 1800));
        assert_eq!(parse_when("tomorrow 9am", NOW, 0), Some(NOW + 10 * 3600 + 1800));
        assert_eq!(parse_when("tomorrow at 11pm", NOW, 0), Some(NOW + 86_400 + 1800));
        for bad in ["", "  ", "soon", "tomorrow", "0m", "25pm", "5 parsecs"] {
            assert_eq!(parse_when(bad, NOW, 0), None, "{bad}");
        }
    }

    #[test]
    fn grant_params_leave_out_until_for_no_end() {
        assert_eq!(grant_params("s1", MonitorScope::Prompts, None, None), json!({"id": "s1", "scope": "prompts"}));
        assert_eq!(grant_params("s1", MonitorScope::All, Some(NOW), None), json!({"id": "s1", "scope": "all", "until": "2026-11-23T22:30:00Z"}));
        let only = midna_proto::MonitorProjects::Only(vec!["p_a".into(), "p_b".into()]);
        assert_eq!(grant_params("s1", MonitorScope::All, None, Some(&only)), json!({"id": "s1", "scope": "all", "projects": ["p_a", "p_b"]}));
        assert_eq!(grant_params("s1", MonitorScope::All, None, Some(&midna_proto::MonitorProjects::All)), json!({"id": "s1", "scope": "all", "projects": "all"}));
    }
}
