# Brief: monitor tabs watch projects

## Requirements (owner's words)
"If I have a monitor tab open within a project, I want that monitor to only monitor tabs within
that project. If I have the monitor within the root, then it can manage everything. It would be
nice to tick projects on and off on the monitor tab too. The defaults would be what I just told you."

## Facts about Midna (the app, a macOS terminal for AI agents)
- A "monitor tab" is an agent terminal the human gave a *monitor grant*: its agent may answer
  other terminals' permission prompts and approvals, until a time or until revoked.
- Today's shipped design (keep it): right-click a terminal row → "Monitor other tabs ›" submenu with
  IT ANSWERS (Prompts and approvals / Prompts only / Approvals only, radio) and GRANT (For 1 hour,
  For 4 hours, Until 8 AM, Until I revoke it, Until a time…). A live grant gets its own third line on
  the row: eye icon, "4h 52m · prompts + approvals", and an always-visible "Revoke" button. The line
  turns amber (need colour) in its last 15 minutes.
- Sidebar: project groups with an uppercase dim heading (e.g. MIDNA) with a needs-you count badge
  and a "…" button; terminal rows below (status dot, bold name, agent icon on the right, coloured
  second line). Terminals opened outside any project ("root") show as rows with NO heading.
- "Tabs" means the sidebar rows; there is no horizontal tab strip. Never invent chrome.
- Real content to use: root rows: "scratch" (shell), "ops monitor" (agent ✳). Project MIDNA:
  "monitor" (agent ✳), "fix login redirect" (working · 12m), "migrate sessions table"
  (needs you: Allow `cargo test -p midnad`? · 3m). Project API: "server" (shell >_),
  "auth tokens" (agent, idle). Project TASKBOARD: "sync worker" (agent, working · 4m).
  Use "monitor" in MIDNA as the monitor for state `project`, and "ops monitor" at root for state
  `root`. Default ticks: in-project monitor watches only MIDNA; root monitor watches all projects
  (and root's own other rows).
- Midna UI rules: only real signals, icons for agent type, no inferred data. Section labels in a
  list never share a row title's style (small uppercase dim, with a rule or band). Controls should
  be quiet; one accent per section.

## Build
- Start from `design/monitor-grant/b/screen.html` (the shipped look: copy its CSS palette, sidebar
  row, menu, header and status bar exactly). Write `<your dir>/screen.html` following the screen
  contract in /Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.14.1/shared/canvas/README.md.
- The canvas config declares states `project` and `root` (use `data-show-state="project"` /
  `"root"` to switch where the monitor sits and its default ticks). Make 2 screens: (1) granting a
  monitor: where the defaults show and can be changed before granting, (2) a live grant: how it
  reads on the row and how you tick a project on/off afterwards (show it open/interactive; clicks
  should toggle ticks in the mock).
- Read /Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.14.1/skills/desktop/references/principles.md first.
- Keyboard reachable, visible focus, 24px min targets, light-dark() colours, rem text.
- Check it builds alone: `node /Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.14.1/shared/canvas/build.mjs --presets /Users/mrgnhnt96/.claude/plugins/cache/mrgnhnt96/ultrahand/0.14.1/skills/desktop/references/presets.md --config design/monitor-projects/config.json --screen <your screen.html> --title test --out <your dir>/test.html`, then delete test.html. Optionally screenshot with the plugin's shared/input/drive.mjs.
- Don't touch other files. Reply with a 3-line summary of what you drew.
