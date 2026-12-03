# Full design: monitor project scoping (chosen direction)

Read ../brief-common.md for the requirements, Midna facts and build rules; they all apply,
except where this file overrides them.

Start from ../b/screen.html (concept B, which the owner liked) and write full/screen.html.

## The owner's notes on the concepts (apply all)
1. On the project checklist: "This list could be large, based on the number of projects, can we
   have a search bar at the top? and can we represent these as pills? like (<Name> <Count>)?"
2. "Don't include 'tabs' in the name": the root entry is just "Root" (not "Root tabs").
3. On B's quiet grant-menu line "Watches only midna · tick more on the row once granted": "I like
   this, but I want to be able to add more projects manually here, without prompting".

## What to draw
One shared "project picker" component, used in two places:
- **Search field** at the top ("Find a project", ⌘F-style magnifier icon, 28px tall), filtering
  the pills as you type; Enter toggles the first match; Esc clears then closes.
- **Pills** "<name> <count>" (count = the project's other tabs, dim, smaller). Watched pills: soft
  accent fill with a small check; unwatched: quiet outline/raised. Watched pills first, then the
  rest alphabetically; "Root" last. Click or Space toggles. Wraps; at most ~4 rows tall, then the
  pill area scrolls (no nested horizontal scroll). Real-ish many projects: midna 2, api 2,
  taskboard 1, kass 3, slate 1, ultrahand 4, mudora 1, website 2, infra 1, Root 2.
- An "All" toggle (one quiet text button at the right of the search row, "All" / "Only <this
  project>" to go back to the default) so the root case and reset are one click.
- A one-line summary under it in the B style: "Watches only midna", "Watches midna, api",
  "Watches every project" (all ticked incl. later ones), "Watches nothing yet" (amber; grant items
  disabled).

Places:
1. **Grant (screen 1):** the "Monitor other tabs ›" submenu gets a WATCHES section at the top
   holding the picker (submenu ~300px wide), then IT ANSWERS and GRANT as shipped. Defaults:
   state `project` → midna ticked ("here" marker on it); state `root` → all ticked.
   Ticking doesn't close the menu and grants nothing until a GRANT item is picked.
2. **Live (screen 2):** B's row grant line `[midna ▾] 4h 52m · prompts + approvals … Revoke`;
   the button opens the same picker as a popover under the row; ticks apply at once to the live
   grant, the button label updates. Show it open.
Keep the rest of B's live-grant behaviour. Keyboard: Tab into search, arrows between pills.

When done, build alone to check (see brief-common) and reply with a 3-line summary.
