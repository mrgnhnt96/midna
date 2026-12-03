## Verdict

**Platform and evidence.** This is a macOS desktop window, used with a pointer and keyboard. I tested the ultrahand canvas build with real input in headless Chrome and read its source (screen.html). I checked:
- **Sizes:** the macbook preset (1440×900) in light and dark, mac-half (720×900), the minimum window (640×480) and the maximum (2560×1440). I only read the sizes of the laptop-125 (1536×864) and snap-half (960×1080) presets; I didn't measure or drive them.
- **Text:** 200% text size.
- **Screens and states:** both screens. I tested two, many, kinds, failed and empty on the Inbox screen, and only many on the After Send screen.

**First impression.** Blurred, the screen reads as organised. The open item is the one bright card, the other rows are quiet, and each group has a small uppercase label on a rule, as lesson L1 asks. It is a big step up in calm from the live screen, which spreads one blocked card over a progress bar, a footer of shortcuts and an "Up next" list. The layout works. The problems are in how it behaves, and most come down to one thing: the keyboard path is too fast and nothing can be undone.

**Counts.** 0 Catastrophe, 4 Major, 9 Minor, 1 Cosmetic.

**Top problem.** After you send an answer, the next item opens with focus on its main button. ⌘↩ acts on whatever row is open, so pressing ⌘↩ twice sends the answer and then approves the next item, a Taskboard Dev policy, before you have seen it. Nothing on the receipt can undo it. I confirmed this with real key presses.

## Findings

### R1 · 3 Major · A repeated ⌘↩ approves the next item before you've seen it
- **Element:** Inbox › open row › action bar › primary button (⌘↩), and After Send › the auto-opened next item. Seen at 1440×900, light and dark, states two and many.
- **Evidence:** Confirmed
- **Problem:** In state two, I picked B and pressed ⌘↩. The answer was sent, and the Taskboard Dev policy row opened with focus on Approve. A second ⌘↩ approved the policy straight away: the receipt read 'Approved Taskboard Dev's link menu commands'. In state many the next item is the npm row, and a second ⌘↩ restarts it. ⌘↩ acts on whatever row is open, wherever focus is. So a double press, or a press made before the screen redraws, makes a decision the user never read. The policy item is marked 'Review first', but that guard doesn't hold.
- **Principle:** Initial focus goes to the most likely action, never to a risky one [MS-KBD]. Prevent errors [NNG-H5]. No surprises when focus changes [WCAG-3.2.1].
- **Fix:** After a send, open the next item but put focus on its header button (data-open), not on .btn.pri. Then ignore ⌘↩ for 500 ms after anything resolves. For items that should be reviewed first (policy, permission, run, rule, webhook), ⌘↩ only acts once focus has been inside that row.

### R2 · 3 Major · Decisions can't be undone, and ⌘⌫ one Tab away from the note dismisses the question and deletes the note
- **Element:** Inbox › open question (T3676) › ⌘⌫, the Dismiss and Deny buttons, and the receipt row. Seen at 1440×900, state two.
- **Evidence:** Confirmed
- **Problem:** I typed a note in the reply field, pressed Shift+Tab twice (focus on option C), then pressed ⌘⌫. The question was dismissed, the note was thrown away, and the receipt said 'Dismissed …' with no Undo. On macOS, ⌘⌫ means 'delete to the start of the line' in a text field, so one key press outside the field turns a habit into a lost answer. The agent also stays blocked at its prompt, and its item is gone from the inbox. Deny, Keep current and Decline also have no Undo, and receipts clear when you leave the screen.
- **Principle:** User control and freedom [NNG-H3]. Error prevention [NNG-H5]. Undo holds up (checklist pass 3) [WCAG-2.2.1].
- **Fix:** Add 'Undo ⌘Z' to every receipt whose result hasn't reached the agent yet (Dismiss, Deny, Keep, Decline, Mark done). Keep it until your next action, and for at least 10 s. Undo puts the row back open, with its pick and note. When the reply field has text, ⌘⌫ (and Dismiss) asks first: 'Dismiss and discard your note? The agent keeps waiting.' The menu item should read 'Dismiss (agent keeps waiting)'.

