## Verdict

This is a macOS desktop app. I reviewed the Granting screen in the project, root and many states at macbook 1440×900, laptop-125 1536×864, snap-half, mac-half, the 640×480 minimum and 2560×1440, in light and dark, at 100% and 200% text. I also looked at Live grant in all three states. The evidence is the canvas build, used with real clicks, wheel and keys, plus the HTML and fix-1.diff. **R1 is resolved.** The removed summary sentence is replaced by a quiet count beside the WATCHES label: "WATCHES · all, incl. new" at the root, "WATCHES · 6 of 40" in many, and nothing in the folded project state. It updates on every real pill click and on All / Only midna. It fits on one line at every size, at 200% text and in dark mode, and inspect found no contrast problem with it. The other fixes in the diff also hold. R2: when the menu really reopens (Esc, then Shift+F10), the pill area is back at scrollTop 0. R3: the folded pill is now a button that unfolds the picker and moves focus into the search field. R4: ArrowDown, ArrowUp and ArrowLeft leave the folded row correctly. R5: "+ Add" has a --dim border, #9aa2b3 on #1d2130 in dark. R6: + Add and the pill are both 26 px tall at 200% text. Live grant is unchanged and keeps its summary. Blurred, the submenu still reads WATCHES › IT ANSWERS › GRANT, and the count adds no visual weight. Counts: 0 Catastrophe, 0 Major, 3 Minor, 1 Cosmetic. Two of the Minors are outside this round's scope and only noted. The top remaining problem: the new count is inside a label marked aria-hidden, so screen-reader users lost the live summary the old status line gave them.

## Findings

### R1 · 2 Minor · The new WATCHES count is hidden from screen readers, so the old live summary has no accessible replacement
- **Element:** Granting › monitor submenu › WATCHES label (.mcap .wc), root and many states, every size and scheme
- **Evidence:** Confirmed
- **Problem:** The count ("· all, incl. new", "· 6 of 40") is inside <div class="mcap" aria-hidden="true">. The summary it replaces was role=status aria-live=polite, and it is now hidden in every ticked state. A screen-reader user can no longer hear what the menu will grant, or that the root watches projects added later, without visiting each of 40 pills.
- **Principle:** Info and relationships [WCAG-1.3.1]; status messages [WCAG-4.1.3]; visibility of system status [NNG-H1]
- **Fix:** Take aria-hidden off the WATCHES caption, or give the pill group aria-labelledby that points at it, so it reads "Watches, 6 of 40". Also mirror the count text into a visually hidden role=status span so changes are announced, as the old .psum was.

### R2 · 2 Minor · Outside scope: "Only midna" folds the picker and drops focus to the page
- **Element:** Granting › monitor submenu › WATCHES › All / Only midna button (.allb), many state, macbook 1440×900, light
- **Evidence:** Confirmed
- **Problem:** In many I clicked All, then Only midna. That leaves only the home project ticked, so collapsed() becomes true and the picker folds. The .allb button disappears while it has focus, and focus fell to body. A keyboard user has to tab back into the menu from the top of the page.
- **Principle:** Focus order: focus must not be lost when the focused control goes away [WCAG-2.4.3]
- **Fix:** After the picker folds, focus the folded "+ Add" button (pcol.querySelector('.addb').focus()), or the folded midna pill. Or don't fold while the picker is open: fold only on reopen, as the + flow does.

### R3 · 2 Minor · Outside scope: pill counts on ticked pills miss text contrast in dark
- **Element:** Granting › monitor submenu › WATCHES › ticked pills › count (.pc), root state, 640×480, dark (10 elements)
- **Evidence:** Confirmed
- **Problem:** The project count on a ticked pill is #9aa2b3 on the pill's #3c3b53 fill, 4.21:1, under the 4.5:1 minimum for its small size. This colour wasn't changed this round.
- **Principle:** Contrast minimum [WCAG-1.4.3]
- **Fix:** In dark, set .pill[aria-pressed=true] .pc to --fg at 0.8 opacity, or to a solid colour of about #b4bac8, for at least 5:1 on #3c3b53.

### R4 · 1 Cosmetic · The count is blank after + Add until a pill changes
- **Element:** Granting › monitor submenu › WATCHES label, project state, after + Add or a click on the folded pill
- **Evidence:** Confirmed
- **Problem:** Unfolding the picker calls drawCollapsed() and filter() but not render(). The label stays "WATCHES" with no count while 1 of 10 is ticked. After I ticked api and unticked it again, the same selection read "WATCHES · 1 of 10". The same state shows two different readouts.
- **Principle:** One fact, one place, consistently shown [SEC-7]; consistency [NNG-H4]
- **Fix:** In the unfold click handler, call opts.onCount with the current count (or call render()) after expanded = true, so the label reads "WATCHES · 1 of 10" as soon as the picker opens.

## What works

- R1's fix keeps the owner's "Remove this": no summary sentence comes back, and one short count by the WATCHES label covers the cases where it mattered ("all, incl. new" at the root, "N of 40" in many). It updates live with real clicks and fits on one line at 640×480 with 200% text.
- The folded row is now consistent: the pill and "+ Add" are both real buttons that unfold the picker and put focus in Find a project. Arrow keys move between them, ArrowDown goes to the checked IT ANSWERS radio, ArrowUp goes to the last GRANT item, and ArrowLeft goes back to Monitor other tabs.
- "+ Add" is now a labelled chip with a clear border (#535d6e on white, #9aa2b3 on #1d2130 in dark), and it matches the pill's height at 200% text.
- Reopening the menu shows the pill area from the top, so the ticked pills, which sort first, are in view. Live grant is untouched and keeps its summary line.

## Not checked

- Screen reader output: I inferred the aria-hidden and live-region gap in R1 from the markup and didn't hear it with VoiceOver.
- Clicking Monitor other tabs while the submenu is already open doesn't reopen it, so the scroll reset only applies to a real reopen (Esc, then right-click or Shift+F10). I treated that as correct.
- Real macOS menu behaviour, Retina rendering and motion.
- The laptop-125 and mac-half presets were checked only for label fit and the many-state scroll reset, not with a full inspect at each.
- Screens and states this round didn't touch (Live grant beyond confirming it is unchanged) and the sidebar issues inspect lists behind the menu, which belong to the static mock.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
