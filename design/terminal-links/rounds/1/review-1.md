## Verdict

The hover card is a good answer to "why can't I click on this?". Pointing at a closed terminal's id shows a short Summary record in the same bottom-right card that URLs and files use, with Open again as the one strong action. But the new UI only works with a mouse, and the card misreports where keyboard focus is. Platform: macOS desktop window (pointer and keyboard). Evidence: the ultrahand canvas build (index.html plus screen.html), driven with real mouse, wheel and key events. I reviewed it at 1440×900 (MacBook preset, large width), 1280×800, the 640×480 minimum and the 2560×1440 maximum, in light and dark, and at 200% text. I walked all eight states and compared it with link_preview.rs. First impression from the blurred screenshot: the screen reads as organised. The terminal text stays the main surface, the held id is the purple highlight and the card sits quietly bottom-right. Inside the card, the amber "Question" pill competes with the purple Open again button. Contrast passed everywhere `inspect` measured, light and dark. Counts: 0 Catastrophe, 2 Major, 6 Minor, 2 Cosmetic. 8 of the 10 findings were caused by this round. The other two are in the existing app mock and already there. Top problem (R1): a keyboard user can't reach the card or the menu at all. Enter, Space and Shift+F10 on a focused id do nothing, and focusing the id shows no card.

## Findings

### R1 · 3 Major · Terminal-id cards and the menu can't be reached from the keyboard (caused by this round)
- **Element:** Terminal › terminal text › closed id 3a9e9acf and open id 9c41d2e7, at every size, in the rest state
- **Evidence:** Confirmed
- **Problem:** Tabbing to either id gives it focus but shows no card. Enter and Space don't hold the card or open the terminal. Shift+F10 doesn't open the context menu. The state stayed 'rest' after each key. Someone who doesn't use a mouse can't see the closed terminal's record or reopen it, and that is this round's whole request. The card opens only on mouseenter and the menu only on contextmenu.
- **Principle:** Every function works from the keyboard [WCAG-2.1.1]. Shift+F10 or the Menu key opens the context menu on the focused item [desktop:HIG-CONTEXT] [MS-KBD].
- **Fix:** Give terminal ids a keyboard route that doesn't depend on mouse position. (1) Focusing an id, by Tab or Midna's link-hint mode if it has one, shows its card the same way hovering does. (2) Return on a focused id holds the card and moves focus to Open again; ⌘-Return runs Open again directly, matching ⌘-click. (3) Shift+F10 opens the same menu on the focused id. (4) Add a ⌘K command, "Show terminal 3a9e9acf…", listing the ids in the visible output. Copy the keyboard handling the URL and file cards already have, if they have any.

### R2 · 3 Major · The held card puts a focus ring on Open again, but focus is elsewhere, and Esc drops focus (caused by this round)
- **Element:** Terminal › closed terminal card › Open again, in the 'Clicked a closed id: card held' state, 1440×900 light
- **Evidence:** Confirmed
- **Problem:** After a click holds the card, Open again has a 2px accent ring (.held-ring) that looks like keyboard focus. Real focus stays on the id: Return there did nothing, and the next Tab went to the other id (9c41d2e7), not to the card. In the real app focus would be in the terminal, so pressing Return to 'Open again' would send Return to the agent's prompt instead. Esc closes the card but leaves focus on body rather than on the id it came from.
- **Principle:** Focus follows the visible focus indicator, moves into a dialog when it opens and returns to its opener when it closes [WCAG-2.4.3] [WCAG-2.4.7] [desktop:APG-DIALOG]. No surprise actions [WCAG-3.2.1].
- **Fix:** Pick one model. Either (a) a click that holds the card really moves focus to Open again: Tab cycles Close → Open again → Show in Summary → Copy id inside the card, and Esc closes it and puts focus back on the terminal input. Or (b) focus stays in the terminal, and the ring on Open again is removed. In that case, keep the held state's accent border on the card (already drawn) and show the ⌘-click hint in the footer as quiet text.

