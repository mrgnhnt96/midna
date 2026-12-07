## Verdict

I reviewed this as a macOS desktop app (pointer and keyboard) at 1440×900 (macbook, large width), 2560×1440 and 640×480, in dark and light, at 100% and 200% text. The evidence is the local canvas build, driven with real mouse and key input through drive.mjs, plus a reading of the screen's HTML, CSS and script. At first glance the screen is well organised. Even blurred, the terminal is plainly the main content. The chip is a small, quiet blue pill in the prompt line, and the menu is a tidy macOS-style popover: a preview with the name, path, type and size on top, then four actions, then Remove set apart below a divider. The owner's notes from this round have been answered: there is a preview, the "Claude reads it from this path" line is gone, there is an Edit path command, and the design gives a rule for when a typed path is finished. Where it's weak is the states around typing and editing. The rule "folds into a chip when the cursor moves off it" doesn't say where a path with spaces ends. It also makes the text jump while you're still typing, and it's only explained in a dim line in the status bar. Edit path has no way to confirm or cancel, and Enter would send the prompt to Claude. Folding a 100-character path into a short chip also assumes Midna can reflow the CLI's own text on the terminal grid, which an overlay probably can't do. Counts: 0 Catastrophe, 3 Major, 5 Minor, 1 Cosmetic. The top problem is R1: nobody can tell when a typed path will fold or where it ends, and the text jumps when it does.

## Findings

### R1 · 3 Major · "Done typing a path" is unclear and the fold makes text jump
- **Element:** Pasted path in Claude's prompt › prompt line › typed path (state "Typing a path"), all sizes, both schemes
- **Evidence:** Confirmed
- **Problem:** This is the owner's own question ("How do you know that I am done with it?"). The answer the design gives is "folds into a chip when the cursor moves off it", and it doesn't settle it. This path has a space in it ("Flutter Engineer.docx"). After "…/Flutter" plus a space, the cursor is still on the path, so you can't tell whether the next word belongs to the path or to your sentence. When the fold does happen, it's usually while you're typing the next word: about 100 characters collapse into a 22-character chip, and the text under your cursor shifts left and up by a line or two. At 640 wide the path takes three lines. The owner has already called layout that moves under them "jarring" (LESSONS L5).
- **Principle:** Visibility of system status and error prevention: the user can't predict when the system acts [NNG-H1] [NNG-H5]. Cognitive walkthrough question 4: what the action did isn't clear [NNG-CW]. Nothing moves around what the user is working on (LESSONS L5).
- **Fix:** Make the end of a path a rule the user can see and control. (1) A path is complete at the longest prefix that names an existing file. Keep the dotted underline only on that prefix, so typing " Engineer.docx" extends it and " and summarise" doesn't. (2) Fold only on a deliberate boundary: when the user presses Tab while the cursor is at the end of a resolved path, or when they send the message. Never fold just because the cursor moved on while they're typing. (3) Put the hint next to the path, not in the status bar: a small `.hint` popover above the path reading "⇥ fold into chip", while the path resolves. Add a fourth state, "Path resolved, not yet folded", so the owner can see it.

### R2 · 3 Major · Edit path has no confirm or cancel, and Enter would send the prompt
- **Element:** Pasted path in Claude's prompt › prompt line › path in state "Edit path ⌘E", 1440×900 dark
- **Evidence:** Confirmed
- **Problem:** ⌘E unfolds the chip into raw text with the cursor inside it. The edit state looks exactly like "Typing a path": same dotted underline, same status-bar line. Pressing Esc did nothing, and the state stayed "editing". The only way out is moving the cursor off the path or clicking somewhere else. People who "edit" something expect Enter to confirm and Esc to cancel. In this terminal, Enter sends the whole message to Claude, half-edited path included, and there's no way to go back to the original path.
- **Principle:** User control and freedom: a mode needs a clear way out and a way to cancel [NNG-H3]. Error prevention [NNG-H5]. Keyboard: Esc cancels transient UI [MS-KBD].
- **Fix:** Make editing a visible mode. Draw the path inside the chip's outline (border color-mix(var(--work) 55%), background color-mix(var(--work) 13%)) so it reads as "editing this chip". Show an inline hint after it: "⏎ done · esc cancel". While editing, catch Enter and Esc in Midna instead of passing them to the CLI. Enter re-folds the chip with the new path. Esc puts back the path from before ⌘E. When the edit is finished, check the path (see R4).

