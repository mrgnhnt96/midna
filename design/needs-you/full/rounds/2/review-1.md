## Verdict

macOS desktop window, pointer and keyboard. I drove the ultrahand canvas build with real input in headless Chrome and read screen.html and the round-2 diff. Sizes: macbook 1440×900 (light, dark, 200% text), laptop-125 1536×864, snap-half 960×1080, mac-half 720×900, the minimum window 640×480 and the maximum 2560×1440. I drove both screens in states two, many, kinds, failed and empty. First impression: the blurred screen still reads as organised and calm. The open row is the one bright card, the collapsed rows are quiet one-liners, and the group labels follow lesson L1. It is much calmer than the live screen, and this round added no chrome beyond a hint line and one failed-state button. Round 2 fixed most of last round's report: R3 (except where focus goes after a one-click action), R4 (except the menu and the sidebar badge), R5, R6, R7, R8, R9, R11, R12, R13 and R14, and R10 in the main pane. Contrast and field edges now pass in light and dark, the options take one Tab stop with working arrow keys, Esc keeps focus, the minimum window shows every option, and dismissing a question can be undone with its pick and note kept. Counts: 0 Catastrophe, 1 Major, 7 Minor, 3 Cosmetic. Top problem, R1 still partly open: the 500 ms guard stops an accidental double press, but focus lands on the next item's title row, and the code counts that row as being "inside" the item. So a second ⌘↩ (or ⌘⌫) 0.6–0.7 s later approves (or denies) the "Review first" Taskboard Dev policy without your ever moving into it, and the Deny has no Undo.

## Findings

### R1 · 3 Major · A second ⌘↩ or ⌘⌫ still decides a 'Review first' item from its title row (round-1 R1 partly open)
- **Element:** Inbox and After Send › the item that opens after a send or dismiss › title row (.hbtn) › ⌘↩ / ⌘⌫. Seen at 1440×900, light, state two.
- **Evidence:** Confirmed
- **Problem:** I picked B and pressed ⌘↩. The answer was sent and the policy row opened with focus on its title row. An immediate second ⌘↩ was ignored, but one 700 ms later read 'Approved Taskboard Dev's link menu commands'. In the same way, ⌘⌫ twice 600 ms apart dismissed the question and then denied the policy. The policy Deny has no Undo. The 'Move into the row' check passes because the title row is inside the item, so the 'Review first' protection never applies on the keyboard path.
- **Principle:** Initial focus on the most likely action, never on a risky one [MS-KBD]. Error prevention [NNG-H5]. No surprises when focus changes [WCAG-3.2.1].
- **Fix:** For items marked 'Review first' (policy, perm and gen rows labelled 'Review'), let ⌘↩ and ⌘⌫ act only when focus is inside the item's .body or .acts, not on its .hbtn title row. Pressed on the title row, ⌘↩ moves focus to the item's main button (.btn.pri) and shows the hint 'Press ⌘↩ again to approve'. Give 'Denied Taskboard Dev's link menu commands' an Undo, since nothing has reached the app yet.

### R2 · 2 Minor · Undo covers only the latest action, and some Denies have none
- **Element:** Inbox › the 'Undo ⌘Z' link on a receipt and ⌘Z. Seen at 1440×900, state two.
- **Evidence:** Confirmed
- **Problem:** After a dismiss, Undo appears, but the next decision clears it (resolve() deletes every s.undo entry). Dismissing the question and then denying the policy leaves neither undoable; ⌘Z did nothing. Policy Deny and Permission Deny never offer Undo. The unused UNDO table in the code suggests a wider plan that wasn't finished.
- **Principle:** Undo holds up: two deletes in a row can both be undone (checklist pass 3) [NNG-H3] [WCAG-2.2.1].
- **Fix:** Keep the Undo link on every undoable receipt until you leave the screen, and make ⌘Z undo the most recent one first, as a stack. Add Undo to Policy Deny and to Permission Deny while the agent is still at its prompt. Delete the unused UNDO table, or drive resolve() from it.

### R3 · 2 Minor · In the failed state, the ⋯ menu still says 'Send B' and that the agent is waiting
- **Element:** Inbox › Not sent › T3676 › ⋯ More actions menu. Seen at 1440×900, state failed.
- **Evidence:** Confirmed
- **Problem:** The action bar now reads 'Open terminal ⌘↩' and 'Send when it asks again'. The menu still lists 'Send B ⌘↩', which actually opens the terminal, and 'Dismiss (agent keeps waiting)', but the row says the agent went back to work. The menu and the bar disagree about what ⌘↩ does.
- **Principle:** Consistency and standards [NNG-H4]. One fact, one place [SEC-7].
- **Fix:** In the failed state, make the menu: 'Open terminal ⌘↩', 'Send when it asks again', 'Copy question', a separator, then 'Discard pick and note ⌘⌫'. Drop 'Mark done' there.