### R3 · 3 Major · Row buttons look the same whether they open the row or act at once, and acting at once moves you to a different row
- **Element:** Inbox › collapsed row › the button at the right of the row: Review, Answer, Approve both once, Accept, Restart, Open Triggers, Got it. Seen at 1440×900, states many and kinds.
- **Evidence:** Confirmed
- **Problem:** Every one of these has the same outlined style (the audit finds one pill style on 4 controls in the list). But 'Review' and 'Answer' only open the row, while 'Approve both once' approves a cargo command in two terminals from a collapsed row. In state kinds, clicking Accept on the share row accepted it, closed the Setting row you were working on, opened the Secret row and moved focus to its 'Open Triggers' button. You can't tell from the look which buttons commit, and an action in one row moves you to another.
- **Principle:** Consistency and standards [NNG-H4]. Error prevention [NNG-H5]. One look per role [SEC-4].
- **Fix:** Make the Permission row's button read 'Review', like the policy row, since it runs commands in two terminals. Keep one-click actions only for safe outcomes (Restart, Got it, Accept), and add a leading glyph to them ('↻ Restart', '✓ Got it') so they look different from the open-only buttons. After a one-click action on a collapsed row, keep the current open row and focus where they were; only the row you acted on turns into a receipt.

### R4 · 3 Major · The failed state suggests 'Try again' when the agent isn't waiting, and other places still say it is
- **Element:** Inbox › T3676 row in the failed state › Try again button, the 'Answer · an agent is waiting on you' group, and the sidebar row 'T3676 … Question · 1m'. Seen at 1440×900, state failed.
- **Evidence:** Confirmed
- **Problem:** The error says the agent 'went back to work'. Yet the main button is 'Try again', which would type 'B' and press Return into an agent that is now working. The row still sits under 'an agent is waiting on you'. The sidebar still shows an orange 'Question · 1m'. The pill still counts it. So three places say 'waiting' and one says 'working', and the suggested recovery is the action most likely to misfire.
- **Principle:** Help users recover from errors [NNG-H9]. Visibility of system status [NNG-H1]. One fact, one place [SEC-7].
- **Fix:** In the failed state, make 'Open terminal ⌘↩' the primary button. Replace Try again with 'Send when it next asks', or with a Try again button that stays disabled until the terminal is waiting again. Move the row under its own label, 'Not sent', drop it from the count, and show the sidebar row as 'working · now' in blue. Keep the pick and the note.

### R5 · 2 Minor · The 'need you' count disagrees with the rows on screen
- **Element:** Inbox › header count, sidebar pill and group counts. Seen at 1440×900, state many (header and pill say 6, the list has 5 rows, groups say 2 + 2 + 1), and on the After Send screen in state many (5 vs 4).
- **Evidence:** Confirmed
- **Problem:** The bundled permission row counts once for each terminal, so the header and pill say 6 while the user sees 5 items, and the group counts add up to 5. Someone checking whether they've seen everything gets two answers.
- **Principle:** One fact, one place [SEC-7]. Visibility of system status [NNG-H1].
- **Fix:** Count rows: 5 in the header, the pill and the group labels. Show the bundle on its own row only ('2 terminals' is already in its meta line). Or, if per-terminal counts must stay, add the weight to the group label as well ('Decide 3') so every total agrees.

### R6 · 2 Minor · The answer cards and the reply field have edges that are too faint
- **Element:** Inbox › open question › option cards (.opt) and the reply field (.reply). Seen at 1440×900 in light and dark.
- **Evidence:** Confirmed
- **Problem:** Measured edge contrast is 1.43:1 against white in light mode and 1.16:1 against #1D2130 in dark (inspect field-edge). The clickable cards and the reply field barely separate from the open row's background, especially in dark, which is the owner's live theme.
- **Principle:** Non-text contrast [WCAG-1.4.11].
- **Fix:** Give .opt and .reply their own border token, separate from --line: light #858C99 (3.38:1 on #FFFFFF, 3.13:1 on #F5F6F8) and dark #646C80 (3.05:1 on #1D2130). Keep --line for dividers.

