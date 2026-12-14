# Terminal-id links: design

Canvas: https://claude.ai/artifact/Dg6gyyvL3ufvTNBF4HsKhw (goal G352). Concepts A–C: https://claude.ai/artifact/FtzFymhqRUUH1Sow6pugNE (`explore/`).

**Chosen: A, the link card.** A terminal id in terminal text (8+ hex chars, or an agent's conversation id) is a link for any terminal that is open **or closed and still in its project's Summary** (kept `summary.keep_days`). Hovering it underlines it and shows the same bottom-right card URLs and files use (`terminal/link_preview.rs`): same size, header (terminal icon, "Terminal", the id in mono, ×), body, footer, held accent border, grace fade.

**Closed terminal card** (from its Summary record):
- Title: the terminal's name. Under it the grey **Closed** pill, then "5m ago by an agent · its turn had finished" (who closed it, and its state then).
- An app's panel when there is one (Taskboard: "T4252" and its badge as coloured text, not a filled pill, so Open again stays the one filled thing), subtitle under it.
- Facts, one line each with an icon: folder · branch; opened–closed · turns · cost · agent; links count and the first link titles.
- Last prompt, two lines max.
- Footer: **Open again** (primary; resumes it in its conversation, folder and project, like `summary resume`), **Show in Summary** (⌥⌘Y, record selected), **Copy id**. Quiet hint at the right while held: "⌘-click the id to open it again".
- States: loading ("Loading…" body, Open again disabled), opening ("Opening again…" flash, disabled), failed (Open again becomes a secondary "Try again"; the cause on its own line under the buttons in `err`).

**Open terminal card:** title = name, a status pill (working · 12m, in its status colour), agent · project, folder · branch, last prompt. Footer: **Go to terminal**, **Copy id**.

**This terminal's own id** (the terminal the id is printed in): a "This terminal" card: title = name as the terminal shows it, a status pill (done · 11:14 AM, in its status colour), agent · project, folder · branch, since-time · turns · cost so far, last prompt. Footer: **Copy id** and the quiet text "You're in this terminal" (no Go to terminal). Click or Return holds it; right-click or Shift+F10 gives Show details, Copy id (⌘C).

**Clicks:**
- Open id: plain click goes to that terminal (unchanged from today).
- Closed id: plain click holds its card (reopening starts the agent again, so it takes the button); ⌘-click opens it again directly.
- Right-click on an id: header "<name> · closed 5m ago", then Show details, Open again (⌘-click), Show in Summary (⌥⌘Y), Copy id (⌘C). Arrow keys move, Return runs, Esc closes.
- Keyboard: the ⌘K palette offers the same commands for the newest terminal id on screen.

**Sizes:** the card keeps the link card's 400–600 px width rule and is capped at 62% of the pane's height; its body scrolls, header and footer stay.

Rebuild: `node <ultrahand>/shared/canvas/build.mjs --presets <ultrahand>/skills/desktop/references/presets.md --config config.json --screen screen.html --title "Terminal-id links" --out index.html`. Review round 1: `rounds/1/review-1.md`.