### R4 · 2 Minor · The taskboard sidebar badge and the row's orange 'Question' still count the failed item
- **Element:** Sidebar › TASKBOARD badge '1', and Inbox › Not sent › T3676 meta text 'Question'. Seen at 1440×900, state failed.
- **Evidence:** Confirmed
- **Problem:** The pill and the header say 1 (the policy), and T3676's sidebar row shows 'working · now' in blue. But the taskboard badge still shows 1 with no orange row under it, because bdg() counts items in the 'wait' state and ignores s.fail. The Not sent row's 'Question' label is still in the orange need colour beside its blue dot.
- **Principle:** One fact, one place [SEC-7]. Visibility of system status [NNG-H1].
- **Fix:** Leave items in s.fail out of bdg(). Colour the meta kind of a Not sent row with the dim class (.k.fyi), or use 'Not sent' in --work, so the dot, text and badges all say the same thing.

### R5 · 2 Minor · 'Open Triggers ›' marks the secret item done, but the secret is still missing
- **Element:** Inbox › Fix › 'Trigger PR review needs the secret…' › row button 'Open Triggers ›'. Seen at 1440×900, state kinds.
- **Evidence:** Confirmed
- **Problem:** One click turned the row into the receipt 'Opened Triggers', dropped the count from 7 to 6 and offered no Undo. Opening the Triggers screen doesn't set the secret, so the problem leaves the inbox while deliveries are still held. If the user comes back without setting it, nothing reminds them.
- **Principle:** Visibility of system status [NNG-H1]. Error prevention [NNG-H5].
- **Fix:** Make 'Open Triggers ›' navigate without resolving: the item stays under Fix, still counted, until midna sees GITHUB_WEBHOOK_SECRET is set, and then it clears itself. Only the explicit Dismiss (⌘⌫) removes it, with Undo.

### R6 · 2 Minor · After a one-click action on a collapsed row, focus jumps to the open row at the top
- **Element:** Inbox › collapsed row buttons '✓ Accept', '↻ Restart', '✓ Got it', 'Open Triggers ›'. Seen at 1440×900, state kinds.
- **Evidence:** Confirmed
- **Problem:** Clicking '✓ Accept' on the share row (y≈670) moved focus to the Setting row's title at the top of the list (y≈206). The selector '[data-id] .lnk, [data-open=open]' returns whichever match comes first in the document. A keyboard user who acts on a row loses their place and has to Tab back down.
- **Principle:** Focus order: after a delete, focus moves to the next item [WCAG-2.4.3] (checklist pass 3, 'Undo holds up').
- **Fix:** Look the two targets up separately. Focus the receipt's first link (Undo or Open terminal) if it has one, otherwise the title row of the next pending row below it, otherwise the one above. Never focus the open row unless it is the next one.

### R7 · 2 Minor · The After Send screen's 'failed' state shows a successful send
- **Element:** 2 · After Send › state failed. Seen at 1440×900.
- **Evidence:** Confirmed
- **Problem:** In state failed, screen 2 shows exactly what state two shows: 'Sent B · Widget band to T3676', the policy open and T3676 'working · now'. fresh() clears s.fail for this screen. The brief lists failed as a state of this screen, so either the design for a send that fails after you press Send is missing, or the state shows the opposite of its name.
- **Principle:** Visibility of system status [NNG-H1]. Each data state is designed (checklist pass 7).
- **Fix:** For screen 2 in the failed state, show the moment just after a failed Send: no 'Sent' receipt, the T3676 row under 'Not sent' with its alert, and focus on 'Open terminal ⌘↩'. Or take the failed state off screen 2 and say in its note that Inbox covers it.

### R8 · 2 Minor · At 200% text, sidebar names still shrink to a few characters (round-1 R10 remainder)
- **Element:** Sidebar › terminal rows (.nm). Seen at 1440×900, 200% text, state many.
- **Evidence:** Confirmed
- **Problem:** The main pane now grows correctly. But the 264 px sidebar cuts names to 'T3…', 'Needs-…' and 'Stale ge…' (inspect: cut by up to 252 px), and the sidebar rows are how you see which terminal is waiting. This is existing sidebar code, but it sits on this screen.
- **Principle:** Resize text [WCAG-1.4.4].
- **Fix:** Make the sidebar width clamp(220px, 20rem, 360px) so it grows with text size, and let .nm wrap to two lines (white-space: normal; -webkit-line-clamp: 2) when the text scale is above 1.

