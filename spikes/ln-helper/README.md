# Local Network identity spike

What does macOS tie midnad's Local Network answer to, and which layout keeps it through
updates? Everything here runs under spike-only ids (`com.mrgnhnt.midna.dev.lnspike*`) and
homes (`~/Library/Application Support/midna-ln-spike*`); nothing touches Midna or Midna Dev.

## Files

- `probe.c`: the stand-in for midnad. Logs its path, Mach-O UUID and pid, opens a Bonjour
  browse, and retries a TCP connect to a LAN host every 2 s until macOS lets it out.
  `--exec PATH [--delay N]` then execv's PATH (same pid), like `daemon.upgrade`.
- `rules.py`: prints the Local Network rules in `/Library/Preferences/com.apple.networkextension.plist`
  (read only) for ids matching a pattern: `<signing id>  allowed|denied|unset  path=<path>`.
- `build.sh` + `run.sh` (rounds 1–2): helper .app copies at versioned paths, an execv between
  them, a helper nested in a host app and launched by `SMAppService` through `BundleProgram`,
  and loose programs.
- `round3.sh`: a host app holding a helper at a fixed path, replaced whole (rename swap, like
  the updater) for each build: `build`, `run`, `execv`, `late` (connect before browse) and
  `loose` (a loose program in the host's `Contents/MacOS`).
- `host.swift`: `lnhost register|unregister|status <plist>`, a minimal `SMAppService.agent` caller.

Each phase prints the probe log, what `nehelper` / `mDNSResponder` logged (prompts, answers,
Bonjour verdicts) and the rules afterwards. Use `/usr/bin/log`: in zsh `log` is a builtin.

## Traps

- TCP to the default gateway is never blocked, and a loose program's Bonjour isn't gated, so
  test with a connection to another LAN host (`--target`).
- A pending Bonjour browse returns no error; only the system log shows `policy 'pending'`.
- A first-time answer is spent per id: use a fresh `LN_ID` (and `LN_NAME`) for each round.
- Same source + same build tag compiles to the same UUID; give each build its own tag.

## Findings

Attached to the task as the results page. In short: the connection grant is keyed on
(signing id, exact program path). A fixed path replaced in place keeps it across new builds,
fresh launches and execv; a new path (today's `bin/<version>-<hash>/`) asks again.
