## Verdict

Midna is a macOS desktop app driven by pointer and keyboard. I reviewed the `! <command>` line on the ultrahand canvas (design.html) at 1440×900 (large) and 640×480 (minimum window), in Twilight dark and Daylight light, at 100% and 200% text, in all six states. I used real hover, Tab, Enter and right-click, and measured contrast and sizes with `inspect`. The rest of the window is a stand-in and I didn't judge it. First impression: the line is quiet and well organised. At rest the small tinted ▶ chip is the only addition. On hover the band and the filled ▶ make the line clearly read as one actionable thing. In context, ▶ reads as "run" without a word. The band and the command text pass contrast in both schemes, and the ▶ glyph measures about 6.6–6.9:1 against its chip. The main problem is safety, not legibility. The whole pane-wide row is a plain-click target that immediately sends an agent-written shell command, with no confirmation and no undo. A click to focus the pane or clear a selection can run it, and terminals normally guard clickable text behind ⌘-click. Counts: 1 Catastrophe, 1 Major, 5 Minor, 2 Cosmetic.

## Findings

### R1 · 4 Catastrophe · A plain click anywhere on the row runs an agent-written shell command
- **Element:** Terminal pane › `! <command>` line › whole-row click target (1176×20 px at 1440 wide), states At rest and Hover, both schemes
- **Evidence:** Confirmed
- **Problem:** Every `!` line is a full-pane-width row, it shows a pointer cursor, and a single plain click on it types the command and sends it at once. There is no confirmation and no undo. People click into a terminal pane all the time: to focus the window or pane, to clear a selection, or a short drag that comes out as a click. Any of these on this row runs a command the person may not have read, and the command can be destructive. The ▶ is always shown, so older `!` lines in the scrollback stay live and can re-run stale commands the same way.
- **Principle:** Error prevention, and confirm or undo for irreversible actions [NNG-H5] [NNG-H3]. Platform convention: macOS terminals (Terminal, iTerm2, Ghostty, kitty) only activate text in the grid with ⌘-click, so plain clicks stay safe [desktop:HIG-POINTER].
- **Fix:** Make a plain click on the command text behave like ordinary terminal text. Run only from (a) a click on the ▶ cells (columns 0–1), (b) ⌘-click anywhere on the row, or (c) the right-click menu. A click that focuses the window or pane must never run anything. Show ⌘ in the hover state: change the tooltip to "Click ▶ or ⌘-click to run · ⌥-click to put in input" and only paint the band while ⌘ is held or the pointer is over the ▶. Keep only `!` lines from the agent's current waiting turn live. Draw older ones with a dimmed ▶ at --dim, and make them run only from the menu.

### R2 · 3 Major · No keyboard route to run, put in input or cancel in the real terminal
- **Element:** Terminal pane › `! <command>` line › ▶, ⋯ and the menu shortcuts (↩, ⌥↩, ⌘C), all states
- **Evidence:** Confirmed
- **Problem:** In the canvas, Tab reaches the line and then the nested ▶: two tab stops for the same action, one interactive element inside another. In Midna, though, Tab and Enter go to the shell, so neither stop exists there. The menu shows ↩ and ⌥↩, but in the pane those keys go to Claude Code's input, so it's unclear where they would apply. The queued ⋯ is a plain span with no tab stop (4 tab stops in the queued state against 5 at rest), so cancelling only works with a mouse.
- **Principle:** Every function works from the keyboard [WCAG-2.1.1]. Every command is reachable from a menu, with its shortcut shown [MS-KBD] [HIG-MACOS]. Name, role and value, with no nested interactive controls [WCAG-4.1.2].
- **Fix:** Add pane commands that act on the newest live `!` line: "Run suggested command" on ⌘⇧↩, "Put suggested command in input" on ⌥⌘↩, and "Cancel queued command" on ⌘. while one is queued. List them in the ⌘K palette and the Terminal menu, and show those shortcuts in the context menu in place of the bare ↩ and ⌥↩. While a shortcut is pending (⌘⇧ held), draw a 2px --accent outline on the target row so people see which line it hits. In the mock, drop the ▶ button's own tab stop (tabindex=-1 or a span) so the row is a single control.