### R7 · 2 Minor · Orange text on the pill and badges, and the placeholder text, are under 4.5:1 in light mode
- **Element:** Sidebar › '2 need you ⌘J' pill, its ⌘J, the project badges ('3 need you') and the header count. Also Inbox › reply-field placeholder, in light and dark. Seen at 1440×900.
- **Evidence:** Confirmed
- **Problem:** #9A5300 on its tinted background (#DCD4CD) measures 3.97:1 at 11–13 px. The placeholder #757575 measures 4.49:1 on #FCFCFD (light) and 4.22:1 on #0B0D12 (dark).
- **Principle:** Contrast minimum [WCAG-1.4.3].
- **Fix:** In light mode, set --need to #844600: 5.02:1 on #DCD4CD and 6.04:1 on #E6E9EF. Set the .reply::placeholder colour to #6B6B6B in light (5.2:1) and #8A8A8A in dark (5.63:1).

### R8 · 2 Minor · Each answer card is its own Tab stop, and the arrow keys don't move between them
- **Element:** Inbox › open question › the options (role=radiogroup). Seen at 1440×900.
- **Evidence:** Confirmed
- **Problem:** Tab stops at A, B and C one by one before reaching the note field. Pressing ArrowDown on A left both focus and the selection on A. That breaks the radio-group pattern the markup announces, and adds 2–3 stops on every question. Pressing a letter key picks an option, but only if you know that.
- **Principle:** Arrows move within groups, and a group takes one Tab stop [MS-KBD] [WCAG-2.1.1]. Role and state [WCAG-4.1.2].
- **Fix:** Use a roving tabindex: only the picked option (or the first, if none is picked) has tabindex=0. Up and Down arrows move to the next option and pick it, Home and End go to the first and last, and Space toggles. Show the letter-key shortcut in the hint line: 'Press A–C to pick'.

### R9 · 2 Minor · Esc in the reply field loses focus
- **Element:** Inbox › open question › reply field › Esc. Seen at 1440×900, state failed.
- **Evidence:** Confirmed
- **Problem:** After I typed a note and pressed Esc, focus left the screen entirely; the shadow root had no active element. Up and Down then did nothing to the rows. The code means to return focus to the row header. In the canvas, Esc lost focus instead; the canvas's own Esc handling may be part of the cause, but it should be checked in the app.
- **Principle:** Focus order [WCAG-2.4.3]. Focus visible [WCAG-2.4.7].
- **Fix:** On Esc in the field, stop the event from propagating and move focus to the row's header button ([data-open=id]). Then check in the real app that focus is on that header afterwards.

### R10 · 2 Minor · At 200% text, button labels overflow their fixed heights and sidebar names shrink to a few characters
- **Element:** Inbox and After Send › row buttons (.act, 28 px tall), action-bar buttons (.btn, 30 px), status bar (26 px), top bar (44 px) and sidebar rows. Seen at 1440×900 with 200% text.
- **Evidence:** Confirmed
- **Problem:** 'Review', 'Approve both once' and 'Restart ⌘↩' spill over their own borders. The status bar text is cut (inspect: cut by .status). Sidebar names drop to 'T3…' and 'Stale ge…', which makes it impossible to tell which terminal asked.
- **Principle:** Resize text [WCAG-1.4.4].
- **Fix:** Change height to min-height on .act, .btn, .top and .status, with padding-block 4–6 px. Let the sidebar width grow with text size (for example clamp(220px, 20rem, 360px)), or let .nm wrap to two lines when the text is scaled.

### R11 · 2 Minor · At the minimum window, the open question shows at most one option
- **Element:** Inbox › open question. Seen at 640×480, state many, opened from the sidebar row 'Needs-you item identifiers'.
- **Evidence:** Confirmed
- **Problem:** The pane is 410 px tall. The rows above take about 250 px. The sticky action bar (657–709) sits over options 2 and 3, so only option 1 shows. When T3676 opened, its options were completely hidden and the disabled Send button gave no hint that options existed. Keeping the row in place under the pointer, which is the right rule for clicks, pushes the content you need off the screen.
- **Principle:** Every control at every size (checklist pass 8). Recognition rather than recall [NNG-H6]. Short heights (checklist pass 7).
- **Fix:** When a row is opened from the sidebar, the pill or ⌘J (rather than clicked in place), and its body won't fit, scroll the row's top to the pane top. Below 620 px of height, cut the group-label padding (.gh) to 10 px 0 4 px.

