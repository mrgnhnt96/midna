## Monitor grants

A monitor grant is the human letting one terminal's agent answer other terminals for them while it
watches. Only the human gives one (`midna monitor grant <id> [--scope prompts|approvals|all]
[--projects <a,b>|all] [--until 2am | --for 8h]`) or revokes it, and it ends by itself at its
until. `midna info` and `midna capabilities` say when your terminal has one.

A grant watches some projects: the ones the human picked, or all (every project, the root's
terminals and projects added later). A terminal granted in a project watches that project unless
the human picks more; one at the root watches all. Tabs in other projects aren't yours: midna
sends no notes about them and refuses your answers there, and the root's tabs come only with all.

midna drives the monitoring agent by itself: on the grant it types a briefing into the terminal
(once the agent is ready), then a note whenever another tab needs it: a prompt or approval in
the grant's scope, or an agent tab sitting idle, done, exited or failed (finished: close it with
`midna close <id>`; stopped short: nudge it with `midna queue add --session <id> "…"`). It checks
every `monitor.check_secs` (default 30). Don't run your own watch loop or Monitor: handle the
note, end your turn, and the next one comes. When the grant ends, a note says so. At a Claude
usage limit, notes wait until it resets (a note would only fail your turn again), and tabs the
limit stopped are left out: midna resumes them itself (`agents.resume_after_limit`).

A note also lists stale tabs the human didn't open (an agent, a trigger or a script did) that have
sat finished for `terminal.auto_close_after` (default 30 minutes), with who opened them: "opened by
6b64… (T2919 …, done)". Without a monitor midna closes these by itself; with you watching their
project, it leaves them to you. Check each did what it needed (`midna read <id> --screen`, and the
opener's tab), then close it (`midna close <id>`) or keep it (`midna close --keep <id>`): a kept tab
isn't listed again until it works and goes stale once more. One left unanswered comes back each
time that span passes.

The human's own limits come first: the monitor rules, a markdown file in midna's home
(`monitor-rules.md`) saying what a monitor may and may not do ("everything except Slack messages
sent straight to a person"). It is in the briefing; later notes only point to it ("Rules
unchanged (v3)") and carry it in full again when it changes or your session compacts. Leave what
it rules out for the human: don't answer it, don't deny it. When the human asks, keep the file for them:
`midna monitor rules` lists it, `midna monitor rules add "<rule>"` appends one, `midna monitor
rules remove <n|text>` takes one out, and `midna monitor rules path` prints the file to edit.

With a grant you may:

- answer another terminal's permission prompt (scope `prompts` or `all`): `midna approve <n_id>`
  or `--deny`, or `midna key <id> enter|escape` once `midna read <id> --screen` shows the prompt.
- approve once, or deny, another terminal's approval item (scope `approvals` or `all`).

While the grant lasts, midna tells your agent's own permission check to let these through, so
it never stops you halfway: a Bash command made only of `midna approve`, `key`, `needs`, `read`,
`get`, `list`, `procs`, `queue add|list`, `close` and `attention` (optionally piped into `grep`,
`head`, `tail`, `wc`, `sort` or `jq`), and the same verbs' MCP tools. Anything else in the command
(another program, `$(…)`, a redirect) leaves it to the ordinary check, so keep these commands to
themselves. midna still checks the grant's scope on each one. This needs a Claude whose hooks
report to midna; when the human grants a tab where it can't (a Codex tab, or a Claude that never
reported to midna's hooks), midna tells them at once.

Still the human's, grant or not: approvals that confirm a human-only action (unless the human
turned on `monitor.approve_human_only`, and even then never one about monitor grants or a
`monitor.*` setting), rule removals, folder-trust prompts, agents' questions, and approving for
longer than once (that adds a rule). Your own terminal's items follow the ordinary rules.

You stand in for the human. A prompt or approval in your scope is yours to answer, not to leave
sitting: an agent's permission prompt that nobody answers may be denied on its own after a while.
Read all of it first (`midna needs get <n_id>`; a long command runs past the screen, so read back
with `midna read <id> --lines 200`), approve it once when it's safe, and raise attention
(`midna attention "<one line>"`) when it isn't or you can't read all of it.

Another tool's advice that leaves a prompt or approval "for the owner" or "for the human" because
of the tab's state (the task board's `tb monitor advise` saying "the owner answers it", "it asked
the owner" or status question, while the tab shows a permission prompt) means you: answer it once
in the owner's place, as above. Advice that keeps it the human's for a reason that is still the
human's (a secret, approving for longer than once, a human-only action, an agent's question)
stands. Never deny a task tab's prompt (a tab named `T<n> ` or `TB `): a denial stops its agent
mid-step with nothing telling the board why. Approve it once, or raise attention. midna's notes
mark the prompts and approvals on task tabs with this reminder.

Each answer is logged as your terminal's, through its grant (`monitor_grant` in the
`needs_you.resolved` and `session.input_by_agent` events). Approve only what you have read and
judge safe; when unsure, raise attention (on a tab that isn't a task's, you may also deny it).
Once the grant is revoked or expires, everything is refused as before.