### R3 · 2 Minor · Context menu: two items highlighted at once, arrow keys don't move, odd "Click" shortcut (caused by this round)
- **Element:** Terminal › closed id › right-click menu, in the 'Right-click a closed id' state, 1440×900 and 640×480
- **Evidence:** Confirmed
- **Problem:** With the pointer on Copy id, Show details still looks selected, so two items are highlighted. Show details has a permanent .act class. Focus stays on the id after the right-click, and ArrowDown scrolled the page rather than moving through the menu. That fails the standard macOS menu keys. The shortcut column reads "Click" for Show details, which isn't a key equivalent. Copy id has no shortcut, though ⌘C is the standard one.
- **Principle:** Arrow keys move inside menus, and the menu takes focus when it opens [MS-KBD] [WCAG-2.1.1]. Use the platform's menu conventions [NNG-H4].
- **Fix:** Drop the fixed .act highlight. Highlight only the item under the pointer or keyboard focus. When the menu opens by keyboard, put focus on its first item; when it opens by mouse, highlight nothing. ArrowUp and ArrowDown move the highlight, Return runs the item, and Esc closes the menu and returns focus to the id. Clear the "Click" text from the Show details row, and give Copy id ⌘C. Simplest of all: use a native NSMenu, which handles all of this.

### R4 · 2 Minor · A plain click does different things on open and closed ids (caused by this round)
- **Element:** Terminal › open id 9c41d2e7 › click, and Open terminal card › Go to terminal, at 1440×900
- **Evidence:** Confirmed
- **Problem:** A plain click on a closed id holds its card. A plain click on an open id leaves the terminal at once (the toast said "Went to lens review"). The chosen concept says the opposite: "A click holds the card; ⌘-click opens it again (closed) or goes there (open)". Both ids look the same, so the owner can't tell in advance whether a click will show details or switch terminals. The open card also can't be held, so its Copy id button can only be reached while the hover lasts.
- **Principle:** The same thing looks and behaves the same way everywhere [NNG-H4]. Users can't predict an action whose result depends on hidden state [NNG-H5].
- **Fix:** Use one rule for every terminal id, as the concept says. A plain click holds the card, both open and closed, and draws the same held outline. ⌘-click acts: Open again for a closed terminal, Go to terminal for an open one. Change the Go to terminal tooltip to "Go to terminal (⌘-click the id)". If the owner prefers a plain click to navigate for open terminals (as in L2), make the closed id's ⌘-click and plain click both open it, and record that as a lesson.

### R5 · 2 Minor · After Open again fails, the only offer is to retry the same failing action (caused by this round)
- **Element:** Terminal › closed terminal card › footer, in the 'Open again failed' state, 1440×900 and 640×480
- **Evidence:** Confirmed
- **Problem:** The error says "Couldn't open it again: ~/Development/flutter/purah is gone". Open again stays the bright primary button and pressing it goes straight back to "Opening again…". The folder is still gone, so the retry fails the same way. No other way forward is offered.
- **Principle:** Error messages say what happened and offer a way to recover [NNG-H9]. Don't invite a mistake the system can predict [NNG-H5].
- **Fix:** In the failed state, turn the primary button into a recovery action, such as "Open in another folder…" (a folder picker) or "Open in ~". Make Open again a secondary "Try again" or remove it. Keep the error on its own line under the buttons as now, and start it with the cause: "~/Development/flutter/purah no longer exists."

### R6 · 2 Minor · At the minimum size and at 200% text the card covers the id and the agent's message, and its buttons overflow (caused by this round)
- **Element:** Terminal › closed terminal card, held and failed states, at 640×480 (light) and at 1280×800 dark with 200% text
- **Evidence:** Confirmed
- **Problem:** At 640×480 the card fills nearly the whole terminal pane. `inspect` reports the held id itself covered by the card's Taskboard row, and every line of the agent's answer behind it. The owner can no longer see which id the card belongs to. The card body shrinks to a strip that scrolls, so the facts and the last prompt are hidden. At 200% text the body shows only the title and the Taskboard panel, and the 28px-high buttons hold text taller than they are.
- **Principle:** Resized text and small windows lose no content [WCAG-1.4.4] [WCAG-1.4.10]. A transient card shouldn't hide what it describes [NNG-H6].
- **Fix:** When the pane is shorter than about 560px, anchor the card to the side of the id away from the text (above it when the id is in the lower half, below it otherwise), not to the bottom-right corner. Cap its height at 50% of the pane. Drop the facts block to a single line (folder · time) under 600px of height. Change .card .btn from height: 28px to min-height: 28px, with padding 4px 12px, so labels can grow.

