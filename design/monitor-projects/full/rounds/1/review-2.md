## Verdict

R1 is resolved. This is a macOS desktop app (pointer and keyboard), and I reviewed the built ultrahand canvas. I drove it with trusted input and measured it with inspect at macbook 1440×900, laptop-125 1536×864, snap-half 960×1080, mac-half 720×900, the 640×480 minimum and the 2560×1440 maximum. I checked the project, root and many states, light and dark, at 100% and 200% text. On Live grant, the grant line always uses the short label now ("all", "midna", "midna +5", "Root +8"), and the mode text has moved into the button's tooltip, its accessible name and the popover summary. The label's scrollWidth equals its clientWidth at every preset and state (for example root at 1440: 14/14 px; many at 1440: 55/55 px). The time "4h 52m" is never cut, and the line now reads the same at the widest and narrowest windows. In the many state at 640×480, GRANT stays pinned at the bottom of the Granting submenu with the pills capped at about three rows. No text-contrast issues showed in light or dark. First impression: the sidebar still reads as organised, with the grant line a quiet third line under the monitor's name. Two smaller problems remain, both caused by this fix: 0 Catastrophe, 0 Major, 2 Minor. The worse one: at 720 wide and below, any label longer than "all" pushes Revoke onto a second line. Ticking a pill changes the row's height, but the open popover doesn't move with it, so it covers Revoke.

## Findings

### R1 · 2 Minor · At medium widths Revoke wraps to a second line, and after a tick the open popover covers it
- **Element:** Live grant › Sidebar › monitor row › grant line (Revoke) and watches popover. mac-half 720×900 and 640×480; project, root and many states; light and dark
- **Evidence:** Confirmed
- **Problem:** At 720 wide the line holds "all 4h 52m Revoke" on one row, but "midna", "midna +5" and "Root +8" push Revoke onto a second line (the line grows from 14 to 32 px). The popover is placed only when it opens or the filter changes, not when a tick changes the label. In the root state at 720, unticking api changed the label to "Root +8" and the row's bottom moved from 283 to 301 px. The popover stayed at top 282, and inspect reports Revoke covered by the popover. Going the other way (Only midna → All), the row shrinks and leaves an 18 px gap above the popover. The control that ends the grant disappears while you edit it, and the row jumps with each tick.
- **Principle:** Visibility of system status: the grant's own controls stay visible while you edit it [NNG-H1]. Narrowing keeps the order, and sections don't reshuffle as values change [SCR-6].
- **Fix:** Re-place the popover whenever the label changes: call place() from the picker's onChange as well as onLayout, or put a ResizeObserver on the row. Also stop the height jump: in `@container screen (width < 900px)`, give `.l3 .rv` `flex-basis:100%; text-align:right` so Revoke always sits on its own second line at medium widths, whatever the label says. Or drop the visible time at that width ("4h 52m" stays in the tooltip), so "[midna +5 ▾] Revoke" fits on one 159 px line.

### R2 · 2 Minor · A long project name still truncates the row label and hides its "+N" count
- **Element:** Live grant › Sidebar › monitor row › watches button label. Every width, most visible in the many state (e.g. customer-onboarding-analytics-pipeline-2)
- **Evidence:** Confirmed
- **Problem:** The short label is "<first name> +N" in one span with an ellipsis. With customer-onboarding-analytics-pipeline-2 as the only tick, the label shows "customer-o…" at 720 (80 of 253 px) and "custome…" at 1440 (65 of 253 px). Because the "+N" sits at the end of the same span, it is the first thing cut, so a monitor watching a long-named project plus others looks as if it watches one. A monitor inside any project whose name is longer than about 12 characters (email-templates, terraform-modules, karabiner-config) starts this way, because the home project is always listed first. The full text is in the tooltip and the accessible name, so it can be recovered with a hover.
- **Principle:** Visibility of system status: the scope of the live grant is readable at a glance [NNG-H1]. Recognition rather than recall [NNG-H6].
- **Fix:** Split the label into `<span class="wl">name</span><span class="wn">+N</span>`, with `.wn {flex:none}`, so only the name ellipsizes and the count always shows. Also cap the name at about 14 characters in shortLabel with a middle ellipsis ("customer…line-2 +1"), so the start and end of the name both stay recognisable.

## What works

- The R1 fix does what it set out to do: one short label at every width, no ellipsis on any of the built-in labels at any preset (1440, 1536, 960, 720, 640, 2560), and the mode moved to the tooltip, the accessible name ("Watches only midna · prompts + approvals · 4h 52m left, change") and the popover summary, so nothing is lost.
- The line keeps the same order at every width, [watches ▾] time … Revoke, and at 200% text it wraps cleanly with Revoke right-aligned instead of truncating.
- The many state now exists, as the last review asked (40 pills, a 40-character name, a pre-filled "ka" search with a "↵ watch kafka-bridge" hint). At 640×480 the Granting submenu caps the pills and keeps GRANT pinned and visible.
- The status-bar terminal count follows the state (20 → 58), so the many state agrees with itself.

## Not checked

- Earlier findings R2–R9 from review-1: the brief scoped this round to R1. The diff also changes the submenu roles, the Enter behaviour, the popover placement and arrow navigation, and I didn't re-verify those beyond what the screens above showed.
- Laptop-125 and snap-half were measured only in the root state. Project and many were measured at macbook, mac-half and 640×480.
- Dark mode and 200% text were each measured at one size only: dark at 1440 (Live grant, root) and 640×480 (many state), 200% text at 1440 (Live grant, project).
- Screen reader output (VoiceOver) for the new title and aria-label on the watches button: I only read them from the DOM.
- Tooltip timing and whether the native title tooltip can be reached without a pointer (keyboard users get the accessible name but no visible tooltip).
- The live timer, Revoke's behaviour and the 'Until a time…' picker are stubbed in the prototype.
- Real macOS rendering and system font metrics: label widths were measured in headless Chrome.
- The 'Canvas problem' banner in the shots came from my own mistyped screen id ('granting' rather than 'grant'). It's review chrome, not part of the design.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
