## Verdict

Both R1 and R2 are fixed. The pill fix brought in one new small problem, and nothing else in scope fails. This is a macOS desktop app on the canvas build (index.html), driven with real clicks and keys through drive.mjs. I covered Granting in the project and root states, and Live grant in the project and many states, at macbook 1440×900 and the 640×480 minimum. I also opened the root state's WATCHES submenu at snap-half 960×1080, mac-half 720×900, laptop-125 1536×864 and 2560×1440, in light. Dark mode was checked at 640×480, and 200% text in the many state. Blurred, the WATCHES area still reads as one search field over pills, with no new bright spot. The new thin rule after "All" separates it from the project pills without adding visual noise.

**R1 is fixed.** On Granting (project), ticking midna, api and kass, then All on, then All off brought back "Watches midna, api, kass · 3 of 9". The same thing on Live grant (project, and many with its 6 picks) restored the exact selection.

**R2 is fixed.** At the root, unticking api now reads "8 of 9", and the HERE badge hides while "Root (All)" is unticked. Ticking api again turns "Root (All)" back on, so the header reads "all, incl. new". The false "9 of 9" can no longer happen.

The fix also covers R3, R4 and R5 from the last review:
- Typing "t" or "ta" no longer matches "Root (All)".
- Typing "a" makes Enter act on api.
- "ro", "al" and "all" still find the All pill.
- The accessible name no longer calls the root "this tab's project".

`inspect` found no contrast or target-size problems in the WATCHES area at 640×480 in dark. The pills listed as covered are the scroll-capped pill area and the sidebar behind the popover, which were already there.

Counts: 0 Catastrophe, 0 Major, 1 Minor, 0 Cosmetic. The one problem (R1 below): after All has been turned back on by ticking every project by hand, unticking All restores an older saved selection instead of what the user just had.

## Findings

### R1 · 2 Minor · Unticking All can restore an old selection after All was re-ticked by hand
- **Element:** Granting › Monitor other tabs › WATCHES › "Root (All)" / "All" pill, root state, 1440×900, light (same code serves Live grant, where each tick applies at once)
- **Evidence:** Confirmed
- **Problem:** At the root, from nothing ticked: tick midna, tick Root (All), untick api (8 of 9), tick api again (All comes back on by itself), then untick Root (All). The grant drops to "Watches only midna". That is the selection saved before the first All click, not the full set the user had just built by hand. All's toggle(v) never clears m.prev when a project untick switches All off, and the automatic re-tick doesn't save m.prev again. On Live grant this would cut a grant from every project to one, at once and with no undo. It's a rare path, and the user can re-tick.
- **Principle:** User control and freedom: undoing an action should return to the state just before it [NNG-H3]; error prevention [NNG-H5]
- **Fix:** In toggle(k) for a project: when unticking a project turns Root off, set m.prev = null. When ticking a project makes every project ticked and Root turns on by itself, set m.prev = a copy of the ticks before that last tick, so unticking All returns to the 8-of-9 set the user just had. A simpler option is to set m.prev = null on any project toggle, so unticking All after hand ticks falls back to home only.

## What works

- R1: All on, then All off, puts back the exact earlier selection on Granting (midna, api, kass) and on Live grant (project, and many with 6 picks). The grant row and its accessible name update to match.
- R2: unticking a project at the root shows a true "8 of 9" and hides HERE on the unticked Root (All) pill. Ticking every project again turns All back on, so the header never shows a false "9 of 9".
- Search: All only matches "al"/"all" or "ro"/"root" from the start, and Enter prefers a project match, so typing "t", "ta" or "a" can no longer tick All by accident. Inside a project, "root" now finds the All pill (R4).
- The thin rule after All separates the scope switch from the project pills at every size tried, in light and dark, without adding clutter. GRANT items stay disabled when nothing is ticked.

## Not checked

- Live grant in the root state was not driven separately; its picker uses the same toggle and filter code as Granting root, which was driven.
- 200% text was only checked on Live grant in the many state at 640×480, with a query typed. snap-half, mac-half, laptop-125 and 2560×1440 got screenshots of Granting root in light only, without inspect.
- The thin rule beside All was only judged by eye; it is decorative, so no 1.4.11 contrast was computed for it.
- Screen-reader output: accessible names and aria-live text were read from the DOM, not heard in VoiceOver.
- Whether the real monitor grant matches the prototype's model of the root's own tabs, plus real devices and motion.
- The composition audit script was not run; composition was judged from screenshots, since the round only added a thin rule.
- The sidebar text that inspect lists as cut or covered sits under the open menu and popover, which was already the case. It is outside this round's scope.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
