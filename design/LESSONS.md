# Design lessons

What this project's owner has taught the ultrahand skills. Every skill reads this before
it starts. Format: ultrahand `shared/learning/README.md`.

## L1 · lists · 2026-11-09
- **Rule:** A section label inside a list (time dividers, group headers) must never share a row title's size, weight, colour or start edge. Make it a different kind of text: small uppercase in `dim`, starting at the row's leading edge (the status dot), not the name column, with a rule or band behind it.
- **Why:** In the Summary list a "Last hour 3" label in the row-name style read as just another terminal row ("looks just like the title of a tab. Very confusing").
- **Applies to:** all
- **From:** the owner's correction on the Summary time dividers canvas

## Plugin feedback
- 2026-11-09 · desktop step 3 + review checklist · no rule that structural labels (section headers) must differ in kind from item titles; review pushed headings toward row style ("--fg semibold") and passed it · open

## L2 · terminal overlays · 2026-12-01
- **Rule:** Controls painted over the terminal grid are icon-only (a ▶, not "▶ Run"), and a plain click on an agent's `! command` line runs it: the owner wants click-to-run, not ⌘-click. Keep the guards instead: only the agent's current waiting turn is live, a click that focuses the pane or ends a drag never runs, and older lines go dim and run only from the menu.
- **Why:** The owner picked the always-there play button "but remove the 'Run' word, on hover I still want to see the cmd and click to run". The review flagged plain click as unsafe; the owner's call stands.
- **Applies to:** desktop
- **From:** the owner's pick on the Run a ! command canvas
