# Needs you: build handoff

Approved design: https://claude.ai/artifact/FhNy2vx85wp2qQ1hMaGins (full/screen.html, round 2,
approved 2026-12-03). Build to it, not from memory. It replaces the list + detail layout in
`crates/midna-app/src/ui/needs_you.rs`; the sidebar, pill, status bar and every
`needs_you.resolve` call stay.

This handoff is written by hand: the design had no blueprint, so there is no generated
spec.json, and GPUI has no tier-1 check command. Check each section by hand against the
canvas at the same size (Slate: `scripts/slate.sh`), in Twilight and Daylight.

## Layout

The pane is one scrolling list, max 860px wide, left-aligned, 24px side padding (12px below
900px). Top bar: "Needs you" + count + "Back Esc" (unchanged). No filter chips, no list
column, no footer of key hints.

## Sections, in order

1. **Group labels.** `DECIDE` approve or deny · `ANSWER` an agent is waiting on you ·
   `FIX` something stopped · `NOT SENT` the agent moved on · `NOTES` nothing to decide.
   Small uppercase `dim` text at the dot edge on a rule, count after the name (lesson L1).
   A group shows only when it has items; its subtitle reads "done" once all its rows are
   receipts.
   - Decide: Policy approval, Permission prompt, Webhook session, Rule removal, Run
     command, Setting change, Pairing, Nearby share.
   - Answer: Blocked, agent question (`question` set).
   - Fix: Failed exit, Secret needed. Notes: Note.
   - Not sent: an Answer row whose send failed.
2. **Row (closed).** 44px min. Status dot (need; err for Failed; hollow dim for Note; work
   when Not sent) · title, one line, semibold · meta line: kind in its colour (dim for
   Note), then `where · age` (plus "local only", plus a header chip like `IDs` for a
   question). One button at the right:
   - **Review** (opens the row) for Policy approval, Permission prompt, Run command, Rule
     removal, Setting change, Webhook session, Pairing.
   - **Answer** (opens the row) for questions.
   - Acts at once, with a dim glyph: `↻ Restart`, `↵ Accept` (share), `↵ Got it` (note).
     `Open Triggers ›` only navigates; the item stays until the secret is set.
   - Same-request permission prompts from several terminals are one row
     ("midna · 2 terminals").
3. **Row (open).** Raised surface with a 2px accent bar on the left; the title wraps
   (15px). The body sits under it, then the action bar right under the body (never at the
   window's bottom). Opening keeps the row under the pointer; opening from the sidebar,
   ⌘J or after a send scrolls its top to the pane top if it doesn't fit.
   - Question: options as cards (key badge A/B/C or 1/2/3, label, description), one Tab
     stop, arrows/letters pick; hint "Press A–C or the arrow keys to pick."; for a Blocked
     item whose text has the `A: … B: …` pattern, options are parsed from it with
     "Options read from the agent's message. Show as written"; reply field "Add a note,
     or reply in your own words" (structured question: "Other: answer in your own
     words"). Primary: `Send B ⌘↩` / `Send reply`, disabled until a pick or text.
   - Policy approval: detail text, the command in a code block, "Request …" line.
     Approve ⌘↩ / Deny ⌘⌫.
   - Permission prompt: the tool call in a code block, a tick per terminal asking (all
     ticked), "Show last terminal lines". `Approve both once ⌘↩` (count follows ticks) /
     Always allow / Deny ⌘⌫.
   - Setting change: Setting / Now (struck) / Change to (value + Edit…), the agent's
     reason. Save change / Keep current. Pairing: code digits + "Also let … drive this
     Mac". Run command: the lines + "Runs in …, as you, once it is idle". Run / Deny.
     Rule removal: the rule + reason. Remove rule / Keep rule. Failed exit: the output
     tail. Restart / Dismiss.
   - Right side of the bar: Open terminal ⌘O (when it has one) and ⋯ (same items as the
     right-click menu).
   - The bar is sticky at the pane's bottom edge when the open row is taller than the
     pane, with a top rule only while content passes under it.
4. **Receipt.** After an action the row becomes one line in place, ok-tinted: "✓ Sent B ·
   Widget band to T3676 …", with `Undo ⌘Z` for Dismiss, Deny, Keep, Decline, Mark done
   and Always allow (rule added), and Open terminal. Undo is a stack; ⌘Z takes back the
   newest. Receipts clear when the screen closes.
5. **Empty.** "Nothing needs you" with a green dot, one dim line, `Back to the terminal
   Esc`. After the last one: "That was the last one".

## Behaviour

- After a send or decision on the open row, the next row opens with focus on its **title
  row**, never on a button. ⌘↩ and ⌘⌫ are ignored for 500ms after a resolve.
- For Review rows, ⌘↩ / ⌘⌫ act only when focus is inside the row's body or action bar; from
  the title row ⌘↩ moves focus to the primary button with the hint "Press ⌘↩ again to …".
- A one-click action on a closed row resolves only that row; the open row and focus stay
  (focus goes to the receipt's first link, else the next row below).
- Esc in the reply field returns focus to the row's title row; Esc elsewhere goes back.
- ↑/↓ on title rows move between rows (the one you land on opens). ⌘J opens the next.
- Send failed (the agent isn't at its prompt): the row moves under Not sent with an err
  box "Not sent. <terminal> isn't waiting at its prompt any more …", keeps pick and note,
  leaves the counts; its sidebar row shows working. Primary: Open terminal ⌘↩; also "Send
  when it asks again" (queues the answer with `queue.add`). Menu: Open terminal, Send when
  it asks again, Copy question, Discard pick and note.
- Counts (header, pill, project badges) count rows, not terminals, and never Notes or Not
  sent rows.
- Right-click / Shift+F10 on a row: kind's actions, Open terminal, Copy, Dismiss (for a
  question: "Dismiss (agent keeps waiting)").

## New capability

- **Reply / Send** to a Blocked item types the picked letter (and note) or the reply into
  the agent's terminal and presses Return (session input), only while the agent is at its
  prompt. Structured questions use `session.answer_question`.

## Theme

Twilight / Daylight tokens from `midna-proto/src/themes.rs`. Two changes: the light `need`
colour goes to `#844600` (contrast on its tint), and a new `edge` colour for option cards
and the reply field (light `#858C99`, dark `#646C80`); `line` stays for dividers. Buttons
and the top/status bars use min heights so 200% text grows them; the sidebar widens with
text size (264px at 100%, up to 360px).

## Check

Per section, compare a Slate shot with the canvas at the same size in both themes
(macbook 1440×900 and the 640×480 minimum), states: two, many, kinds, failed, empty. Then
one ultrahand review of the running build.
