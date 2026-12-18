# Handoff: audio in the attach sheet

Approved by the owner on 2026-12-18. Design: https://claude.ai/artifact/27HtJPf7v9Uq4Zv194bbN8
(source: `app.js`, `more.css`, `options/base.html`; `sh build.sh` writes `index.html`).
Open it and use it before building: it's the spec, with every state in its state picker.
There is no `spec.json`: the wireframe step it is generated from was skipped, and the spec
checker has no support for GPUI. Use the list below for the section checks instead.

Build all of it. Don't leave a part out because the rest works without it: ask the owner first.

## Where it goes

Audio joins the existing image sheet, not a second one: `crates/midna-app/src/annotate.rs`
(`AnnotateView`, `Draft`, `Shot`, `Note`, `Mark`, `Outbox`, `Drafts`), `src/ui/annotate.rs`,
`src/terminal/send_image.rs`. Images keep working as they do today.

## Sections (anchors on the canvas are `data-uh`)

| Anchor | Holds |
|---|---|
| `sheet.header` | Title, hint (short form under 960 wide) or "Note 2 removed. Undo ⌘Z". Close + Add to chat; only Done when the draft is already attached |
| `sheet.items` | Images and clips together, × and right-click Remove, note count, Add file…, Record |
| `sheet.playback` | Play, time / length, speed (0.5, 1, 1.5, 2), Follow playhead (only while playing after a pan), zoom group, Note here |
| `sheet.waveform` | Waveform with pins and ranges, ruler, overview strip |
| `sheet.transcript` | Lines with a time each; the word being played and the noted words are marked |
| `sheet.notes` | Notes in time order, each with a play button for its part; Sends as |
| `tray` | Counts, Edit, Remove, and "Still writing the transcript" while one is being made |

## Behaviour

- **Waveform:** click pins a note, drag marks a range (under 0.1 s it's a pin), drag a selected
  range's edges to adjust it. Dragging past the edge while zoomed pans and holds the furthest place.
- **Scrub:** drag the ruler, or anywhere on the overview strip, at any zoom. The strip covers the
  whole clip; when zoomed the view follows the playhead. A press anywhere on the strip scrubs, even at
  its ends or on the playhead: the zoom handles sit above it, outside the window, and are hidden at Fit.
  Either drag saves an open note and puts the keys on the playhead. The audio should be heard while scrubbing.
  The clip plays on afterwards if it was playing. Clicking a transcript word or line time seeks.
- **Zoom:** the − Fit/NN% + group, ⌘− ⌘+ ⌘0, ⌘-scroll and pinch about the pointer, the overview
  window's edges, Z to the selected note. Closest zoom shows 2 seconds.
- **Pan:** horizontal scroll, ⇧-scroll, ⌥-drag, middle-drag. Vertical scroll is never taken.
  A pan stops the view following playback until a seek, Play or Follow playhead.
- **Esc during any drag** restores what was there; the sheet stays open.
- **Pins closer than 27 px:** the second drops to a lower row; three or more become one "1–3" pin
  that zooms to them.
- **Undo/redo** (⌘Z, ⇧⌘Z): notes, text edits, range edges, removed items, discarded recordings
  of 3 s or more. A text edit is its own step.
- **Recording** (⇧⌘R) adds an item and never replaces one. N marks a moment, Space stops.
  Discard returns to the item that was open.
- **Close** keeps an unattached draft, and leaves an attached one attached. Only the tray's Remove detaches it.
- **Keys:** Space play; ←/→ 1 s (0.1 s past 400%), ⇧ 5 s; Home/End; Page Up/Down on the ruler;
  N note; I/O set the selected note's start/end; ↑/↓ notes; ↩ edit; ⌫ remove; ⌘↑/⌘↓ items; ⌘↩ add.
- Right-click menus on the waveform, notes, pins and items hold the same commands.

## States

Clip with notes, an image and two clips, transcript being made, no speech, transcript failed
(Try again), recording, nothing added, file can't be opened, microphone off.

## What the agent gets

Per item: the file's path, the notes as `1. [0:19.0-0:27.0] Fix this one first` (a mark with no
words is sent as "(marked, no note)"), then the transcript as `[0:19] …` lines. If the transcript
isn't ready at ↩, the message waits for it. If it failed or there's no speech, it goes without one.

## Settle before building

- **Transcription on this Mac:** the tool isn't chosen. It needs word or line times and must not
  send audio anywhere.
- **Microphone:** `packaging/build-app.sh` has no `NSMicrophoneUsageDescription` and there's no
  audio-input entitlement in `packaging/entitlements.plist`. Both are needed, for Midna Dev too.
- **Long clips:** the canvas only used clips up to 48 s. Check drawing speed, pin crowding and the
  zoom label (an hour at the closest zoom would read 180,000%).

## Checks

Give each control a role, label and id with `.node(…)`, and extend `slate/midna.slate`. Compare with
the canvas at 1440×900, 720×900 and 640×480, light and dark, and at 200% text, with
`scripts/slate.sh` (hidden).
