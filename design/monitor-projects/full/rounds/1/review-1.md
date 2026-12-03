## Verdict

This is a macOS desktop app (pointer and keyboard). I reviewed it at macbook 1440×900, laptop-125 1536×864, snap-half 960×1080, mac-half 720×900 and min-window 640×480, in light and dark, at 100% and 200% text, on both screens and in both states (project and root). The evidence is the built ultrahand canvas plus screen.html. I drove it with trusted mouse, keyboard and wheel input and measured it with inspect and the composition audit. The design does what the owner asked. A monitor in a project starts on its own project, marked "here". A root monitor starts with everything ticked. Projects can be ticked on and off before granting, inside the grant menu, and afterwards from the live row. Per LESSONS L3 and L4, the root entry is plain "Root", the projects are "<name> <count>" pills and there is a search field. First impression: the picker reads as organised. The search row, pills and summary line sit in one clear WATCHES group above the shipped IT ANSWERS and GRANT sections, and contrast passes everywhere except one state. Counts: 0 Catastrophe, 1 Major, 6 Minor, 1 Cosmetic. The top problem is the live grant line on the row. In the default window (≥900 wide) the line can't be read: the watches label shows "all pr…", 45 of its 65 px, and the time/mode text shrinks to "·…", 14 of 123 px. The line reads better in the narrowest window than in the widest.

## Findings

### R1 · 3 Major · Live grant line is truncated at every window ≥900 wide
- **Element:** Live grant › Sidebar › monitor row › grant line (watches button and mode text). macbook 1440×900, laptop-125, snap-half 960×1080; both states, light and dark
- **Evidence:** Confirmed
- **Problem:** The row's main readout of what the monitor watches is cut off. In the root state the label reads "all pr…" (scrollWidth 65, clientWidth 45). In both states "· prompts + approvals" shows as "·…" (14 of 123 px), and a two-project label such as "midna, api" truncates the same way. At 720 and 640 wide the narrow rule shortens it to "all" and drops the mode, so the line reads cleanly there. The larger window gives the worse result.
- **Principle:** Visibility of system status: the scope of a live grant must be readable at a glance [NNG-H1]. Narrowing keeps the order, and widening should never lose content [SCR-6].
- **Fix:** Apply the narrow rule at every width. Always render the short label ("all", "midna", "midna +2"), drop the ".t" mode text from the row and keep it in the tooltip and the popover. The line then reads "[all ▾] 4h 52m … Revoke" with no ellipsis. Concretely, remove the `@container (width < 900px)` guard on `.l3 .t {display:none}` and `.watch .ws/.wf`. If the mode text must stay, move it to its own fourth line, "prompts + approvals" in dim, at 0.75rem.