### R9 · 1 Cosmetic · Long receipts are cut off with no way to read the rest
- **Element:** Inbox › receipt text (.rcpt .t), e.g. 'Queued B · Widget band: it goes to T3676 the next time it waits for you'. Seen at 640×480, state failed after 'Send when it asks again'.
- **Evidence:** Confirmed
- **Problem:** The text needs 433 px but gets 168 px, so it shows 'Queued B · Widget band:…'. The part that says when the queued answer will go is lost, and there is no tooltip.
- **Principle:** Visibility of system status [NNG-H1].
- **Fix:** Let .rcpt .t wrap to two lines (white-space: normal; -webkit-line-clamp: 2) and put the full text in its title attribute. Shorten the wording to 'Queued B for T3676's next prompt'.

### R10 · 1 Cosmetic · Group subtitles still say 'waiting' after every row in the group is done
- **Element:** After Send › 'ANSWER · an agent is waiting on you' above a single 'Sent' receipt. Seen at 1440×900, state two. The same happens on Inbox once a group is cleared.
- **Evidence:** Confirmed
- **Problem:** The count disappears correctly, but the subtitle still says an agent is waiting when nobody in that group is.
- **Principle:** Visibility of system status [NNG-H1]. One fact, one place [SEC-7].
- **Fix:** When a group's waiting count is 0, replace its subtitle with 'done', or hide the subtitle (.why).

### R11 · 1 Cosmetic · The one-click glyph isn't styled, and its ✓ matches the receipt's done mark
- **Element:** Inbox › row buttons '✓ Accept', '✓ Got it', '↻ Restart'. Seen at 1440×900, state kinds.
- **Evidence:** Confirmed
- **Problem:** The CSS adds a dim .g glyph style, but the labels are plain strings, so the glyph renders as full-weight text in the label colour. The '✓' on an action button is also the mark used for finished receipts, so 'do this' and 'done' share a symbol.
- **Principle:** One look per role [SEC-4]. Consistency and standards [NNG-H4].
- **Fix:** Wrap the glyph in <span class="g" aria-hidden="true">. For one-click actions use a glyph that isn't ✓, for example '↵ Accept' and '↵ Got it', and keep ✓ for receipts only.

## What works

- The approved concept still holds up: blurred, the open row is the one bright card, there is at most one filled button, and the type and colour stay calm. It is far quieter than the live screen. This round added almost no chrome.
- Most of round 1 is properly fixed. Contrast and field edges pass in light and dark (inspect finds no contrast or field-edge issues). Counts are per row and notes don't count. The permission row now opens for review, and 'Always allow' lost the ellipsis that promised a dialog and gained an Undo. The wide window left-aligns.
- Keyboard handling of a question is good now: the options take one Tab stop, arrows, Home and End move and pick, and the hint line tells you how. Esc in the note returns focus to the title row. Undo after Dismiss restores both the pick and the typed note.
- At the 640×480 minimum, a question opened from the sidebar scrolls to the top of the pane, and all three options and the action bar are visible.

## Not checked

- Screen-reader output: whether receipts, Undo and the 'Not sent' alert are announced, and how the radio group reads in VoiceOver.
- Native macOS behaviour: the canvas is a web mock of a Rust app, so ⌘Z, ⌘⌫ and ⌘↩ inside real text views, focus rings and menu placement may differ. In particular, whether ⌘Z in the app's text field takes text undo over item undo.
- Canvas stubs not judged: 'Open terminal', 'Open Triggers' navigation, the Back and pill toasts, the 'Edit…' link and the pairing checkbox.
- Ticking and unticking the permission bundle's terminals with real input, for lesson L5 ('nothing moves'). I read the code only.
- Motion and timing: whether the 500 ms guard is enough on a slow machine, and how the receipt appears.
- Browser page zoom: not run. Text scale 200% was checked through the canvas, and 320-wide reflow doesn't apply to a desktop window with a 640 px minimum.
- I didn't re-open the live screenshot in detail; round 1 compared the two, and this round's diff doesn't change the layout.
- Outside scope, seen in passing: in the existing sidebar, the Today card covers the 'background' and 'summaries' group headers at 900 px and 864 px tall, and names are cut even at 100% text. In the review chrome, the After Send note still says the next item opens 'with focus on its first control', and the kinds note still lists 'Approve both once' as a one-click row; both are out of date.
- One reviewer finds only some of the problems; a second reviewer, or a short usability test with the owner working through a real queue, will find more [NNG-HE].
