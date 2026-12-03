## Verdict

macOS desktop app, reviewed on the canvas build with real input (drive.mjs). I checked the Granting and Live grant screens in the project, root and many states, at macbook 1440×900 and at the 640×480 minimum, in light and dark. Round 3 did what the owner asked: the Root pill reads "Root (All)" at the root and "All" inside a project, the separate All/Only button is gone, and the pill row is simpler for it. On the blurred view the WATCHES area still reads as one search field over a set of pills, with no new bright spot. The trouble is that "All" now looks like one more project pill (name plus count) but acts as a bulk command, and that changes what ticking means. Unticking All throws away a custom selection. A typed search plus Enter can hit All by accident. Unticking any one project also quietly stops watching the root's own tabs, while the header reads "9 of 9". `inspect` found no new contrast, target or clipping problems in what the round changed. Counts: 0 Catastrophe, 2 Major, 2 Minor, 1 Cosmetic. Top problem: on the Live grant, where each tick applies at once, clicking All on and then off replaces a hand-picked set (midna, api, kass) with "midna" only, and there is no undo.

## Findings

### R1 · 3 Major · Unticking All throws away the user's own selection
- **Element:** Live grant › WATCHES popover › "All" pill (project and many states), also Granting › Monitor other tabs › WATCHES; 640×480 and 1440×900, light and dark
- **Evidence:** Confirmed
- **Problem:** On the Live grant I ticked midna, api and kass ("midna+2"), clicked All ("all"), then clicked All again: the grant became "Watches only midna", not midna, api and kass. A pill looks like an on/off toggle, so people expect clicking it twice to undo itself. Here it wipes their selection, and on the Live grant that change applies at once with no undo. At the root, unticking "Root (All)" leaves nothing ticked at all.
- **Principle:** User control and freedom: an action that looks reversible must be reversible [NNG-H3]; error prevention [NNG-H5]; one look per role, since a bulk command shouldn't look like an item toggle [SEC-4]
- **Fix:** In toggle('Root'), save the ticks before turning All on (m.prevTicks = copy of m.ticks) and put them back when All is turned off. Fall back to home only (or nothing at the root) when nothing was saved. Also make All look different from the project pills: put it in front of them with a 12px gap or a thin divider, and drop the bare "19" count, or write it as "All · 19 tabs", so it reads as a scope switch rather than another project.

### R2 · 3 Major · Unticking one project also drops the root's tabs, and the header then says "9 of 9"
- **Element:** Granting › Monitor other tabs › WATCHES header and the "Root (All)" pill, root state, 1440×900
- **Evidence:** Confirmed
- **Problem:** At the root, unticking api also unticks "Root (All)", so the monitor stops watching its own root tabs too, with no message saying so. Ticking api again brings back every project, but not the root tabs. The header then reads "WATCHES · 9 of 9" and the pill still shows HERE while it is unticked. To a reader, "9 of 9" means everything is watched, but the root's tabs and any projects added later are not. The root's own tabs also can't be watched on their own any more: they come only with All.
- **Principle:** Visibility of system status: readouts must be true [NNG-H1]; one fact, one place, with no copies that disagree [SEC-7]; no surprises [WCAG-3.2.2]
- **Fix:** Split the meaning. Keep "All" (and "Root (All)") for every project including new ones, and track the root's own tabs as a separate tick that unticking a project doesn't clear. When every project is ticked one by one, either tick All on again or make the header read "9 projects, not new ones" instead of "9 of 9". If the owner wants All to be the only route to the root's tabs, say it in the summary when it drops: "No longer watching Root's own tabs".

### R3 · 2 Minor · Typing a query and pressing Enter can tick or untick All
- **Element:** Granting › WATCHES › Find a project, many state (also project and root states), 1440×900
- **Evidence:** Confirmed
- **Problem:** The All pill is now always first, and Enter acts on the first match. In the many state, typing "al" showed "↵ watch All". Enter switched the grant to every project, and a second Enter dropped it to "1 of 39", losing the 6 projects that had been picked. At the root, any query containing r, o, t, a or l (for example "t" while typing "taskboard") matches "Root (All)" first.
- **Principle:** Error prevention [NNG-H5]; user control and freedom [NNG-H3]
- **Fix:** Leave the All pill out of the search, or at least out of Enter's first match: filter on project names only, and show All only when the field is empty. If All must stay searchable, match only from the start of a word ("all", "root"), never from a substring.

### R4 · 2 Minor · Inside a project, searching "root" finds nothing
- **Element:** Granting › WATCHES › Find a project, project state, 1440×900
- **Evidence:** Confirmed
- **Problem:** Inside a project the Root pill is named "All", and the search only matches that label. Typing "root" shows "No project matches “root”", even though the sidebar and the owner's own naming (LESSONS L3) call those terminals "Root".
- **Principle:** Match between the system and the real world [NNG-H2]; recognition rather than recall [NNG-H6]; LESSONS L3
- **Fix:** Search the pill's data-k as well as its label (match if either contains the query), so "root" finds the All pill. Its hint can read "↵ watch All (includes Root)".

### R5 · 1 Cosmetic · "Root (All)" is announced as "this tab’s project" and shows HERE when unticked
- **Element:** Granting › WATCHES › "Root (All)" pill, root state
- **Evidence:** Confirmed
- **Problem:** Its accessible name ends "…including new ones, this tab’s project", but the root isn't a project. The HERE badge stays on the pill after a project untick has turned it off, so it suggests the monitor's own place is still watched. The code comment in order() still says "Root always last", though All now sorts first.
- **Principle:** Accessible name matches meaning [WCAG-4.1.2]; match between the system and the real world [NNG-H2]
- **Fix:** For k === 'Root', change the suffix to ", where this tab runs", or drop it, and hide the HERE badge while the pill is unticked. Change the comment to "All always first".

## What works

- The owner's request is done exactly: the pill reads "Root (All)" at the root and "All" inside a project, and the round's note says what it means.
- Taking out the separate All/Only button leaves the search row as one field and lowers the pill area's control count.
- The new label shows up everywhere it should: the search hint ("↵ watch All"), the accessible name, the title tooltip and the empty-search message.
- `inspect` found no contrast, target-size, clipping or overlap problems in the WATCHES area in light or dark at 1440×900 or 640×480.

## Not checked

- Presets laptop-125, snap-half and mac-half, and 2560×1440: only macbook and the 640×480 minimum were driven. The round changes only the label and the pill logic, so layout risk is low but not checked.
- 200% text with the longer "Root (All) 19 HERE" pill.
- Screen-reader output: aria-label and aria-live text were read from the DOM, not heard in VoiceOver.
- Live grant root and many states were not clicked through separately. The pill logic is shared and was checked on Granting root and many and on Live grant project.
- Real-device behaviour, and whether the app's real monitor grant counts the root's own tabs the way the prototype's model does.
- The composition audit script wasn't run; composition was judged from screenshots.
- The sidebar clipping and covering that inspect listed is the scrolled list behind the menus. It is outside this round's scope and wasn't reviewed.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