### R3 · 3 Major · Folding the path assumes Midna can reflow the CLI's text
- **Element:** Pasted path in Claude's prompt › prompt line › chip (state "Folded into a chip"), all sizes
- **Evidence:** Likely
- **Problem:** The mock shows the chip taking the place of the full path, with the line closing up around it. In the real app, the Claude Code CLI owns that input line. It still holds the full 100-character path and wraps and places the cursor by it. An overlay drawn on the grid can cover the path's cells, but it can't pull the text that follows back to the chip. The likely result is a chip followed by a run of blank cells, or text typed after the chip landing a line or more further on. That isn't what the owner approved. The design doesn't show what happens to those leftover cells.
- **Principle:** Match between the system and the real world: the design should show what the product can actually display [NNG-H2]. Consistency: an overlay shouldn't contradict the cursor position the user sees [NNG-H4].
- **Fix:** Draw the folded state on a real grid, and pick one of two answers. (a) The chip covers the path's own cells: the file icon and name in the first cells, and the rest of the path's cells as a quiet dim fill (a 1px rule, or ··· in var(--dim)), so the cursor and later text stay where the CLI puts them. (b) Keep the path as text and style it in place: directory part in var(--dim), file name in var(--fg) 600 with the file icon before it, the whole span clickable for the same menu. Both fit the grid with no reflow. Check with the Rust side that cells can be restyled or covered.

### R4 · 2 Minor · No design for a missing file or other path cases
- **Element:** Pasted path in Claude's prompt › prompt line › chip and menu: data states
- **Evidence:** Confirmed
- **Problem:** Every state assumes the path names a file that exists, has a preview, and is the only path in the message. There's no design for a typed path that doesn't exist (a typo, or a Messages attachment that was cleared out), a folder, a file with no preview, a very long file name at 640 wide (the chip is white-space: nowrap), or two paths in one message. For the last case it's unclear which chip ⌘E and ⌫ act on. Without these, someone who mistypes a path gets no warning, and Claude receives a bad path.
- **Principle:** Help users recognise and recover from errors [NNG-H9]. Error prevention [NNG-H5]. Each data state is designed (pass 7).
- **Fix:** Add states for: (1) Path not found: no chip, and the underline in var(--need) with a hint "No file at this path". Or, if the file went missing after folding, a chip with a ⚠ icon, border var(--need), and a menu heading "File not found" that offers Edit path and Remove. (2) A folder: folder icon, menu without Quick Look, "Open in Finder". (3) No preview: a file-type glyph in the 76×98 tile. (4) Long name: cap the chip at 32ch and truncate the middle ("Flutter Eng…neer.docx"). (5) Two chips: ⌘E and ⌫ act on the chip touching the cursor, and that chip shows the 2px accent ring.

### R5 · 2 Minor · File menu loses focus and stays open; no keyboard route to open it from the prompt
- **Element:** Pasted path in Claude's prompt › file menu (state "Clicked (menu)"), 1440×900 dark
- **Evidence:** Confirmed
- **Problem:** With the menu open, Tab walked through every item and then out into the page behind, and the menu stayed open with focus outside it. Esc closed the menu, but focus went to the canvas stage, not back to the chip or the prompt. In a terminal, Tab belongs to the CLI, so in the real app the chip can't be a Tab stop. The design shows no key that opens this menu from the prompt. Quick Look, Copy path and Reveal in Finder can only be reached with the mouse.
- **Principle:** Keyboard access [WCAG-2.1.1]. Focus order and focus return [WCAG-2.4.3]. A menu is one tab stop with arrows inside, and Esc closes it and returns focus [MS-KBD] [desktop:APG-DIALOG].
- **Fix:** Make the menu modal while it's open: Tab and Shift+Tab move between items like the arrows (or close the menu). Esc and a click outside close it and return focus to the terminal, with the cursor just after the chip. Add a keyboard way to open it: when the cursor is touching a chip, ⌘↩ (or Shift+F10) opens the menu for that chip. Show this in the chip's hover tooltip ("⌘↩ options") and in the ⌘K command list as "File: Quick Look / Copy path / Reveal in Finder".

### R6 · 2 Minor · The only fold hint is a dim line in the status bar, and it clips at small sizes
- **Element:** Pasted path in Claude's prompt › status bar › .shint (states "Typing a path" and "Edit path ⌘E"); 640×480 at 100% and 200% text
- **Evidence:** Confirmed
- **Problem:** The only explanation of how a path becomes a chip is 11px text at the bottom-left of the window, about 60–100px below and well to the left of where the user is looking (the cursor). At 640×480 the status bar's items wrap to two lines inside its fixed 26px height, and inspect reports every item cut by 3px. At 200% text they're cut by 18px and unreadable. The design defines a `.hint` popover style next to the cursor, but nothing uses it.
- **Principle:** Help in context, where it's needed [NNG-H10]. Visibility of system status [NNG-H1]. Resize text [WCAG-1.4.4].
- **Fix:** Move the hint into the `.hint` popover just above the path's start (bottom: calc(100% + 4px)). Keep it to one short line, such as "📄 Flutter Engineer.docx · ⇥ fold", and drop the status-bar copy. If the status bar keeps any of it, let the bar grow (min-height: 26px, no fixed height) and give the hint text-overflow: ellipsis, so it never wraps under the window edge.

