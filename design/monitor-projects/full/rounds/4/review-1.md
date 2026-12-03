## Verdict

macOS desktop app, reviewed on the ultrahand canvas build with trusted mouse input. I measured layout instead of judging it from screenshots. Sizes: macbook 1440×900 (light, at Fit and 100% zoom), snap-half 960×1080 (dark, 200% text) and the 640×480 minimum window (light). States: project, root and many on Granting, and project on Live grant. Scope is round-4.diff: the tick (.pt) and the HERE tag on the All pill now use visibility:hidden instead of display:none, so they keep their space. The owner's complaint is fixed. I recorded every visible pill's x, y and width before and after real clicks: ticking, unticking, All on, All off, unticking the last pill and re-ticking. Across every state, both screens and all three sizes, no pill moved or changed width by even 1px. The submenu's top and width didn't move either. The blurred view still reads as before: menu, then WATCHES with its pill tray, then IT ANSWERS, then GRANT pinned at the bottom. The fix leaves two side effects. The worst one: at the root, an unticked "Root (All)" pill now ends in a blank tail where the hidden HERE tag sits. Its trailing gap is 51px against 11px on every other pill, so the pill looks broken. Counts: 0 Catastrophe, 0 Major, 2 Minor (one of them outside scope), 2 Cosmetic.

## Findings

### R1 · 2 Minor · Unticked "Root (All)" pill keeps an empty tail where HERE is hidden
- **Element:** Granting › Monitor submenu › WATCHES pills › "Root (All)" pill, root state, when unticked (e.g. after unticking api). Seen at 1440×900 light and 960×1080 dark/200%. The same rule applies on Live grant › root.
- **Evidence:** Confirmed
- **Problem:** The pill now has 24px before its name and 51px of blank space after its count; every other pill ends 11px after its count. It looks like a pill with missing text. It is also the only pill whose HERE marker disappears when unticked: in the project state, the unticked "midna" pill keeps its HERE. So whether "here" shows depends on the tick, not on where the tab runs.
- **Principle:** Consistency and standards: the same marker means the same thing everywhere [NNG-H4]. Every element earns its place, and no visible empty space without a role [NNG-H8] [SCR-5].
- **Fix:** Delete `.pill[data-all][aria-pressed="false"] .here { visibility: hidden; }` (screen.html line 125) so HERE always shows on the home pill, as it already does on "midna" in the project state. Its width then never changes and the gap means something. If HERE must only show when ticked, move it out of the pill's flow instead (position:absolute in a fixed-width slot with padding-right reserved), so an unticked pill doesn't show a blank box.

### R2 · 2 Minor · Count on a hovered, ticked pill falls to 4.15:1 (outside scope, noticed)
- **Element:** Granting › WATCHES pills › any ticked pill's count (.pc) while hovered, light scheme, 640×480 (the pointer was still on "infra 1" after the click)
- **Evidence:** Confirmed
- **Problem:** Right after you tick a pill, the pointer is still on it, and its count (#535D6E on the hover fill #D2C8E1) drops below AA. That is exactly the moment you read the count. This comes from the existing :hover rule, not from this round's diff.
- **Principle:** Contrast (minimum): text at least 4.5:1 [WCAG-1.4.3]
- **Fix:** Add `.pill[aria-pressed="true"]:hover .pc { color: light-dark(#454D5C, #B4BAC8); }`, which gives about 5.3:1 on #D2C8E1. Or lighten the pressed:hover fill from 24% to 18% accent and re-measure.

### R3 · 1 Cosmetic · Off pills read lopsided: 24px before the name, 11px after the count
- **Element:** Granting and Live grant › WATCHES pills › every unticked pill, all states and sizes. Most visible in dark at snap-half, where "api 2" floats right of its row's start edge.
- **Evidence:** Confirmed
- **Problem:** The hidden tick keeps a 10px slot plus a 5px gap, so an unticked pill's label sits visibly off-centre. In a wrapped row that mixes ticked and unticked pills, the labels don't share a start rhythm, and in dark mode (where the pill border is faint) an unticked label looks indented for no reason.
- **Principle:** Alignment: elements share edges [SCR-4]. Everything shown has a role [SCR-5].
- **Fix:** Give the reserved slot a meaning instead of leaving it blank. When the pill is off, draw an empty 10px circle there (1px border in --dim, at least 3:1 against the tray). When it is on, show the filled tick. Width stays fixed, the slot reads as a toggle indicator, and the on/off state no longer leans on the fill colour. Alternatively, keep it blank but trim the left padding to 6px so the off-pill gaps become 19px and 11px.

### R4 · 1 Cosmetic · Content below the pills still jumps as the summary line changes
- **Element:** Live grant › watches popover, project state, macbook 1440×900: the popover grows from 174 to 185 screen px when the summary wraps to two lines (ticking infra) and shrinks back (All on). Also Granting › submenu, project state: "Watches nothing yet" appears below the pills when the last tick is removed, adding about 19px and pushing IT ANSWERS and GRANT down.
- **Evidence:** Confirmed
- **Problem:** The pills stay still now, but the popover's bottom edge and the sections below the tray still shift on some ticks. That is a smaller version of the jumpiness the owner complained about.
- **Principle:** Consistency of layout during interaction, so the user stays in control and nothing moves unexpectedly [NNG-H3] [NNG-H4].
- **Fix:** On Live grant, give the summary line `min-height: 2lh` (or clamp it to one line with an ellipsis and the full text in the title attribute). On Granting, reserve the warning row's height: keep `.psum` in flow with `visibility: hidden` when something is ticked, instead of switching it to the screen-reader-only class, or show the warning in the WATCHES caption, which is already there.

## What works

- The fix does what the owner asked. Every pill's x, y and width stayed exactly the same through every tick, untick and All toggle, in all three states, on both screens and at all three sizes.
- Pills keep their order while you tick and only re-sort when the menu reopens, so a pill never moves away from the pointer.
- At the 640×480 minimum, the submenu stays pinned at the top and scrolls inside itself, so the warning line appearing never shifts the pills.
- The WATCHES caption count ("7 of 39", "all, incl. new") changes inside a fixed 300px submenu without moving anything.

## Not checked

- Presets laptop-125 and mac-half, and the 2560×1440 maximum: I measured macbook, snap-half and 640×480 only.
- Ticking with the keyboard (Space/Enter on a focused pill, Enter in search). I used mouse clicks only, though the same render path runs either way.
- Live grant in the root and many states with real clicks, and Live grant at 640×480 (popover placed beside the sidebar).
- Any transition or animation on ticking: motion isn't captured by measurement.
- Screen-reader output for the reserved, hidden tick and HERE tag. Both are aria-hidden or inside a labelled button, so I didn't verify them with VoiceOver.
- Real macOS rendering (fonts, subpixel widths); this was headless Chrome.
- Pre-existing and outside scope: the unticked pill border is barely visible in dark mode (#282D3B on about #252937). I didn't rate it, because the label identifies the control.
- One reviewer misses problems that others catch, so a second reviewer or a short usability test with the owner ticking several projects would still be worth doing [NNG-HE].