### R2 · 2 Minor · "Watches nothing" label fails text contrast
- **Element:** Live grant › monitor row › watches button, in its "nothing" state (all pills unticked), with the popover open. 1440×900, light
- **Evidence:** Confirmed
- **Problem:** The amber "nothing" label (#9A5300) on the button's expanded accent-soft fill (#D1CDE3) measures 3.74:1. This is the warning that the monitor is answering nothing, and it is the hardest text to read.
- **Principle:** Contrast (minimum) 4.5:1 for 12px text [WCAG-1.4.3]
- **Fix:** When `.watch.none` is expanded or hovered, use a need-tinted fill instead of accent-soft, e.g. `color-mix(in srgb, var(--need) 12%, transparent)`. #9A5300 on that fill over the #E6E9EF sidebar is about 5:1. Or darken the light-mode need colour to #7A4200 (about 5.3:1 on #D1CDE3).

### R3 · 2 Minor · Enter in an empty search silently unticks the home project
- **Element:** Granting and Live grant › project picker › Find a project field. Every size, both states
- **Evidence:** Confirmed
- **Problem:** Focus lands in the search field when the menu or popover opens. Pressing Enter with nothing typed toggles the first pill. In the project state that is midna (here), so the monitor stops watching its own project. On the live popover the change applies to the running grant at once. Driven: Esc to clear, then Enter, left "Watches only api" with midna unticked.
- **Principle:** Error prevention: no state change from a key whose result isn't visible [NNG-H5]. No surprises from input [WCAG-3.2.2].
- **Fix:** Only let Enter toggle when the query is non-empty (`if (input.value.trim() && v[0])`). With an empty query, Enter does nothing in the popover and moves focus to the first pill in the menu. Show the target as a hint while typing, e.g. a dim "↵ watch api" at the right end of the field.

### R4 · 2 Minor · Grant submenu is a role=menu without menu keyboard behaviour, and Tab leaves it while it is open
- **Element:** Granting › context menu and "Monitor other tabs" submenu. 1440×900, both states
- **Evidence:** Confirmed
- **Problem:** ArrowDown on "Prompts and approvals" did nothing; the menu items can only be reached with Tab. Tabbing past "Until a time…" moved focus out of the open menu to the next control on the page, and the menu stayed open behind it. The submenu also has role=menu but holds a text input and a group of toggle buttons, which aren't menu items, so a screen reader in menu mode may skip the WATCHES controls.
- **Principle:** Arrow keys move within menus, Esc closes them, and a menu keeps focus while open [MS-KBD] [desktop:APG-DIALOG]. Role and state are exposed correctly [WCAG-4.1.2].
- **Fix:** Make the submenu a non-modal `role=dialog` named "Monitor other tabs", with the radios in a `role=radiogroup` and the GRANT items in a `role=group` of buttons. Up/Down move within each group; Tab moves between search → pills → IT ANSWERS → GRANT and wraps inside the submenu; Esc closes and returns focus to the row. Or keep role=menu and render WATCHES as `menuitemcheckbox` items, with the search field outside the menu role.

### R5 · 2 Minor · GRANT, the step that finishes the task, drops below the fold, and with many projects there is no limit
- **Element:** Granting › Monitor other tabs submenu. min-window 640×480 at 100% and 200% text; any window under 640 tall
- **Evidence:** Confirmed
- **Problem:** At 640×480 the submenu is 556 px tall but only 436 px shows. "For 4 hours" is cut and the rest of GRANT needs a scroll; at 200% text even the IT ANSWERS items are below the fold. Below 640 high, the CSS also removes the pill area's height cap (`max-height:none`). With the large project list the owner expects, the WATCHES pills would push GRANT a full list's height down.
- **Principle:** Will users notice that the correct action is available? [NNG-CW]. Frequent in view, rare behind [SEC-8].
- **Fix:** Keep the pills capped at every height: 3 rows below 640 tall instead of none, so the pill area scrolls on its own and the submenu stays short. Or pin the GRANT group to the bottom of the submenu (`position: sticky; bottom: 0` with the --raised background and a top rule) so the commit is always visible while WATCHES and IT ANSWERS scroll.

### R6 · 2 Minor · Live popover covers the button that opened it at short heights and 200% text
- **Element:** Live grant › watches popover. min-window 640×480, 200% text, project state
- **Evidence:** Confirmed
- **Problem:** Placement clamps the popover to the top of the window, so it sits over its own anchor row. The watches button ("midna"), "4h 52m" and Revoke are all covered by pills. The label that should update as ticks change can't be seen, and Revoke can't be clicked until the popover closes.
- **Principle:** Visibility of system status [NNG-H1]. Content stays usable at 200% text [WCAG-1.4.4].
- **Fix:** When the popover doesn't fit below the row, open it beside the sidebar instead: left = sidebar right edge + 4px, top aligned to the row, like the grant submenu. Or flip it above the row. Either way, never let `top` go above the bottom of the anchor row; cap `max-height` at the space left and let the pill area scroll.

### R7 · 2 Minor · Live row label contradicts the grant just made
- **Element:** Granting → Live grant flow › live row watches button, project state
- **Evidence:** Confirmed
- **Problem:** I ticked api and infra, unticked midna and picked "For 4 hours". The toast read "Granted for 4 hours · watches api, infra", but the live row still showed "midna". The label only corrected itself after the popover was opened, so one fact shows two values.
- **Principle:** One fact, one place, and readouts tell the truth [SEC-7] [NNG-H1]
- **Fix:** Render the watches label from the shared model whenever the screen is shown: call the live picker's render or onChange in `canvas.onNavigate` and `onState`, and after a grant. The row then reads "api, infra" right after granting.

### R8 · 2 Minor · The many-projects case the owner raised isn't drawn
- **Element:** Both screens › project picker, data state "many projects"
- **Evidence:** Confirmed
- **Problem:** The owner's note was that the list "could be large". The canvas only has 10 pills, which wrap to 3–4 rows, so the pill-area scroll, the half-row peek, search on a long list and the menu height (R5) never appear. The "No project matches" message only appears after typing a query that matches nothing.
- **Principle:** Each data state, including many items, at the smallest and largest size [WCAG-1.4.10] [NNG-H1]
- **Fix:** Add a canvas state "many projects" with about 40 pills of mixed name lengths (including one 40-character name), opening with 6 ticked. Show the capped pill area scrolling with its half-row peek, and the search pre-filled with "ka" on a second view, so the owner can judge the scale case they asked about.

### R9 · 1 Cosmetic · Pill arrows move along the list, not between rows; picker icons stay small at 200% text
- **Element:** Both screens › project picker › pills, search icon, tick and eye glyphs
- **Evidence:** Confirmed
- **Problem:** In the wrapped pills, ArrowDown moved from api to infra on the same row, not to the pill below. The magnifier (13px), tick (10px) and eye (12px) don't scale with text, so at 200% they look tiny next to 24px labels.
- **Principle:** Arrows move within groups in the visible layout [MS-KBD]. Type and icons scale together [SCR-3].
- **Fix:** Map ArrowUp/Down to the pill in the previous or next visual row whose centre x is nearest (compare `offsetTop` and `offsetLeft`). Size the icons in em: `width: 1em; height: 1em` for the magnifier and eye, and 0.8em for the tick.

## What works

- The defaults match the owner's words exactly: a project monitor starts on midna with a "here" tag, and the root monitor starts with every pill ticked and "here" on Root. The "All" / "Only <home>" button resets either one in one click.
- LESSONS are honoured: the entry is plain "Root" (L3); the picker is search plus "<name> <count>" toggle pills (L4); WATCHES uses the existing menu caption style rather than row style (L1). The counts match the sidebar rows (midna 2 in the project state, 3 at the root, Root 2/1).
- The pills expose aria-pressed with full names ("api, 2 other tabs"), use a roving tabindex, show a visible focus ring, and announce changes through a polite status line ("Watches midna, api"). Text contrast passes everywhere else in light and dark mode, and all targets are ≥24px.
- Ticking projects in the grant menu doesn't close it and grants nothing until a GRANT item is picked. GRANT items are disabled while nothing is ticked, which prevents an empty grant.

## Not checked

- Screen reader output (VoiceOver): I only read the roles and names from the code.
- Real macOS menu behaviour. The mock menu doesn't close when you click outside it, and a left-click on the row opens it; both are prototype stubs, not part of the design.
- The live grant timer (it stays at "4h 52m" after a 4-hour grant), the amber last-15-minutes state and what Revoke does: all stubbed or not drawn.
- "Until a time…" picker, and the Prompts only / Approvals only effect on the live line.
- A real large project list (40+): not in the canvas; see R8.
- Presets outside the brief (laptop-hd, desktop-fhd, 2560×1440 max, short 1366×600) and browser page zoom on the canvas chrome. The canvas toolbar is review chrome and was excluded.
- Motion and animation.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
