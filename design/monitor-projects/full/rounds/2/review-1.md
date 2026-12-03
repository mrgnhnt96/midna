## Verdict

This is a macOS desktop app. I reviewed the canvas build of the Granting screen (states project, root and many) and the Live grant screen (project) at macbook 1440×900, laptop-125 1536×864, snap-half 960×1080, mac-half 720×900 and the 640×480 minimum, in light and dark, at 100% and 200% text. I drove it with real clicks, keys and wheel. The round does what the owner asked. A project monitor now opens folded to one "midna 2 HERE" pill and a +. The + opens the search and the full pill list and puts focus in the field. The pill area is capped at about 3.5 rows and scrolls. The "Watches only midna" line is gone. Blurred, the submenu still reads as three ordered sections: WATCHES, IT ANSWERS, GRANT. The folded state makes it calmer than round 1, not busier. Counts: 0 Catastrophe, 1 Major, 4 Minor, 1 Cosmetic. The top problem: the summary line was removed in every state with something ticked, not only the "Watches only midna" case. At the root, "Watches every project" (which means including projects added later) is now hidden. With many projects ticked, nothing on screen says what the menu will grant once the ticked pills scroll out of view. And because the pill area keeps its scroll position when the menu reopens, that does happen (R2).

## Findings

### R1 · 3 Major · Summary removed in every state, not just the one the owner flagged
- **Element:** Granting › monitor submenu › WATCHES › summary line (.psum), root and many states, every size, both schemes
- **Evidence:** Confirmed
- **Problem:** noSummary hides the summary whenever at least one project is ticked. At the root, the hidden text is "Watches every project". That line is the only thing telling "all ticked, including projects added later" apart from "these ten projects". In many, the ticked set can run past the 3.5-row cap. Then nothing tells you what For 1 hour / For 4 hours will grant before you pick one.
- **Principle:** Visibility of system status: show the state an action will commit before it is committed [NNG-H1]; recognition rather than recall [NNG-H6]
- **Fix:** Hide the summary only where the owner asked: in the folded project state, where the pill already says "midna". Keep it in every other state, as round 1 did. Or replace it with a short count beside the WATCHES label ("WATCHES · 6 of 40", or "WATCHES · all, incl. new" at the root) in --dim 0.6875rem uppercase. That keeps one quiet readout without bringing the sentence back.

### R2 · 2 Minor · Pill area keeps its old scroll position when the menu reopens, so the ticked pills are out of view
- **Element:** Granting › submenu › WATCHES › pills (.pills), many state, at laptop-125 1536×864 and 640×480
- **Evidence:** Confirmed
- **Problem:** I wheeled the pill area to its end (scrollTop 502 of 614) and then reopened the submenu by right-click › Monitor other tabs. The area reopened still at 502, showing only the unticked tail (zig-playground, Root). The ticked pills, which sort first on reopen, sat above the fold. With the summary also hidden (R1), the menu looks as if it watches nothing it shows.
- **Principle:** Visibility of system status [NNG-H1]; the round's own note says the pills "re-sort the next time the menu opens", which only helps if the ticked ones are in view
- **Fix:** In reopen(), set box.scrollTop = 0 after build(), so the first row (home, then the other ticked pills) is in view each time the menu opens.

