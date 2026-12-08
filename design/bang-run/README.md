# Run a ! command: design

Canvas: https://claude.ai/artifact/RsdBWMcCGPqat32XeGRBYs (goal G282).

**Chosen: C, icon-only.** Every `  ! <command>` line in an agent's current waiting turn gets a ▶ painted over its two-space indent (columns 0–1), always visible. Hovering the line bands it (from column 0, exact row height, both rows when it wraps) and fills the ▶. A plain click anywhere on the line types the command into the agent as the human and sends it (queued if the agent is busy); a drag still selects, and a click that only focuses the pane never runs. A short-delay hint after the command reads "Click to run · drag to select".

States: queued → ◷ in the ▶ cells and "queued · click to cancel" after the command; sent → ✓ and "sent 14:02" in green, the row goes inert ("Run again…" only in the menu, with a confirm). Once the agent moves on, older lines get a dim ▶ but still light up and run on a click.

Right-click: a header with the exact command that will be sent, then Run in this terminal (⇧⌘↩), Put in input, don't send (⌥⌘↩), Copy command (⌘C). The ⌘K palette gets the same two commands, acting on the newest live line.

Rebuild: `node <ultrahand>/shared/canvas/build.mjs --presets <ultrahand>/skills/desktop/references/presets.md --config config.json --screen c/screen.html --title "Run a ! command" --out design.html` (c/screen.html is generated from head.part + body.part + common.js + c.css + c.js). The A–C concepts are `index.html` / concepts.json.
