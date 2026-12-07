## Verdict

R1 is mostly fixed and R2 is fixed. But the fix moves the hints into floating popovers next to the path, and those now cover the text the user is typing. At the minimum size they also push the Undo control out of the window.

I reviewed the screen as a macOS desktop app on the local canvas build (index-2.html). I used it with real mouse and key input at 1440×900 (macbook) and 640×480, in dark and light, at 100% and 200% text, and measured each view with inspect. Screenshots are in rounds/1/shots2.

**First look:** the terminal still dominates and the screen reads as organised. Moving the status-bar hint next to the path helps: the explanation is now where the user is looking.

**R1 ("done typing a path"):** mostly resolved. The rule is now visible and predictable: a hint above the path says "Flutter Engineer.docx found · a space folds it into a chip". The fold still happens while the user is typing, though, and nothing undoes a fold that comes too early.

**R2 (Edit path):** resolved. Editing now has the chip's outline and its own hint ("Editing path · ↩ done · esc cancel"). Real Enter and Esc both leave the mode. Clicking inside the path keeps you editing.

**Counts:** 0 Catastrophe, 1 Major, 3 Minor, 1 Cosmetic.

**Top problem:** at 640×480 the new floating Undo pill sits at the cursor near the right edge and runs off the terminal. Only "Removed Flutter Engineer.docx" shows; the Undo button and ⌘Z are cut by 40–58px. Close behind it, the hints cover the user's own prompt text: at 640 they hide the whole "Here is the job description:" line.

## Findings

### R1 · 3 Major · Undo pill runs off the terminal at narrow widths
- **Element:** Pasted path in Claude's prompt › prompt line › .hint.undo "Removed Flutter Engineer.docx · Undo ⌘Z" (state "Removed (⌫ once)"), 640×480 dark; any width where the cursor sits near the right edge
- **Evidence:** Confirmed
- **Problem:** The pill is now anchored with left: 0 at the cursor and white-space: nowrap. At 640×480 the cursor is near the right edge, so the pill runs past the terminal: inspect reports the Undo button cut by 40px and its ⌘Z by 58px, and the screenshot shows only "Removed Flutter Engineer.docx". The way to get back a 100-character path someone typed by hand can't be seen or clicked, and the shortcut isn't shown either.
- **Principle:** User control and freedom: undo stays visible and reachable [NNG-H3]. Reflow: an overlay stays inside its container [WCAG-1.4.10]. Undo lasts long enough to reach [WCAG-2.2.1].
- **Fix:** Keep the pill inside the terminal. Clamp its left edge so its right edge stays at least 8px inside the terminal: in script, left = min(0, termRight − 8 − pillRight); in CSS, also set max-width: calc(100cqw − 32px). If it still doesn't fit, shorten the label to "Removed · Undo ⌘Z" and drop the file name before the button, so the button is always the part that stays.

### R2 · 2 Minor · The new hint popovers cover the user's own prompt text and cut off at 200% text
- **Element:** Pasted path in Claude's prompt › prompt line › .hint (states "Typing a path", "Edit path ⌘E" and "Removed"), 1440×900 and 640×480, both schemes, 100% and 200% text
- **Evidence:** Confirmed
- **Problem:** The hint sits 4px above the start of the path, on the terminal row above it, which holds the user's own message. At 1440×900 it hides "mobile security experience and". At 640×480 the path starts a new line, so the hint covers all of "Here is the job description:" (only the ":" shows) while the user is still writing that sentence. At 200% text the hint doesn't wrap, and inspect reports it cut by 176px: the part that explains the rule ("a space folds it into a chip") is lost.
- **Principle:** Nothing covers or moves around the work, and messages go in a line that's already there [LESSONS L5]. Text resizes without loss [WCAG-1.4.4]. Help in context [NNG-H10].
- **Fix:** Draw the hint on a row that holds no user text. Put it in the CLI's bottom rule row (the ─── line under the prompt, above "Opus 5.5 · $0.00"), lined up with the cursor's x and clamped to the terminal's width. That row is already there, so nothing moves (L5). Let it wrap: change white-space: nowrap to normal, with max-width: calc(100cqw − 32px). Put the instruction first ("Space folds · Flutter Engineer.docx found") so it survives truncation. Do the same for the editing and Undo hints.

