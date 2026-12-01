# Review brief: running an agent's `!` command line in Midna

Design: ../../design.html (a canvas; one screen "Claude asks you to run a command"; states: at rest, pointer over the line, right-click, command wraps to 2 rows, ran, agent busy/queued).

App: Midna, a native macOS terminal app (Rust/GPUI). Twilight dark and Daylight light themes. Sidebar of terminal rows on the left, terminal pane on the right. The pane is a real terminal grid: text sits in fixed monospace cells and cannot be moved or reflowed by the app; anything the app adds is painted over the grid.

Scope: ONLY the `! <command>` line and what's drawn on it (the ▶ button, the band, the tooltip, the right-click menu, the ✓/⋯ marks). The rest of the window is a stand-in for the real app and out of scope. The agent's own input box at the bottom is drawn by the agent (Claude Code), not by Midna.

What it does: Claude Code agents sometimes ask the human to run a command themselves by printing a line `  ! <command>` (two spaces of indent; typing `!` then a command in Claude Code runs it as a shell command and adds the output to the conversation). Midna recognises such lines in an agent's output and paints a small ▶ over the two-space indent, always visible. Hovering anywhere on the line paints a band across it and fills the ▶. A click anywhere on the line (or on the ▶) types the command into the agent's input and sends it; a drag still selects text as usual. If the agent is busy, it is queued and sent when the agent stops; the ▶ becomes ⋯ (click to cancel). Once sent, the ▶ becomes ✓. Right-click offers Run in this terminal, Put in input don't send, Copy command. A command that wraps onto two rows is one command; the band covers both rows. The ▶'s visual size is under 24px but the whole line is the click target.

Check: whether the ▶ reads as a run control without a word, legibility and contrast of ▶, band and marks in both schemes, whether click-to-run on the line is discoverable and safe against accidental clicks (e.g. clicking to focus the pane), alignment with the monospace grid, the ran/queued states, keyboard access, and 200% text.

Don't edit anything.