### R7 · 2 Minor · At 200% text the menu runs off the top of the terminal
- **Element:** Pasted path in Claude's prompt › file menu at 640×480, 200% text, dark
- **Evidence:** Confirmed
- **Problem:** The menu always opens upward from the chip and has no maximum height. At 640×480 with 200% text, the preview tile (the Quick Look button), the file name and the path run up under the header and past the top of the window: inspect puts the tile at y=71 and reports the name, path and preview cut by 137–211px. The preview the owner asked for disappears at this size. At 100% text, 640×480 fits.
- **Principle:** Resize text [WCAG-1.4.4] and reflow [WCAG-1.4.10]. An overlay stays inside the screen when it's resized (pass 7).
- **Fix:** Give the menu max-height: calc(100% of the terminal − 24px) with overflow-y: auto on its body. Flip it below the chip when there isn't room above (the chip sits low, so in practice also let it slide up to the terminal's top edge). When it's under 300px tall, hide the 76×98 preview tile and keep the name, path and size, so the actions always stay in view.

### R8 · 2 Minor · The Undo pill sits where the next character goes and has no lifetime
- **Element:** Pasted path in Claude's prompt › prompt line › "Removed Flutter Engineer.docx · Undo ⌘Z" (state "Removed (⌫ once)"), 1440×900 dark and light
- **Evidence:** Confirmed
- **Problem:** After a single ⌫ removes the whole path, the Undo pill is drawn inline, right after the cursor. That's exactly where the next character typed will land on the grid. It also makes the line about 2px taller, so the prompt block moves up (the first line goes from y=748 to y=746 at 1440). The design doesn't say how long the pill stays, what typing does to it, or whether ⌘Z still works after the next keystroke. Losing a 100-character path you typed by hand is expensive.
- **Principle:** Undo lasts long enough to read and reach, or until the next action [NNG-H3] [WCAG-2.2.1]. Nothing moves around the work (LESSONS L5).
- **Fix:** Draw the pill as a floating `.hint` above the prompt line (position: absolute; bottom: calc(100% + 4px)), so it takes no cells and doesn't change the line height. Keep it until the user types something other than ⌘Z, or for 8 s, whichever comes later. Have ⌘Z put the chip back for as long as the CLI's input still matches, not only while the pill is showing.

### R9 · 1 Cosmetic · The preview tile duplicates Quick Look and turns lilac when it has focus
- **Element:** Pasted path in Claude's prompt › file menu › preview tile (button.thumb), 1440×900 light
- **Evidence:** Confirmed
- **Problem:** The preview tile and the "Quick Look" row are two menu items that do the same thing, so it takes an extra arrow press to get past them. Opening the menu puts focus on the tile, and the menu's focus style (an 18% accent background) turns the white page preview lilac. That also drops its small text to 3.6:1 in light mode and puts the "space" badge over "Requirements". The preview stops looking like the document.
- **Principle:** Aesthetic and minimalist design: each element earns its place [NNG-H8]. Consistency [NNG-H4].
- **Fix:** Take the tile out of the menu's item list (tabindex=-1, not a menuitem; a click still opens Quick Look) and put initial focus on the "Quick Look" row. If the tile stays focusable, mark its focus with a 2px var(--accent) border, keep the #FFFFFF background, and leave out the "space" badge, since the row already shows the shortcut.

## What works

- The chip is quiet and fits the line. It's a small 12px icon and name in a soft blue outline, and in both schemes the terminal stays the dominant content. The full path shows as a tooltip on hover.
- The menu does what the owner asked: a real preview, the name, the full path, the type and size, then Quick Look, Edit path, Copy path and Reveal in Finder, with Remove set apart below a divider. The arrow keys move through the items and wrap at the ends.
- The menu flips to align right when it would run past the terminal (checked at 640×480), and inspect found no text-contrast failures in the app UI in either scheme. The only one was in the small preview tile, covered in R9.
- Removing a chip is undoable with a visible Undo ⌘Z, which matches how images behave.

## Not checked

- Real terminal behaviour: whether Midna can hide or restyle the CLI's cells, what Enter, Tab, ⌫ and ⌘Z do in Claude Code, and how the CLI wraps the path. The canvas is HTML, so R3 and the Enter part of R2 are inferred.
- Quick Look, Copy path, Reveal in Finder, and the menu's space and ⌫ shortcuts. These are stubs in the prototype: pressing Space or Backspace in the open menu did nothing.
- How a path is detected while typing (live file-system lookup, speed), and pasting or dropping a path. Neither is simulated.
- Screen reader output: whether the chip, the menu and the Undo status are announced. VoiceOver wasn't run.
- Motion: the fold and unfold animation, and the blinking cursor under reduced motion.
- Browser page zoom and the presets between 1440 and 2560 other than those listed. Inspected: 1440×900, 2560×1440 (open state only) and 640×480.
- The composition audit script (audit.mjs). Composition was judged from screenshots, because the screen has one new element.
- Hover state, checked by screenshot only. Focus-ring contrast on the chip and menu items, which wasn't measured.
- One reviewer finds only some of the problems. A second reviewer, or the owner using a build in real Claude Code sessions, will find more [NNG-HE].
