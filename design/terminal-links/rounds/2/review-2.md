## Verdict

This round makes the owner's own terminal id (63a734ae) a link, adds a "This terminal" card for it, and adds two states, hover-self and held-self. It does what the owner asked, and it fits well. Hovering, Tab focus, click and Return all open or hold the card, and the card reuses the layout of the other two cards. It correctly leaves out Go to terminal, and it says "You're in this terminal" as quiet text. Platform: a macOS desktop window used with pointer and keyboard. Evidence: the canvas build (index.html), screen.html and diff-2.patch, driven with real mouse and key events. I checked the card at 1440×900 (light), the 640×480 minimum (light), the 2560×1440 maximum (dark) and 1280×800 in dark at 200% text. `inspect` found no contrast or target-size failures on the new card, including the new green done pill in light and dark. First impression: at 1440 the screen reads as organised. The terminal text dominates, and the card sits quietly at the bottom right, with the done pill as its only filled element. Counts for problems this round caused: 0 Catastrophe, 0 Major, 3 Minor, 1 Cosmetic. Two more Minor problems were already there before this round, and the new card now has them too. Top problem (R1): the new card's Copy id doesn't work like Copy id on the other two cards. It closes the card, drops keyboard focus to the page, and shows a bare "Copied" toast, because the id-specific toast is overwritten by a second, generic click handler.

## Findings

### R1 · 2 Minor · Copy id on the self card closes the card, loses focus and shows a bare "Copied" (caused by this round)
- **Element:** Terminal › This terminal card › footer › Copy id, held-self state, 1440×900 light
- **Evidence:** Confirmed
- **Problem:** Pressing Copy id (with Return, from the keyboard) set the state to rest, closed the card and left focus on body. The toast said only "Copied". Two click handlers are attached: the new one shows 'Copied 63a734ae' and the generic .card .btn handler then shows 'Copied' over it. On the closed card, Copy id leaves the card held and keeps focus on the button. So the same button acts differently on two cards, and a keyboard user has to Tab back from the top of the page.
- **Principle:** Same control, same behaviour across cards [NNG-H4]. Feedback says what happened [NNG-H1]. Focus isn't lost after an action [WCAG-2.4.3].
- **Fix:** Remove the self card's button from the generic forEach, or drop the generic handler's Copy id branch, so only one handler runs. Make every card's Copy id toast name the id ('Copied 63a734ae', 'Copied 3a9e9acf', 'Copied 9c41d2e7'). Choose one behaviour for every card: either all three keep the card open with focus on Copy id (as the closed card does now), or all three close it and return focus to the id that opened it. Don't call setState('rest') from the self card alone.

### R2 · 2 Minor · Closing the self card with Esc or × doesn't return focus to its id (caused by this round)
- **Element:** Terminal › terminal text › id 63a734ae › held-self → Esc / ×, 1440×900 light
- **Evidence:** Confirmed
- **Problem:** I tabbed to 63a734ae and pressed Return to hold the card, then pressed Esc. Focus went to the canvas stage, not back to the id. Pressing × put focus on body. The root Esc handler returns focus only when the state was 'held' or 'failed', so held-self was left out. A keyboard user loses their place in the agent's answer every time they close this card.
- **Principle:** When a dialog closes, focus returns to what opened it [WCAG-2.4.3] [desktop:APG-DIALOG].
- **Fix:** Add held-self to the root Esc handler: `if (was === 'held-self') selfId.focus()`. Make the × buttons on all three cards return focus to their own id: closedId, openId or selfId. Then check with a real Tab → Return → Esc that the focus ring comes back on 63a734ae.

### R3 · 2 Minor · The self id has no right-click menu, unlike the closed id (the open id already lacks one too)
- **Element:** Terminal › terminal text › id 63a734ae › right-click and Shift+F10, all sizes
- **Evidence:** Confirmed
- **Problem:** Right-click and Shift+F10 open a menu on 3a9e9acf that includes Copy id (⌘C). On 63a734ae, as on 9c41d2e7, nothing app-specific happens: the script has no contextmenu or Shift+F10 handler. The three ids look identical. The owner learns the right-click → Copy id route on one id, and it fails on the other two. Copying your own terminal's id is a likely reason to point at it.
- **Principle:** Same thing, same behaviour [NNG-H4]. Right-click and Shift+F10 open a context menu on the item [desktop:HIG-CONTEXT].
- **Fix:** Give every terminal id the same context menu, leaving out the items that don't apply. For the self id: Show details (holds the card) and Copy id ⌘C. For the open id: Show details, Go to terminal, Copy id. Bind contextmenu and Shift+F10 on #id-self and #id-open as on #id-closed.

