# Needs you: redesign concept

You are designing ONE concept of a redesigned "Needs you" screen for Midna, a macOS terminal
app (Rust/GPUI) built for running AI coding agents. Build it as an ultrahand desktop canvas
screen: read `/Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.15.0/skills/desktop/references/principles.md`
and the screen contract in `/Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.15.0/shared/canvas/README.md`,
then write `screen.html` in this concept's folder. Do not build index.html or publish anything.
Do not read other folders under design/needs-you/.

## What the owner said
"I HATE how this screen works: its clunky, weird, feels bad, and doesn't make any sense. Go redesign it."

## The screen today (facts, from the code and a screenshot)
- Opened with ⌘J or the sidebar's "2 need you" pill, or by clicking a sidebar row whose
  second line says "Question · 1m". It replaces the terminal pane; the sidebar stays.
- Layout today: a ~400px list column ("Needs you 2", "Back esc", filter chips All / Approvals 1 /
  Blocked 1, rows with a truncated bold title + "Policy approval · root" or
  "Blocked · taskboard › T3676 Design Today page widgets", a footer of key hints) and a
  detail column (kind badge + where, then the item's whole title as a 22px bold heading,
  then a Why/Request grid, a terminal excerpt for permission prompts, and the action
  buttons pinned to the very bottom of the window).
- What goes wrong in the screenshot: an agent asked a multiple-choice question (A/B/C) as a
  "blocked" item. The entire question became a 6-line bold heading. The only buttons were
  "I've done it", "Dismiss" and "Open terminal": you cannot actually answer the question
  here, so you have to leave for the terminal anyway. Buttons sit ~800px below the text.
  The filter chips each hold 1 item. The same item shows in three places (pill, sidebar row,
  list). Key hints repeat in the footer and on the buttons. The terminal excerpt (when
  present) is often just the empty input prompt and status line, which tells you nothing.

## What the app can do (real capabilities; don't invent others)
- Item kinds: Policy approval, Permission prompt (agent tool permission: approve once /
  always / deny), Webhook session, Blocked (agent is stuck and asks the human something,
  free text), Note, Failed exit (Restart / Dismiss), Rule removal, Secret needed,
  Run command (agent asks you to run exact command lines: Run / Deny), Setting change,
  Pairing, Nearby share.
- Agent question (Claude's AskUserQuestion): structured `question.text`, `header`
  (short tab label like "Layout"), `options[]` with `label` + `description`, `multi_select`.
  Midna CAN answer these from outside the terminal (session.answer_question with option
  indexes or free "other" text).
- A Blocked item is free text; Midna can type into the agent's terminal (session input), so
  a "Reply" that sends text to that agent is a real, buildable action. Mark it as a
  proposal in a small note on the canvas.
- Approvals: approve once, approve always (adds a rule), deny. Same-request approvals from
  several terminals can be approved together ("Approve all 3 once", ⌘⇧↩).
- Keys today: approve ⌘↩, deny ⌘⌫, next ⌘J, open terminal ⌘O, back Esc.
- Each item has: where (project › terminal, or "root"), age, asked-by, optionally the last
  lines of its terminal screen.

## Real content
State `two` (default) has exactly these two items:
1. Policy approval · root · 1h · local only. Title "Taskboard Dev wants to add commands to the
   link menu". Detail: "Approving lets Taskboard Dev's link menu items run these, with the
   clicked link's text in place of $1 and the like:" then the command
   `'/Users/mrgnhnt96/Applications/Taskboard Dev.app/Contents/MacOS/tb' focus $1 --port 18792`
   then "Until then they stay hidden; its open and copy items work already. It asks again
   whenever these change." Request: `links.actions.approve Taskboard Dev`.
2. Blocked · taskboard › T3676 Design Today page widgets · 1m. Text: "Which layout should
   the final Today-page widget design build on? A: Rail cards, full cards under the right
   rail's built-in cards, moved by dragging or the card menu (up, down, top, main column).
   B: Widget band, compact number and sparkline tiles in a band under the day,
   right-aligned, where a tile opens in place to its chart and list and tiles reorder
   left/right. C: Arrange mode, widgets look like built-in cards and land at the bottom of
   the rail, with an Arrange mode that lets any card, built-in or widget, move between
   columns." (It's free text, not structured options; you may show it more readably, e.g.
   detecting the "A: … B: … C:" pattern into a list, and let the human reply "A"/"B"/"C"
   or free text.)
State `many` adds: a Permission prompt in midna › "Stale generated tabs monitor" (Claude
wants `Bash(cargo test -p midnad --lib agent_work::)`, terminal tail shows the ⏺ Bash line),
the same permission prompt from midna › "project drag" (bulk-approvable), a Failed exit in
wholesale-command-station › "LLM chat messages" (`npm run dev` exited 1, tail shows the error),
and a structured agent question in midna › "Needs-you item identifiers" (header "IDs",
text "How should needs-you items be identified in the CLI?", options: "Short hash" — "n_93b4ac,
as today"; "Per-day counter" — "N1, N2… reset at midnight"; "Slug from title" —
"taskboard-dev-link-menu"). State `empty`: nothing waiting; say so and offer the way back.

## Theme (Midna Twilight dark / Daylight light) and the real UI
No THEME.md. Copy the CSS custom properties, sidebar row styles, menu styles and status bar
from `/Users/mrgnhnt96/Development/rust/midna/design/monitor-projects/a/screen.html` (lines
1-80): --bg, --panel, --raised, --line, --fg, --dim, --accent, --need, --ok, --work, --term
(add --err: light-dark(#B42318, #F2716B)). Draw the real sidebar from the screenshot: a
"2 need you ⌘J" pill at the top, projects MIDNA (Stale generated tabs moni… +6 −0, project
drag +6 −0, T3682 Build lift-and-g… +147 −124, Needs-you item identifiers +6 −0), TASKBOARD
with badge 1 (Monitoring task on taskboard, Custom widgets for Today tab, GitHub issues
search, T3676 Design Today page widgets with second line "Question · 1m" in --need, T3677
Widget runner, history and tb…), collapsed RANDOM, DA_HUNTS, WHOLESALE-COMMAND-STATION (LLM
chat messages +4 −0), ULTRAHAND (New release), then SUMMARIES 21, BACKGROUND 5, a TODAY
card (417 agent turns, 340 messages sent, $302.20 spent) and Triggers / Rules / Settings.
Rows: status dot, name, agent icon ✳. Never invent chrome Midna doesn't have (no horizontal
tab strip, no right-side panels unless your position needs one).
Project lessons (must follow): section labels in a list are small uppercase dim text at the
row's leading edge, never row-title style; ticking/selecting never resizes or moves things;
terminals outside a project are "Root" (not "root tabs").
Non-negotiables: tokens only, text in rem, hit areas ≥24px, 4.5:1 text contrast in both
schemes, visible focus, keyboard works, right-click context menu on items, no alert/confirm.
Window: min 640×480, max 2560×1440; design at the macbook preset (1440×900) first, but it
must not break at 640×480. Use `@container screen` queries. States via `data-show-state`.
Build: one key screen plus one transition (e.g. after answering, the next item arrives).

## Your position
One focused card: No list column: one card at reading width, sized to its content, with the ask as readable text, its answer controls right under it, and the terminal's last lines below; a thin queue strip on top shows what's left

Write /Users/mrgnhnt96/Development/rust/midna/design/needs-you/b/screen.html.
