## Verdict

This is a native macOS attach sheet, reviewed as a desktop pointer-and-keyboard design. I drove the canvas with real input at 1440×900, 720×900 (tray only) and 640×480, and looked at 2560×1440. I used light and dark, 200% text at 1440 and 640, and most of the listed states. First impression: it reads as organised. Blurred, the waveform leads, then Add to chat, with the notes and transcript clearly separate, and it matches the existing image sheet. Scrubbing, zooming, range grips and the overview all work. There are 16 findings: 1 catastrophe, 5 major, 9 minor and 1 cosmetic. The top problem is that Record (or a bare R) replaces the open clip and its notes, with no warning and no way back. After that come undo losing typed text, Esc during a drag, the broken tray in windows under 840 wide, and Esc from Edit detaching the clip. Every finding is in the audio design made this round, so each is marked "caused by this round". I saw no problems outside the scope.

## Findings

### R1 · 4 Catastrophe · Recording wipes the open clip and its notes
- **Element:** The sheet › strip › Record, and the R key; recording › Discard, Stop. 1440×900, clip with notes
- **Evidence:** Confirmed
- **Problem:** Caused by this round. With an annotated clip open, pressing R starts recording at once and the clip disappears from the strip. Discard then lands on "Nothing added yet". Stop shows only "Recording 1.m4a" with no notes. The first clip and all its notes are gone, with no confirmation or undo, and one stray unmodified key is enough to start it.
- **Principle:** User control and error prevention: in-app actions keep the user's work [NNG-H3] [NNG-H5]
- **Fix:** Add a recording as a new strip item below the existing clips, and keep those clips visible while recording. Discard returns to the previously selected clip with its notes, and shows the empty state only if the strip was empty. Make Discard undoable for recordings longer than a few seconds. Change the shortcut from R to a modified key such as ⇧⌘R.

### R2 · 3 Major · Undo throws away note text and can't be redone
- **Element:** The sheet › Notes › edit, delete, ⌘Z. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Text edits aren't undo steps. I deleted note 2, added words to note 1, then pressed ⌘Z: note 2 came back, but the new words in note 1 were lost. After adding a note and typing in it, ⌘Z removed the note and its text, and ⇧⌘Z did nothing. Deleting is one click with no sign that undo exists.
- **Principle:** Undo and redo, unsaved input survives in-app actions [NNG-H3]; standard shortcuts work [MS-KBD]
- **Fix:** Push an undo step when a text edit is committed, so ⌘Z reverses only the last change. Add a redo stack on ⇧⌘Z. After a delete, show "Note 2 removed · Undo ⌘Z" until the next action.

### R3 · 3 Major · Esc during a drag closes the sheet and still makes a note
- **Element:** The sheet › waveform › drag to mark a range. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Pressing Esc while dragging a range closed the whole sheet, and releasing the mouse then added an empty 0:21.9–0:23.0 note behind it. The code has no Esc handling for any drag, so grips, scrubbing and the overview have the same gap.
- **Principle:** Drags can be cancelled; Esc cancels only the transient action [NNG-H3] [MS-KBD]
- **Fix:** While a drag is active, Esc ends it and restores the starting state: no new range, the old grip time, the old playhead or the old view. The sheet stays open and the later mouse release is ignored. Only an Esc with no drag closes the sheet.

### R4 · 3 Major · The tray screen collapses below 840 wide
- **Element:** Under the terminal › whole screen and tray. 720×900 (Mac half) and 640×480
- **Evidence:** Confirmed
- **Problem:** Caused by this round. When the sidebar hides, the main pane falls into the zero-width first column. The terminal becomes a strip of 3–4 letters, the tray border is a thin sliver, and its text and buttons spill outside it. The rest of the window is blank.
- **Principle:** The layout reflows across the whole window range [HIG-MACOS]; the order holds as it narrows [SCR-6]
- **Fix:** Under 840, set .app to grid-template-columns: 1fr and put .main and .status in column 1. Let the tray fill the pane less its 14px margins, with Edit and Remove on one row under the text when they don't fit beside it.