### R4 · 1 Cosmetic · The card drops the ◐ the transcript and top bar show in the title (caused by this round)
- **Element:** Terminal › This terminal card › title, all sizes
- **Evidence:** Confirmed
- **Problem:** The agent's line says titled "◐ DriverKit distribution entitlements", and the top bar and sidebar show the ◐ too. The card's title leaves it out. The owner has just read the quoted title, so a different one on the card makes them wonder whether they are the same terminal. There are two terminals with this name.
- **Principle:** One fact, written one way [SEC-7] [NNG-H4].
- **Fix:** Show the title exactly as the terminal does: '◐ DriverKit distribution entitlements'. Or, if ◐ is a status glyph rather than part of the name, take it out of the transcript quote and the top bar in the mock as well, so all four match.

### R5 · 2 Minor · At 640×480 and at 200% text the held self card covers its own id and every other id (already there; the new card inherits it)
- **Element:** Terminal › This terminal card, held-self, at 640×480 light and 1280×800 dark at 200% text
- **Evidence:** Confirmed
- **Problem:** At 640×480, `inspect` reports 63a734ae, 3a9e9acf, 9c41d2e7 and every line of the agent's answer covered by the card. The owner can't see which id the card belongs to, or point at the next one, without closing it first. At 200% text the card's header covers 3a9e9acf. Round 1 reported this for the closed card (R6). The card is still anchored at right:18px, bottom:98px, so this third card repeats it.
- **Principle:** A transient card shouldn't hide what it describes [NNG-H6]. Small windows and resized text lose no content [WCAG-1.4.10] [WCAG-1.4.4].
- **Fix:** Apply round 1's R6 fix to all three cards at once. When the pane is under about 560px tall, anchor the card next to its id, above it when the id is in the lower half of the pane and below it otherwise, and cap it at 50% of the pane height. Under 600px of height, cut the self card to its header, status line and footer, dropping the facts and the last prompt.

### R6 · 2 Minor · While a card is held, focusing another id leaves the old card showing (already there; now also on self)
- **Element:** Terminal › terminal text › held-self, Tab to 9c41d2e7, 1440×900
- **Evidence:** Confirmed
- **Problem:** With the self card held, Tab moved focus to 9c41d2e7. The 'This terminal 63a734ae' card stayed up and the state stayed held-self, because calm() blocks every other id. Focus is on one terminal while the card describes another, which misleads anyone moving through the ids by keyboard. It was already true of the held closed card. This round adds held-self to the blocking list.
- **Principle:** System status matches what the user is pointing at [NNG-H1]. Focus and the content it reveals agree [WCAG-2.4.3].
- **Fix:** When focus or the pointer moves to a different id while a card is held, release the hold and show that id's card in its hover state. Keep the held card only while focus is on its id or inside the card.

## What works

- The change is small and fits the existing pattern: the same card layout, the same header with the id, the same close button, and the same held accent border. Hover, Tab focus, click and Return all open or hold the card, and the canvas tab order is ids 3a9e9acf → 63a734ae → 9c41d2e7, then the card's controls.
- The card leaves out Go to terminal, because the owner is already in this terminal, and says so as quiet text ('You're in this terminal') rather than as a disabled button.
- The status colours line up: the header icon is --ok on the self card, --work on the open card and --dim on the closed card, and they match the sidebar dots. The new done pill passes contrast in light and dark, and Copy id is the only button, so nothing competes for emphasis.
- The state list labels hover-self and held-self clearly, and they sit next to the other hover and held states.

## Not checked

- Real hover timing: the prototype never closes a hover card when the pointer leaves the id (no mouseleave handler), so whether the card goes away or survives the pointer's trip to Copy id is untested.
- The clipboard: copying is a toast stub.
- VoiceOver output for the new role=link span and the role=dialog card. In the real GPUI terminal grid there is no accessibility tree to check.
- Native macOS rendering, real text-size settings and motion. The 200% text check used the canvas text scale.
- The composition audit script was not run for this diff-only round. Composition was judged from screenshots at 1440×900 and 640×480.
- The self id while the agent is still working, when the card's status, turns and cost would be changing: only the done state exists.
- One reviewer finds only some of the problems; a second reviewer or a usability test will find more [NNG-HE].