### R3 · 2 Minor · ✓ mark fails contrast in Daylight
- **Element:** Terminal pane › `! <command>` line › ✓ chip, state Ran, Daylight (light)
- **Evidence:** Confirmed
- **Problem:** The ✓ glyph (#1B7346) sits on its chip tint over the green band (#C9DDD3) at 4.11:1. Together with its small size, this makes the one sign that the command was sent hard to read. In Twilight it passes.
- **Principle:** Text contrast of at least 4.5:1, and 3:1 for meaningful non-text marks [WCAG-1.4.3] [WCAG-1.4.11].
- **Fix:** In Daylight, draw the ✓ in #17633C, which gives 5.1:1 on #C9DDD3. Or drop the chip's 14% tint for the sent state so the ✓ sits on the band alone, at about 5:1.

### R4 · 2 Minor · ✓ and ⋯ don't say "sent", "queued" or "click to cancel"; re-click behaviour is undefined
- **Element:** Terminal pane › `! <command>` line › ✓ (Ran) and ⋯ (Agent busy: queued), both schemes
- **Evidence:** Likely
- **Problem:** A ✓ next to a command reads as "succeeded", but it only means the command was sent. If the command fails, the line still shows a green tick. In a terminal, ⋯ reads as "more" or "truncated", not "waiting to run", and its only cancel affordance is a tooltip. Both glyphs are about one text cell tall and easy to miss, and the queued band in Daylight (--work at 8%) barely differs from the background. In the Ran state the row is still a "Run:" button, and the design doesn't say whether another click re-sends the command.
- **Principle:** Visibility of system status [NNG-H1]. Match the user's words and conventions [NNG-H2]. Prevent duplicate actions [NNG-H5].
- **Fix:** For queued, paint a ◷ glyph in the ▶ cells, which turns into ✕ on hover with the tooltip "Cancel: queued until lens review stops". Also paint the word "queued" in --work in the empty cells after the command. For sent, keep ✓ but paint "sent 14:02" in --dim after the command, and use the tooltip "Sent to lens review. Output appears in the conversation". After sending, make clicks on the row inert. Offer "Run again" only in the context menu, and ask "Run again? It ran at 14:02" before sending.

### R5 · 2 Minor · Tooltip pops instantly and covers the agent's instruction above
- **Element:** Terminal pane › `! <command>` line › hover tooltip, states Hover and Wrap, 1440×900 and 200% text
- **Evidence:** Confirmed
- **Problem:** The tooltip appears the moment the pointer touches any part of the row, and it is drawn over the line above. In the design, that line is "To publish, run this in this terminal:", the very context the person is reading. Moving the pointer down the transcript makes it flash on every `!` row.
- **Principle:** Aesthetic and minimalist design [NNG-H8]. Hover content can be dismissed and doesn't hide content without need [WCAG-1.4.13].
- **Fix:** Show the tooltip only after the pointer rests about 700 ms (the macOS default), and only over the ▶ cells or while ⌘ is held. Place it in the empty cells after the end of the command on the same row, or below the row, not over the row above. Hide it on Esc and on any key press.

### R6 · 2 Minor · ▶ glyph stays 10 px while text grows
- **Element:** Terminal pane › `! <command>` line › ▶ icon, 200% text, both schemes
- **Evidence:** Confirmed
- **Problem:** At 200% text the chip grows to 34×35 px, but the triangle inside stays 10×10 px. The run control looks shrunken next to 26 px text and loses its weight against the `!`. In Midna the equivalent is changing the font size or zooming the terminal (⌘+), and the triangle would need to follow the cell size.
- **Principle:** Resize text: content scales without loss [WCAG-1.4.4].
- **Fix:** Size the triangle from the cell: height 0.55 × the row height (11 px at the 20 px row, 22 px at the 40 px row). In the mock, change `.cmdline .g svg` from 10px to 0.6em.

### R7 · 2 Minor · No way to see exactly what will be sent, especially when the command wraps
- **Element:** Terminal pane › `! <command>` line › Wrap state (2 rows), tooltip and menu
- **Evidence:** Likely
- **Problem:** In the wrapped state the second row is indented four spaces (`    --any-project; done`). Nothing shows whether Midna joins the rows with a space, a newline or the raw indent, or whether the second row was recognised at all. If it is missed, `for … $t` runs without `; done`. The tooltip only says "Click to run", so people send a command they never saw in its parsed form.
- **Principle:** Visibility of system status [NNG-H1]. Error prevention [NNG-H5].
- **Fix:** At the top of the context menu, add a disabled header with the exact command Midna will send, on one line and truncated in the middle at about 60 characters ("for t in T735 … --any-project; done"). Repeat it in the delayed tooltip as "Runs: …". Paint the band only over the cells that belong to the parsed command, so a missed continuation row is visibly unbanded.

### R8 · 1 Cosmetic · ▶ chip and band sit off the cell grid
- **Element:** Terminal pane › `! <command>` line › ▶ chip and hover band, all states
- **Evidence:** Confirmed
- **Problem:** The chip starts 1 px left of column 0 and is 2.2 cells wide (17.2 px against 15.7 px for two 7.83 px cells). It runs into the `!` cell, so it reads as "▶!" crammed together. The band extends 10 px outside the text grid with 6 px rounded corners. In a fixed-cell terminal, that won't line up with the cells or with the pane's own padding.
- **Principle:** Alignment: sections share edges [SCR-4].
- **Fix:** Snap the chip to columns 0–1 with a 1 px inset: x = column 0 + 1 px, width = 2 cells − 2 px, height = row height − 2 px, corner radius 3 px. Paint the band from column 0 to the last cell of the command (or to the last column), exactly row height × number of rows, with a corner radius of 2 px or less.

### R9 · 1 Cosmetic · Open context menu doesn't mark the line it acts on
- **Element:** Terminal pane › `! <command>` line › Right-click state, both schemes
- **Evidence:** Confirmed
- **Problem:** While the menu is open the row loses its band. The menu also floats over the next paragraph, covering `lens-ledger.mjs` in the alternative instruction. With several `!` lines visible, people can't tell which command "Run in this terminal" will send.
- **Principle:** Visibility of system status [NNG-H1].
- **Fix:** Keep the hover band and the filled ▶ painted on the target row for as long as its menu is open. Open the menu at the pointer, as a native NSMenu does, rather than at a fixed offset.

## What works

- At rest, ▶ in a quiet tinted chip over the two-space indent reads as "run" without a label, and it adds no new column or reflow to the grid.
- The hover band plus the filled ▶ (accent-fg on accent) make the row clearly read as one target. In the Wrap state the band covers both rows, so the command reads as one item.
- Contrast holds in both schemes for the command text on the band, the ▶ glyph (about 6.9:1 in Twilight, 6.6:1 in Daylight) and the queued ⋯. The only failure is the Daylight ✓ (R3).
- The right-click menu has clear options: Run, Put in input without sending, and Copy. "Put in input, don't send" is a good safe route. The Ran state's feedback in the agent's input box (`! …`, running…) and in the sidebar (working · 2s) confirms the result.

## Not checked

- The real GPUI rendering: actual cell metrics, the sub-pixel placement of the chip and band, and how the overlays repaint as the grid scrolls.
- The prototype doesn't run, queue or cancel anything on click. I judged those behaviours from the brief and the static states only.
- The native context menu. The mock's menu sits at a fixed offset and gets cut off at the pane's right edge at 640×480. A native NSMenu would position itself, so I didn't report that.
- Detection logic: false positives (any agent line that starts with "  ! "), commands longer than two rows, several `!` lines in one message, and Claude Code's own hard-wrap and indent rules.
- What happens to a queued line that scrolls out of view, or when the agent is interrupted or exits while a command is queued.
- VoiceOver output over the terminal grid, and whether the ▶, ✓ and ⋯ get accessible names in the native app.
- Tooltip dismissal with Esc, hover delay and motion: the mock shows the tooltip through CSS :hover with no timing.
- Real devices, a real Retina display, and the macOS Increase Contrast setting.
- One reviewer finds only some of the problems. A second reviewer or a short usability test, especially for accidental clicks, will find more [NNG-HE].