### R5 · 3 Major · Edit then Esc detaches the clip from the chat
- **Element:** Under the terminal › tray › Edit, then The sheet › Close / Esc. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. The clip was attached and waiting in the tray. I opened it with Edit, changed nothing and pressed Esc, and the tray was gone. A person who only wanted to check the notes would send their next message without the audio. The only sign is a brief "Kept as a draft" toast.
- **Principle:** Cancel returns to the previous state [NNG-H3]; prevent slips [NNG-H5]
- **Fix:** Remember whether the clip was attached when the sheet opened. If it was, Close and Esc leave it attached with the edits saved, and the header button reads "Done". Only the tray's Remove detaches it. Keep the draft behaviour for clips that were never attached.

### R6 · 3 Major · No way to remove a clip, and no design for several items
- **Element:** The sheet › strip, all clip states
- **Evidence:** Confirmed
- **Problem:** Caused by this round. The image sheet has an × on each thumbnail, but the audio thumbnail has no remove control, menu or key. A wrong file can't be taken out from inside the sheet. The design also never shows two clips, or an image next to a clip, though its title is "Add image or audio" and its strip offers more items.
- **Principle:** Consistency with the existing sheet [NNG-H4]; user control [NNG-H3]
- **Fix:** Put the same 24px × on the thumbnail's top-left on hover, focus and selection, plus Remove in its right-click menu, with undo. Add a state with one image and two clips, showing selection, ⌘↑/⌘↓ switching, and a "Sends as · 1 image, 2 clips, 5 notes" summary.

### R7 · 2 Minor · You can't look back while the clip plays
- **Element:** The sheet › waveform, zoomed in, playing. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. At about 340% with the playhead at 0:28, panning left during playback snapped the view straight back to the playhead. Panning ahead holds. You have to pause to look at an earlier part, which works against the zoom and scrub request.
- **Principle:** User control and freedom [NNG-H3]
- **Fix:** Once the user pans or drags the overview, stop following until they seek, press Play again or click a small "Follow playhead" button. Page the view only while following is on.

### R8 · 2 Minor · Focus is lost when the sheet closes
- **Element:** The sheet › Close, Add to chat; Under the terminal › Remove
- **Evidence:** Confirmed
- **Problem:** Caused by this round. After each of these, focus lands on the page body. Pressing ⌘I right after Close did nothing in the prototype, although the toast says "⌘I opens it again".
- **Principle:** Closing a dialog returns focus [WCAG-2.4.3] [desktop:APG-DIALOG]
- **Fix:** After Close, Add to chat and Remove, put focus in the terminal prompt so ↩ sends straight away. Handle ⌘I and ⌘E at window level, whatever has focus.

### R9 · 2 Minor · Pins close together hide each other
- **Element:** The sheet › waveform › pins. 1440×900, Fit
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Notes at 0:14.5 and 0:15.1 put pin 3 over pin 2, hiding its number and most of its target. In a longer clip at Fit, notes many seconds apart would overlap the same way.
- **Principle:** Targets stay visible and hittable [WCAG-2.5.8] [NNG-FITTS]
- **Fix:** When pin centres are under 24px apart, offset the later pin to a second row with its line still at the true time. For three or more, show a count pin that zooms to those notes when clicked.

### R10 · 2 Minor · The wheel gets stuck on the waveform in short windows
- **Element:** The sheet › waveform, zoomed in. 640×480
- **Evidence:** Confirmed
- **Problem:** Caused by this round. At this height the middle pane itself scrolls to reach the transcript. At Fit, the wheel over the waveform scrolled it 300px. At 150% the same wheel moved it 0px, because vertical scrolling is turned into a sideways pan.
- **Principle:** Scrolling hands off to the parent [HIG-SCROLL]
- **Fix:** Pan the waveform only with horizontal scroll or ⇧+wheel, and let vertical scroll move the pane. Keep ⌘+wheel and pinch for zoom.

### R11 · 2 Minor · The overview strip does two different things on click
- **Element:** The sheet › waveform › overview strip
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Read in the code: at Fit, a click on the overview moves the playhead. Once zoomed in, the same click moves the view and leaves the playhead alone. Nothing on screen says which will happen, so scrubbing from the overview works only some of the time.
- **Principle:** Consistency and standards [NNG-H4]
- **Fix:** Make a click on the overview always move the playhead and bring it into view. Keep dragging the window to pan and dragging its edges to zoom.