### R7 · 2 Minor · The card body shows three competing status signals and repeats T4252 three times (caused by this round)
- **Element:** Terminal › closed terminal card › body (title, status line, Taskboard panel), at 1440×900 light and dark
- **Evidence:** Confirmed
- **Problem:** The audit counts two strong fills in the card, the amber Question pill and the Open again button, and flags Closed and Question as looking clickable. The status line also says "done". Closed, done and Question are three status words with different meanings: terminal state, how the agent's run ended, and the Taskboard status. They are stacked together, so it is hard to tell at a glance whether this work is finished. T4252 appears in the title, the Taskboard panel and the last prompt.
- **Principle:** One strong emphasis per section, and labels shouldn't look like buttons [SEC-5] [SEC-4]. One fact, one place [SEC-7]. Minimalist design [NNG-H8].
- **Fix:** Keep the Closed pill as the card's only status mark. Change "5m ago · by an agent · done" to "Closed 5m ago · the agent finished". Show the Taskboard status as quiet text in the panel, "T4252 · Question" in --need text with no fill, so Open again stays the one filled element. Drop T4252 from the title, which then reads "Get DriverKit distribution entitlements so releases export ad hoc", and drop the [task-board:T4252] prefix from the last-prompt excerpt.

### R8 · 1 Cosmetic · The "Closed" pill doesn't look like the existing card's "Closed" pill (caused by this round)
- **Element:** Terminal › closed terminal card › Closed pill, at all sizes
- **Evidence:** Confirmed
- **Problem:** The existing link card (link_preview.rs, render_body) draws an issue's "Closed" pill in t.accent. This card draws "Closed" in grey --dim. The same word gets two looks across cards that are meant to match.
- **Principle:** Same thing, same name and look [NNG-H4].
- **Fix:** Either use the existing Closed style (accent fill) here, or rename this pill to show it's a different kind of state, e.g. "Terminal closed", and keep the grey. Record the choice in render_body so both cards follow it.

### R9 · 2 Minor · At 200% text, sidebar paths overlap the terminal text (already there)
- **Element:** Sidebar › rows zsh and release › path line, at 1280×800 dark with 200% text
- **Evidence:** Confirmed
- **Problem:** "~/Development/flutter/purah" and "~/Development/rust/midna" run out of the sidebar and over the terminal text (`inspect` overlap). This is the existing app mock, not the new UI.
- **Principle:** Resized text isn't cut off or overlapping [WCAG-1.4.4].
- **Fix:** Give .row .sub min-width: 0, overflow: hidden and text-overflow: ellipsis, and keep the full path in a tooltip.

### R10 · 1 Cosmetic · At 640 wide the top bar cuts off the title and wraps "✳ claude" onto two lines (already there)
- **Element:** Terminal pane › top bar, at 640×480
- **Evidence:** Confirmed
- **Problem:** The title is cut to "DriverKit distribution entitl…" and the agent tag wraps under its asterisk, so the bar looks broken at the minimum window size. This is the existing mock.
- **Principle:** Sections narrow in a planned order [SCR-6].
- **Fix:** Give .top .ag white-space: nowrap, and hide the id tag (63a734ae) below 760px of pane width before the title has to shrink.

## What works

- The new UI reuses the bottom-right link card, with its header, body, footer and close (Esc), so a closed terminal previews the way URLs and files already do. It is what the owner picked, and it adds nothing to the terminal's own chrome.
- The closed card answers the request directly: a clear Closed pill, how and when it ended, the Taskboard link, folder and branch, cost, links and the last prompt, with Open again as the single primary action.
- Loading, opening and failed states are each designed. Open again is disabled while the record loads or the terminal opens, the failure names the cause in words and in --err colour, and the card body scrolls on its own at small heights.
- Contrast passed every `inspect` check in light and dark (pills, flashes and the dim text included), and all card controls are at least 24px.

## Not checked

- The real hover behaviour: how long the card stays after the pointer leaves the id, and whether the pointer can travel from the id to the bottom-right card before it closes. The prototype never closes a hover card on mouse-leave.
- What happens after Open again succeeds (new tab, focus, card dismissal). There is no 'opened' state, so it is a canvas stub.
- VoiceOver output for the ids, the card (role=dialog) and the menu. In the real GPUI app, terminal-grid text has no accessibility tree to check.
- Native macOS rendering in GPUI, real menu (NSMenu) behaviour and text-size settings. The 200% text check used the canvas text scale.
- Motion and timing of the card appearing; offline and slow record loads beyond the static 'loading' state.
- An id that wraps across two lines, many ids in a row, or an id near the bottom of a long scrollback.
- Users and their primary task were taken from the brief (the owner, reopening an old terminal); there was no other user research.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