### R12 · 2 Minor · 'Always allow…' promises a dialog but adds a rule immediately
- **Element:** Inbox › Permission row › action bar › 'Always allow…'. Read in the code (state many).
- **Evidence:** Confirmed
- **Problem:** The ellipsis says a dialog comes next. But the handler adds an always-allow rule for midna straight away, with no scope choice and no Undo. That is the widest permission on the screen, and it is given with less friction than 'Approve once'.
- **Principle:** Consistency and standards (an ellipsis means more input follows) [NNG-H4]. Error prevention [NNG-H5].
- **Fix:** Open a small popover with the rule as it will be written (Bash(cargo test -p midnad --lib agent_work::)), a choice of scope (this project / everywhere), and 'Add rule'. Or drop the ellipsis and show 'Rule added · Undo' on the receipt.

### R13 · 2 Minor · Notes count as 'need you' and get the same orange dot
- **Element:** Inbox › Notes group › 'Release dry run finished' row, the pill, and the sidebar 'New release · Note'. Seen at 1440×900, state kinds.
- **Evidence:** Confirmed
- **Problem:** The Notes group's own label says 'nothing to decide', yet the row has the orange need dot, raises the count to 8, and turns the ultrahand project's sidebar badge orange. The badge no longer means 'something is waiting on me'.
- **Principle:** Match between the system and the real world [NNG-H2]. Visibility of system status [NNG-H1].
- **Fix:** Leave notes out of the count, the pill and the sidebar badge. Give them a hollow dim dot (.dot.idle) and dim kind text. Keep the 'Got it' button.

### R14 · 1 Cosmetic · In a wide window, the title and the list start on different edges
- **Element:** Inbox › top bar 'Needs you' and the list. Seen at 2560×1440.
- **Evidence:** Confirmed
- **Problem:** From 1800 px the list centres (max 860 px), leaving about 600 px of empty space after the sidebar. The 'Needs you' title stays 24 px from the sidebar, so the heading sits far from what it labels.
- **Principle:** Alignment [SCR-4].
- **Fix:** Wrap the title and count in the same max-width: 860 px; margin-inline: auto box as .lst. Or keep the list left-aligned at every width and let the pane end in empty space on the right.

## What works

- The approved concept C holds up. Blurred, the open row is the one bright card, the other rows are quiet one-liners, and there is one strong button per open row. It is much calmer than the live screen, with its progress bar, shortcut footer and 'Up next' list.
- Group labels follow lesson L1: small uppercase dim text at the dot edge, on a rule, clearly different from row titles. Options parsed from the agent's message come with a 'Show as written' escape.
- Picks and notes survive switching rows. A row opened by a click stays under the pointer. The action bar sticks to the pane's bottom and only shows its shadow while content passes under it.
- Right-click and Shift+F10 open the same item menu. Esc closes it and returns focus to the row header. Every action shows its shortcut on its button.

## Not checked

- Screen-reader output: whether the receipts and the 'Not sent' alert are announced (the alert is a role=alert in the markup), and how the radiogroup and checkbox roles read in VoiceOver.
- Real native macOS behaviour: the canvas is a web mock of a Rust app, so focus rings, ⌘⌫ and ⌘J in the real text views, and how menus are positioned may differ.
- laptop-125 (1536×864) and snap-half (960×1080): I read their sizes but didn't measure or drive them. Neither falls between sizes I did check in a way that would change the layout (the layout switches at 900 px wide and 620 px tall).
- After Send screen in states two, kinds, failed and empty: driven on Inbox only. After Send was checked in state many, at 1440×900 and with 200% text.
- The Show/Hide last terminal lines and Edit… links, the pairing checkbox, and Open terminal: canvas stubs (toasts or no handler), so not judged.
- Ticking and unticking terminals in the permission bundle with real input, which the lesson L5 'nothing moves' check needs. The ticks keep a fixed 24 px box in the code.
- Motion and timing: how fast the receipt and next item appear, and whether R1's timing guard is enough on a slow machine.
- Shift+⌘↩, which approves the permission bundle from anywhere. It is hidden and appears in no menu or tooltip. Worth deciding whether it should exist.
- Outside scope: the sidebar truncates long terminal names even at 100% text (inspect flags them as cut). That is an existing part of the app, not this redesign.
- One reviewer finds only some of the problems; a second reviewer or a short usability test with the owner answering a real queue will find more [NNG-HE].
