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
- **Rule:** Controls painted over the terminal grid are icon-only (a ▶, not "▶ Run"), and a plain click on an agent's `! command` line runs it: the owner wants click-to-run, not ⌘-click. Keep the guards instead: only the agent's current waiting turn is live, a click that focuses the pane or ends a drag never runs, and older lines go dim but still run on a plain click (the owner rejected menu-only old lines).
- **Why:** The owner picked the always-there play button "but remove the 'Run' word, on hover I still want to see the cmd and click to run". The review flagged plain click as unsafe; the owner's call stands.
- **Applies to:** desktop
- **From:** the owner's pick on the Run a ! command canvas

## L3 · naming · 2026-12-03
- **Rule:** Terminals outside any project are "Root", never "Root tabs" or "root terminals", wherever a list names them beside projects. In a project picker the Root entry means everything: it reads "All" inside a project and "Root (All)" at the root, and there's no separate All button.
- **Why:** On the monitor project picker the owner said "Don't include 'tabs' in the name", then "Rename this to "All" if we aren't in the root. When in the root, append "(All)"".
- **Applies to:** all
- **From:** the owner's note on the Monitor: which projects it watches canvas

## L4 · pickers · 2026-12-03
- **Rule:** A list of the owner's projects can grow long: give it a search field at the top and show the projects as toggle pills ("<name> <count>"), not one checkbox row each.
- **Why:** "This list could be large, based on the number of projects, can we have a search bar at the top? and can we represent these as pills?"
- **Applies to:** desktop
- **From:** the owner's note on the Monitor: which projects it watches canvas

## L5 · layout · 2026-12-03
- **Rule:** Ticking or unticking a pill, chip or row never changes its size or moves anything around it: reserve the tick's space (an empty ring when off), and put warnings in a line that's already there instead of adding one.
- **Why:** On the monitor project picker the owner said "This adjusts positioning when I select, which makes the UX a bit jarring".
- **Applies to:** desktop
- **From:** the owner's note on the Monitor: which projects it watches canvas

## L6 · drag · 2026-12-03
- **Rule:** A drag that runs past the edge of its list, project or window holds the furthest place in that direction; it never snaps back to where it started. Only an exit that means something else (out the side of the window = new window) changes the outcome, and auto-scroll carries a long list toward the edge being held.
- **Why:** On the drag-to-reorder canvas the owner said "When my mouse goes off screen, the position returns back to the original position and it should just be the furthest extent in that direction."
- **Applies to:** desktop
- **From:** the owner's note on the Drag a terminal within its project canvas

## L7 · menus · 2026-12-07
- **Rule:** An item's menu shows what the owner can act on (a preview, name, location, type, size) and never explains plumbing ("Claude reads it from this path"). Anything Midna turns into a chip must still be editable as text, and an automatic fold needs a rule the owner can see happen, not a guess about when they're done.
- **Why:** On the file-path chip the owner asked "Can we show a preview here?", "We don't care about the 'claude reads it from this path'", "There is no way to edit the path" and "How do you know that I am done with it?"
- **Applies to:** desktop
- **From:** the owner's notes on the File paths in an agent's prompt canvas

## L8 · scrubbing · 2026-12-18
- **Rule:** On anything with a timeline, a click and drag on the whole-clip overview scrubs the playhead across everything, at every zoom. It's never a strip that only pans, or one that does nothing at Fit.
- **Why:** The overview strip only moved the zoom window, so at Fit a drag did nothing. The owner said "I should be able to click and drag to slowly scrub across everything."
- **Applies to:** desktop
- **From:** the owner's note on the Audio in the attach sheet canvas
