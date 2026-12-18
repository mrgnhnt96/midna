## Verdict

This is a native macOS attach sheet, reviewed as a desktop pointer-and-keyboard design. I drove the changed strip with real input at 1440×900 (light and dark), 640×480 (100% and 200% text) and 2560×1440 (dark, image and two clips). I tested it at Fit and zoomed in, paused and playing, and with a note being edited.

First impression: still organised. The waveform leads, and the round adds no new controls.

The request is mostly met. Dragging the strip's body now scrubs the whole clip at any zoom, the waveform follows, and the drag holds at the end when the pointer leaves the window. The main gap is that "across everything" fails at the zoom handles. A drag from the very start of the clip, or from the playhead when zoomed in, changes the zoom and leaves the playhead where it was.

There are 4 findings: 1 major, 2 minor and 1 cosmetic. All are caused by this round; in R1 the handles themselves were already there. I saw no problems outside the scope.

## Findings

### R1 · 3 Major · Scrubbing from the clip's start, or from the playhead when zoomed in, zooms instead
- **Element:** The sheet › Waveform › overview strip › zoom handles. Driven at 1440×900: Fit, 225%, 759% and 2400%; light and dark
- **Evidence:** Confirmed
- **Problem:** Caused by this round (the handles were already there, but the strip around them now scrubs). Each handle has a 24px invisible grab area over the strip. At Fit they sit on 0:00 and the end. Pressing 2px in from the left end and dragging right zoomed to 139% and left the playhead at 0:48.0. Zoomed in, the handles sit in the scrub path. At 759% I clicked the strip to place the playhead, then pressed the same spot to drag it: the view jumped to 2400% and the playhead stayed at 0:04.3. At 225% a drag that happened to start on a handle jumped to 2385%. At 2400% the window is about 30px wide and the two grab areas leave only about 7px between them for scrubbing. The round also gave the strip the same ew-resize cursor as the handles, so nothing warns the user before they press.
- **Principle:** Prevent slips [NNG-H5]; the same gesture in the same place gives the same result [NNG-H4]; related targets must be easy to tell apart and hit [NNG-FITTS]
- **Fix:** Make scrubbing win everywhere on the strip. At Fit, remove the handles' hit areas, since the −/+ buttons, ⌘+wheel and pinch already zoom. When zoomed in, move the handles off the scrub path: for example, 12px-wide tabs in their own 10–12px band along the strip's top edge, outside the window's left and right edges, so a press on the 32px strip body always scrubs. If the handles must stay in the strip, limit each to 8px wholly outside the window and let a press within 8px of the playhead scrub. Use a different cursor for each action: ew-resize on the handles only, and the default arrow or col-resize on the strip.

### R2 · 2 Minor · The narrow-window hint doesn't mention the strip
- **Element:** The sheet › Header › hint. Seen at 640×480, at 100% and 200% text; the rule applies under 960 wide
- **Evidence:** Confirmed
- **Problem:** Caused by this round. The wide hint now says "Drag the ruler or the strip below it to scrub", but the short one still says "Ruler: scrub". In narrow windows the new way to scrub shows only in a hover tooltip. The strip has no knob, just a 1px playhead line, so it doesn't look draggable.
- **Principle:** Recognition rather than recall [NNG-H6]; consistent wording [NNG-H4]
- **Fix:** Change the short hint to "Click: note · Drag: range · Ruler or strip: scrub". Give the strip's playhead a small grab mark, such as a 2px line with an 8px round cap in var(--fg), so it looks draggable at every width.

### R3 · 2 Minor · After scrubbing on the strip, keys still go to the note being edited
- **Element:** The sheet › Waveform › overview strip, with a note open for editing. 1440×900
- **Evidence:** Confirmed
- **Problem:** Caused by this round. Dragging the ruler saves the open note and moves focus to the playhead, so arrow keys fine-tune the time. Dragging the strip does neither. With note 2 being edited, I scrubbed the strip to 0:16.2 and pressed →: the playhead didn't move and focus was still in the note field. From the code, Space would also type into the note instead of playing. The typed text itself was kept.
- **Principle:** Two controls for the same action behave the same way [NNG-H4]
- **Fix:** Treat the strip like the ruler when a scrub starts: commit the open note, render, then focus the ruler slider with preventScroll. Arrow keys, Page Up/Down and Space then work on the playhead straight after either drag.

### R4 · 1 Cosmetic · The time bubble freezes after release while the clip plays on
- **Element:** The sheet › Waveform › ruler time bubble, after a strip scrub during playback. 1440×900, Fit
- **Evidence:** Confirmed
- **Problem:** Caused by this round on the strip. Playback resumes on release, but the bubble stays at the release time until the pointer moves. It still read 0:16.2 when the clock read 0:16.5, and it keeps covering that part of the ruler.
- **Principle:** Readouts tell the truth [NNG-H1]
- **Fix:** Call tip(null) when a strip scrub ends, so the bubble shows only during the drag.

## What works

- One drag on the strip body now crosses the whole clip at any zoom. At 338%, a 300px drag moved the playhead to 0:22.8 and the waveform followed, keeping a 10% margin ahead of it.
- Dragging past the window's edge holds at 0:48.0 and doesn't snap back, as lesson L6 asks.
- Scrubbing during playback pauses, then resumes on release. Esc mid-drag restores the old position and keeps the sheet open.
- The strip now does one thing wherever you press its body, with a live time bubble, and the round adds no new controls.

## Not checked

- Audible scrubbing: the prototype has no sound, so whether a slow drag plays audio under the pointer is undecided here.
- Clips longer than 48 seconds. At 1440×900 one strip pixel is about 0.07 s; on a 10-minute clip it would be about 0.8 s, so slow, precise scrubbing on the strip may need a finer mode.
- VoiceOver output, a real trackpad, native cursors and tooltip timing. The strip is hidden from assistive technology; the ruler slider is the keyboard route, and I confirmed its → key moves the playhead.
- The transcribing, no-speech and transcript-failed states: they share the same strip code but were not driven. Recording, empty, unreadable and microphone-off have no strip.
- "Under the terminal": the diff doesn't change it, so it was not opened.
- Other presets between the three sizes, the composition audit script, 200% text at 1440 wide, and dark mode at 640×480.
- Wheel, ⇧+wheel and ⌥-drag panning, which are now the ways to move the view without moving the playhead, were read in the code but not driven.
- Users and the primary task weren't in the brief. I assumed a developer annotating a voice clip to send to an agent.
- One reviewer finds only some of the problems. A second reviewer or a short usability test would find more.