### R12 · 2 Minor · Some expected keys do the wrong thing or nothing
- **Element:** The sheet › note text; ruler slider
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Note text is exposed as a button, but Space on it starts playback instead of opening the note. On the ruler slider, Page Up did nothing to the playhead and scrolled the canvas behind. Larger steps exist only as ⇧+arrow, which isn't shown anywhere.
- **Principle:** Buttons work with Enter or Space [WCAG-2.1.1]; sliders support Page Up and Page Down [APG-SLIDER]
- **Fix:** When a note's text has focus, Space opens it for editing. On the ruler, Page Up and Page Down move 5 seconds, or a tenth of the visible span when zoomed in.

### R13 · 2 Minor · "Write a note" placeholder is too faint in dark mode
- **Element:** The sheet › Notes › new note field, dark
- **Evidence:** Confirmed
- **Problem:** Caused by this round. The placeholder measures #757575 on #1D2130, a ratio of 3.47:1. It is the only prompt in a newly added note.
- **Principle:** Text contrast of at least 4.5:1 [WCAG-1.4.3]
- **Fix:** Set ::placeholder to var(--dim) with opacity 1. That is #9AA2B3 in dark, about 6:1 on this background.

### R14 · 2 Minor · Note text target is under 24px
- **Element:** The sheet › Notes › one-line note text. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. One-line notes have a 22px-high edit target directly above the Play time button. It fails both the size and the spacing test, so a slightly low click plays the clip instead of editing.
- **Principle:** Target size minimum 24×24 [WCAG-2.5.8]
- **Fix:** Give .note .tx a min-height of 24px and leave a 4px gap above the time button.

### R15 · 2 Minor · "Paste or drop" opens a file picker when clicked
- **Element:** The sheet › strip › Paste or drop
- **Evidence:** Confirmed
- **Problem:** Caused by this round. The tile names two things a click doesn't do, and its result, the file picker, is never mentioned. People looking for "Choose file" in a sheet that already holds a clip won't find it, although the empty state has that button.
- **Principle:** The label matches the result [NNG-H2]; same action, same name [NNG-H4]
- **Fix:** Label the tile "Add file…" with ⌘V under it, and set its tooltip to "Choose a file, or paste or drop one here".

### R16 · 1 Cosmetic · The only scrub hint disappears in narrower windows
- **Element:** The sheet › header hint. Under 960 wide
- **Evidence:** Confirmed
- **Problem:** Caused by this round. "Click to pin a note, drag to mark a range. Drag the ruler to scrub." is hidden below 960 wide. A click on the waveform adds a note rather than moving the playhead, so someone used to audio players gets a surprise note and no explanation.
- **Principle:** Recognition rather than recall [NNG-H6]
- **Fix:** Under 960, keep a short form on one line, "Click: note · Drag: range · Ruler: scrub", and add a "Drag to scrub" tooltip to the ruler at every size.

## What works

- The sheet keeps the image sheet's layout, pins, dashed ranges, notes list and "Sends as" preview, so audio feels like the same tool.
- The scrub and zoom request is well covered: a ruler with a live time, −/Fit/+, ⌘+ ⌘− ⌘0, zoom to a note, and an overview with edge handles. Range grips also kept the note text being edited.
- Notes, waveform and transcript stay linked: noted words are highlighted in the transcript, and times in both lists jump or play.
- The failed, unreadable-file and microphone-off states say what happened in plain words and give a way forward.

## Not checked

- Real audio playback, recording, microphone permission and transcription: all simulated in the prototype.
- Real paste, file drop and the file picker: they are stubs here, so multi-file adding and drop feedback weren't tested.
- Clips longer than 48 seconds: zoom limits, pin crowding and transcript length on a 10-minute or hour-long file are unknown.
- VoiceOver output, native macOS menus and real trackpad pinch.
- The "No speech in the clip" state was read in the code only. The "Microphone is off" state was read in the code and captured, but its screenshot wasn't inspected.
- The Windows and browser presets, the 320×256 check, and the composition audit at the smallest size. The audit was run at 1440×900 only.
- Keyboard-opened context menus (Shift+F10), Option-drag panning and overview edge dragging were read in the code, not driven.
- Users and the primary task weren't stated in the brief. I assumed a developer sending an annotated voice clip to an agent.
- One reviewer finds only some of the problems. A second reviewer or a short usability test would find more.
