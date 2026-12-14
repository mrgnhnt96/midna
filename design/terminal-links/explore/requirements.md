# Requirements: terminal ids in terminal text become links with a hover card

Product: Midna, a macOS terminal app (native, GPUI). Window: sidebar of terminals (grouped by project) on the left, the terminal pane on the right, status bar at the bottom. Agents (Claude Code) run in terminals and print text.

The owner's words: "Why can't I click on this to open it up? If it was an old terminal, I should see a hover pop up with details (like the summaries) on that this is a closed terminal with the option to open it back up."

The scene to draw (real content): a Claude Code terminal named "◐ DriverKit distribution entitlements" (agent ✳ claude, project "purah") printed:

    > What terminal has it?

    ● The other T4252 terminal has it. Its id is 3a9e9acf, and it has the same
      name "DriverKit distribution entitlements".

      This terminal is 63a734ae, titled "◐ DriverKit distribution entitlements".

    ✻ Brewed for 2s · done 11:14 AM

`3a9e9acf` is a CLOSED terminal. `63a734ae` is the terminal you're in (open). Draw both cases: hover over 3a9e9acf (closed), and hover over an id of another OPEN terminal (add one more sentence to the reply, e.g. "The review terminal is 9c41d2e7." for an open terminal named "lens review", agent claude, project purah, status "working · 12m").

Terminal-id links today: an id under the pointer underlines on hover (only ids of open terminals) and a plain click brings that terminal to the front. There is no hover card for terminal ids yet. URLs and file paths already have a hover card (see "Existing link card" below).

Data a CLOSED terminal's record has (Summary record; show what helps, not all):
- name: "T4252 Get DriverKit distribution entitlements…", agent: claude, project: purah, folder ~/Development/flutter/purah, branch main
- opened 11:05 AM, closed 11:10 AM ("closed 5m ago"), closed by: an agent (other values: you, the app, the shell exited), state when closed: done (others: working, waiting for you, error), reason "turn finished"
- prompts the human sent (1 here): "[task-board:T4252] You are picking up “Get DriverKit distribution entitlements so releases export ad hoc” in purah."
- turns 1, cost $2.19
- links: 2 (an artifact "DriverKit entitlements plan", a PR #212)
- an app panel (from Taskboard): title "T4252 Get DriverKit distribution entitlements so releases export ad hoc", badge "Question" (amber), subtitle "G344 Booth iPads install new app releases on their own through MDM · 9/10", button "Open task"
- Records are kept 7 days; the project's Summary screen (⌥⌘Y) lists them.
- "Open again" resumes it: a new terminal in the same conversation, folder and project. It's not instant-free: it starts the agent again.
- The record can be gone (older than 7 days, removed): then the id isn't a link at all.

Data an OPEN terminal has: name, agent, project, status (working · 12m / waiting for you / done / idle), folder, branch, last prompt.

Requirements:
- Pointer and keyboard (macOS). Hover cards must be hoverable, persistent while hovered, dismissible with Esc. Nothing only on hover: every action on the card must also be reachable another way (a right-click menu on the id, ⌘K command palette).
- Right-click on an id: a short context menu.
- Don't lie: a closed terminal must look closed (not like a live one).
- Twilight (dark) / Daylight (light) colours below; the canvas shows the full window at 1440 × 900 (preset "macbook").

Existing link card (for URLs/files), to match or deliberately depart from: a card 400–600px wide pinned at the pane's bottom-right, just above the agent's input box (not at the pointer). Rounded 10px, 1px line border (accent border while the pointer is on it), raised background, shadow. Header row: 14px icon, bold name, dim mono subtitle, × close. Body: title 15px bold, a status pill (rounded-full, coloured bg, dark bold text: Open/Merged/Closed…), meta in dim 12px. Footer row with a border-top: primary button (accent bg, 28px tall) then secondary buttons (panel bg, line border), e.g. "Open in browser", "Copy URL", "Add to links". It fades out over a grace period when the pointer leaves.

Lessons from the owner (follow them):
- Controls painted over the terminal grid are icon-only.
- An item's menu shows what the owner can act on and never explains plumbing.
- Section labels never look like row titles.