### R3 · 2 Minor · A space still folds the path mid-typing, and an early fold can't be undone
- **Element:** Pasted path in Claude's prompt › prompt line › typed path (state "Typing a path" → "Folded into a chip"), all sizes
- **Evidence:** Likely
- **Problem:** R1 is mostly resolved: the user now sees when a path is complete and which key folds it. Two parts remain. (1) The fold fires on the space that starts the user's next word, so about 100 characters collapse while they are typing: at 640 the text under the cursor jumps up two lines. (2) A shorter path can already exist when the user means a longer one ("~/Projects" exists, but they're typing "~/Projects Archive/plan.md"), or the path may be a folder. Then the space folds too early, and no state shows how to get the text back. The canvas has no state for this, so the problem is inferred.
- **Principle:** Error prevention and user control: an automatic action needs an easy undo [NNG-H5] [NNG-H3]. Nothing moves around the work [LESSONS L5].
- **Fix:** Add a state, "Folded too soon": a ⌫ (or ⌘Z) right after an automatic fold unfolds the chip back to text with the space kept, and later spaces don't fold that path again. Show this as the first line of the hint once the chip folds ("⌫ unfold"), for 3 s or until the next key. Only fold when what's typed resolves to a file, never a folder, unless the owner wants folders as chips (see review-1 R4).

### R4 · 2 Minor · Esc on an edit started from a missing file shows the file as found
- **Element:** Pasted path in Claude's prompt › "File gone, clicked" › Edit path ⌘E › Esc, 1440×900 dark
- **Evidence:** Confirmed
- **Problem:** I opened the warning chip's menu, clicked Edit path, then pressed Esc with a real keypress. The state went to "Folded into a chip": a normal blue chip with no ⚠. Cancelling an edit should leave things as they were. Instead the chip says the missing file is fine, and Claude would get a path that doesn't exist. The design also has no state for pressing Enter on an edited path that still doesn't resolve.
- **Principle:** Visibility of system status: don't report success you didn't have [NNG-H1]. Help users recognise and recover from errors [NNG-H9].
- **Fix:** Have Esc return to the state the edit started from: keep editFrom = canvas.state before 'editing', and on Esc call setState(editFrom === 'missingopen' ? 'missing' : 'line'). Enter goes to 'line' only when the edited path resolves. Add a state, "Edited path not found", that stays in edit mode with the hint "No file at this path · esc cancel" in var(--need).

### R5 · 1 Cosmetic · Chip truncation can't show an ellipsis on an inline-flex chip
- **Element:** Pasted path in Claude's prompt › prompt line › .pchip with a long file name (no state shows it)
- **Evidence:** Likely
- **Problem:** The diff gives .pchip max-width: 34ch, overflow: hidden and text-overflow: ellipsis. But the chip is display: inline-flex, and text-overflow doesn't apply to a flex container's anonymous text item. A long name would be cut off hard, mid-letter, with no ellipsis. The canvas has no long-name state, so this comes from reading the code.
- **Principle:** Consistency and standards [NNG-H4].
- **Fix:** Wrap the name in a span, <span class="nm">, styled min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap. Then add a "Long file name" state to confirm it at 640 wide.

## What works

- Edit mode now looks different from typing (it has the chip's outline and its own "↩ done · esc cancel" hint), and real Enter and Esc both leave it. Clicking inside the path keeps you editing. This resolves R2.
- There's now a clear rule for when a path is finished: "found · a space folds it into a chip" appears next to the path, and the dim status-bar line is gone. Most of R1 is resolved.
- The menu now handles the keyboard well: Tab and Shift+Tab stay inside it, and Esc closes it and puts focus back on the chip. The new "File gone" chip and menu clearly explain what's wrong and offer Edit path and Remove.
- At 640×480 with 200% text, the menu now fits inside the terminal and scrolls, and its preview hides.

## Not checked

- Real terminal behaviour: whether Midna can catch Enter, Esc, Space and ⌫ before the Claude Code CLI gets them, and draw hints on the CLI's rows. The canvas is HTML. R3 (reflow) is still open and accepted.
- How a typed path is resolved live (file-system lookup timing, folders, partial matches). The canvas doesn't simulate it, so finding R3 is inferred.
- Screen reader output for the new role=status hints, and for the warning chip.
- Sizes between 640 and 1440 other than those listed, the 2560×1440 maximum, and browser page zoom. Inspected: 1440×900 dark, and 640×480 in dark, light and dark at 200% text.
- Motion: the fold, unfold and hint animations, and reduced motion.
- Quick Look, Copy path and Reveal in Finder are stubs in the prototype.
- The composition audit script wasn't run. Composition was judged from screenshots, because the change only adds small hints.
- One reviewer finds only some of the problems. A second reviewer, or the owner using a real build, will find more [NNG-HE].