### R3 · 2 Minor · The folded pill looks and hovers like a toggle but does nothing, and a click takes focus out of the menu
- **Element:** Granting › submenu › WATCHES › folded "midna 2 HERE" pill (.pcol .pill), project state, all sizes
- **Evidence:** Confirmed
- **Problem:** The folded pill has the same ticked styling as the real toggle pills. It also gets a hover fill (.pcol .pill:hover → --accent-soft). A real click on it did nothing: the picker stayed folded, and focus went to the stage (main#uh-stage) instead of staying in the submenu. People who want to untick midna or change projects will click the pill first.
- **Principle:** One look per role: no non-control that looks clickable [SEC-4]; consistency [NNG-H4]; focus order [WCAG-2.4.3]
- **Fix:** Make the folded pill a real control that unfolds the picker, the same as +: a button with aria-expanded=false and aria-label "midna, this tab's project. Change projects". Or keep it static: drop the .pcol .pill:hover rule, keep cursor: default, and stop pointerdown on it from moving focus out of the menu.

### R4 · 2 Minor · Arrow keys don't move off the + button
- **Element:** Granting › submenu › WATCHES › + (Add projects), project state, folded
- **Evidence:** Confirmed
- **Problem:** When the submenu opens folded, focus lands on +. ArrowDown and ArrowUp left focus on +, and ArrowLeft didn't go back to the parent menu. Only Tab moves on. Unfolded, ArrowDown from the search field goes into the pills, so the folded state breaks the menu's keyboard model.
- **Principle:** Arrow keys move within menus; arrows and Left/Esc behave as in a submenu [MS-KBD] [desktop:APG-DIALOG]
- **Fix:** Handle keys on .addb: ArrowDown focuses the first IT ANSWERS radio (the checked one), ArrowUp wraps to the last GRANT item, ArrowLeft closes the submenu and returns focus to "Monitor other tabs", and Enter/Space unfold the picker as they do now.

### R5 · 2 Minor · The + is hard to spot, and its outline disappears in dark mode
- **Element:** Granting › submenu › WATCHES › + (Add projects), project state, all presets, strongest in dark
- **Evidence:** Confirmed
- **Problem:** The + is now the only way to watch more projects, but it is a 26 px circle with a 1 px dashed --line border. That border is #d3d8e0 on #ffffff (1.4:1) in light and #282d3b on #1d2130 (about 1.2:1) in dark. At 83% canvas zoom only a small grey glyph shows. People looking to add a project may not see it.
- **Principle:** Recognition rather than recall: options visible [NNG-H6]; component boundaries at 3:1 make the control recognisable [WCAG-1.4.11]
- **Fix:** Make it a labelled chip in the pill style: "+ Add" with min-height 26px, padding 3px 10px, border 1px solid var(--dim) (light #535d6e on white, 6.5:1). Or keep the circle and give it a solid --dim border, with title and aria-label kept as "Add projects".

### R6 · 1 Cosmetic · The + doesn't grow with text size
- **Element:** Granting › submenu › WATCHES › + (Add projects), 640×480, 200% text
- **Evidence:** Confirmed
- **Problem:** At 200% text the + glyph is 30 px inside a fixed 26×26 circle, next to a 37 px pill. The glyph spills below the circle and the two controls no longer line up.
- **Principle:** Containers grow with text [WCAG-1.4.4]; alignment [SCR-4]
- **Fix:** Size .addb in text units: width and height max(26px, 0.9rem + 8px), the same value .pills uses for its row height, with border-radius 50%.

## What works

- Folding to one "midna HERE" pill plus + makes the common case (a monitor watching its own project) much calmer. The blurred submenu reads WATCHES › IT ANSWERS › GRANT, and the folded state adds no chrome.
- The + is easy to use: the click lands (hit true, 26 CSS px target, passes 2.5.8), the picker unfolds, focus goes into Find a project, and keyboard Space does the same. When the menu opens folded, focus starts on + instead of a hidden field.
- The 3.5-row cap holds at every preset and at 200% text (150 px). The scroller scrolls by wheel, sits in a subtle tinted tray, and the peeking row shows there is more.
- Root and many states are correctly left unfolded (collapsed() requires a non-Root home with only that project ticked), and reopening folds the picker again. Lesson L4 (search field plus pills) is still followed.
- Live grant keeps its summary line, which is right: the owner's "Remove this" note was on the Granting screen only.

## Not checked

- Screen reader output: I didn't hear how the role=img folded pill, the + button, or the live summary (now hidden in most states) are announced.
- Scroll chaining at short heights (pre-existing from round 1): at 640×480 the submenu itself scrolls (521 of 436 px), but wheeling over the capped pills at their end didn't move it, because of overscroll-behavior: contain on .pills. That leaves IT ANSWERS reachable only by wheeling elsewhere in the submenu. I'm noting it rather than rating it, since the rule didn't change this round.
- The peek is smaller than the note says: with the new 6 px padding, about 10 of the 26 px fourth row shows (~38%), not half. I'm noting it rather than rating it.
- No way to fold the picker again after pressing + (it refolds only on reopen). I'm noting it for the owner to decide.
- Real macOS menu behaviour (whether Escape or clicking outside closes the submenu in the shipped app). The canvas renders the menu statically per state.
- Live grant root and many states, and every preset other than the ones named: not driven, as they're outside this round's change except for the shared pill styling.
- Real devices, Retina rendering and motion.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
