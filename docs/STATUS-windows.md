# Windows (native) status

The whole workspace builds and runs natively on Windows 10/11 x64: midnad and its terminals, the
`midna` CLI and the app (`midna-app`). It installs itself, starts at sign-in and updates itself, and
every release carries a Windows zip ([INSTALL-windows.md](INSTALL-windows.md)).
slider9 wrote the port on a Windows PC, on v0.1.0-beta.58; results below marked "on the fork" are
from there and weren't repeated since.

macOS keeps what it had: Windows code is in `cfg(windows)` modules or branches, POSIX code is
`cfg(unix)`, and Apple-only code `cfg(target_os = "macos")`.

## Build

Needs:

- Rust 1.99.1, `x86_64-pc-windows-msvc`. Not newer: from 1.100 cargo puts test binaries where
  midnad doesn't find `midna-pty.exe` (`keeper_exe`).
- Visual Studio 2022 Build Tools: MSVC and a Windows SDK. Visual Studio 2026's STL wants a newer
  Clang than the one in Zig 0.15.2.
- Git for Windows: Git Bash is the build shell, and the tests use its `bash.exe` as the POSIX
  `sh`. midna itself runs nothing through it.
- Python 3 as `python` (tests only: the fake agents in `crates/midnad/tests`).

In Git Bash:

```sh
scripts/setup-toolchain.sh   # Zig 0.15.2 and Ghostty's source, in .toolchain/
scripts/setup-conpty.sh      # Microsoft's newer ConPTY, in .toolchain/conpty/
. ./env.sh
cargo build --workspace      # target/debug/{midnad,midna,midna-app}.exe
scripts/test.sh -p midnad -p midna-cli
scripts/test.sh -p midna-app -- --test-threads=1
```

With `.toolchain/conpty`, `env.sh` sets `MIDNA_CONPTY` to its `conpty.dll`, so a cargo build's
midnad and the tests' daemons use it. Without it they use Windows' own. Dev and test builds link
with `rust-lld.exe` (`.cargo/config.toml`), which relinks a test-heavy crate about a third faster
than MSVC's `link.exe`. `scripts/test.sh` falls back to a lock directory where there's no `lockf`.
`.gitattributes` keeps every text file LF: midna embeds `init.bash`, `shim.sh` and the skill docs
with `include_str!`, and a CRLF checkout would build them in with `\r\n`.

`.github/workflows/build-windows.yml` builds and tests all this on every pull request.

### Terminals: which ConPTY

Windows 10's own ConPTY (kernel32) is old. It drops dim text (SGR 2), so Claude's dim
placeholder reads as typed text and a prompt queued for when Claude is idle waits forever. It
clears a new terminal's screen. It also keeps an app's kitty keyboard push to itself, and
probably its mouse mode. midnad uses Microsoft's current ConPTY instead, the one Windows Terminal
runs, when `conpty.dll` and `OpenConsole.exe` sit beside `midnad.exe` (`pty_windows.rs`
`conpty()`). Each terminal is then hosted by that `OpenConsole.exe`. VS Code and WezTerm ship it
the same way. `MIDNA_CONPTY=<path to a conpty.dll>` picks one, and `MIDNA_CONPTY=system` uses
Windows' own regardless. midnad's log says which one its terminals run in.

Once, on the newer ConPTY, a queued multi-line message vanished on its way into Claude Code 2.1.329:
nothing reached the input box, but the queue called it `sent`. The cause is unknown. On Windows the
queue now checks delivery into Claude's input box (`queue::deliver`). The text has to show in the
box, or it's typed once more. After Enter, Claude has to start on it (status, turn or title), or
Enter is pressed once more while the text is still in the box. Otherwise the message fails with a
needs-you item instead of counting as sent. macOS sends as before.

### Working folders and packaged apps

Windows won't rename or delete a folder that a running process works in, so midnad works in its
home, and so do the terminals' console hosts it starts.

A program inside an MSIX package, such as a terminal in the Claude desktop app, has its new files
under AppData redirected into the package's own folder. A midnad started there gets a home only
that package sees, and its socket there refuses every connection (WSAEINVAL). A test home under
`%TEMP%` isn't redirected, and the integration tests use one.

### Installing

`packaging/build-windows.sh` builds release binaries and assembles a folder,
`dist/<version>-windows/Midna`, holding `midna-app.exe`, `midnad.exe`, `midna.exe`, the newer
ConPTY (`conpty.dll`, `OpenConsole.exe`), the fonts' and ConPTY's licenses and
`midna-bundle.txt`. It won't build without the ConPTY (`--conpty FILE` names another copy). With
that marker next to it, `midna-app.exe` runs as an installed Midna (`nonmac/install.rs`).

There's no separate installer: the build installs itself (a person follows `docs/INSTALL-windows.md`). Its install folder is
`%LOCALAPPDATA%\Programs\<its name>` (`Midna`; Midna Dev's `Midna Dev`, a test build's `Midna
Test`; those two take `MIDNA_INSTALL_DIR` instead when it's set, else the folder their Settings ▸
Apps entry names when it holds a build, so a test install started later without the variable
stays put; never another Midna's folder, and Midna never looks anywhere but Programs). A build
run from `Programs\<its name>` always runs there. Run from
anywhere else, such as the folder a release zip unpacks to in Downloads, it doesn't run there
(`install::place`, before anything else at launch):

- nothing installed: it copies its folder in (`update_windows::swap_in`: each file as
  `<name>.new`, then renamed into place, the marker last), starts that copy and exits;
- the same version installed: it starts that copy and exits (a running one comes to the front);
- an older version: it asks a running app to quit and hands the install to the update helper
  (`update_windows::start_apply`), which swaps the files in with rollback once this launch has
  exited and starts the new app, as an update does;
- a newer version: it refuses, saying to uninstall that one first (Settings ▸ Apps).

It refuses to install from a folder holding anything but the build (`not_the_build`), so a marker
among someone's files never copies them. What it has to say goes to the console it was run from,
else a message box. The first launch of the installed copy says in a toast that it's installed
there (a note in `MIDNA_HOME\installed.txt` that it removes).

`midna-app.exe --install` does the same with no window, for a package manager (winget, later) or
a script (`install::install_main`): it copies the build in by the same rules, except that an older
build is swapped in from that process with `swap_in` (it renames running files aside) instead of
by the after-exit helper. Then it does what a launch from the install folder does (below) and
exits, starting no app. An app it asked to quit stays closed, and a running midnad keeps its build
until the app next starts and upgrades it. It prints each step to the console it was run from and
exits 1 when any step failed (refusals included), else 0. A build already installed and run with
`--install` brings its entries up to date. The headless commands (`--install`, `--start-daemon`)
mark their own standard handles not inheritable first: Rust starts children with handle
inheritance on, so the midnad they start would otherwise hold the caller's output pipe open, and
a script reading `--install`'s output would never see it end.

Explorer's Extract All marks every file of a downloaded zip with the Mark of the Web
(`Zone.Identifier`, ZoneId=3), and a copy keeps it. The copy into the install folder drops it
(`drop_web_mark`), so the installed `midna-app.exe` doesn't go through SmartScreen again when the
Start menu starts it: the person already chose to run that very build from the zip. The zip and
its unpacked folder keep their marks. The helpers and midnad are started with `CreateProcess`,
which SmartScreen never checks.

On each launch from its install folder it:

- installs midnad and the ConPTY files beside it (`midnad --install-self`) into
  `MIDNA_HOME\bin\<version>-<hash>`, unless that build is already there;
- adds itself to the Start menu (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Midna.lnk`);
- adds itself to Settings ▸ Apps (and Programs and Features), or brings that entry's version and
  folder up to date: a key under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall`
  named for the bundle id (`com.mrgnhnt.midna`, Midna Dev's `com.mrgnhnt.midna.dev`), with its
  name, version, publisher, icon, folder and size. Its Uninstall button runs `midna-app.exe
  --uninstall`; there's no Modify or Repair;
- registers the login entry and starts midnad if it isn't answering;
- copies the `midna` CLI into `~\.local\bin` and, unless it's on PATH already, adds that folder
  to the user's `Path` (`HKCU\Environment`, kept a `REG_EXPAND_SZ`, then `WM_SETTINGCHANGE`),
  noting it as `MidnaAddedToPath` under the Settings ▸ Apps key. A folder the human took off `Path`
  since stays off until Settings ▸ Agents ▸ midna CLI ▸ Add to Path. Midna Dev and
  `MIDNA_CLI_LINK_DIR` never touch `Path`.

`midna-app.exe --uninstall` (also what Settings ▸ Apps' Uninstall
runs) quits the running app (it would start midnad again), stops midnad (closing its terminals)
and removes the login entry, the CLI copy, the `Path` entry the install added (only that one),
the Start menu entry and the Settings ▸ Apps entry.
Once it has exited, a copy of it in `%TEMP%` (`--remove-install <folder> --wait <pid>`) removes
the build's own files from the folder (`update_windows::remove_install`: the executables,
ConPTY, `Fonts`, the marker last) and the folder once it's empty; anything else in it stays. The
home stays.

**Updates** (`updater.rs`, then `update_windows.rs`). A build with an update key reads
`windows-<channel>.json`, checks its `midna-update-v2` signature against the key list and its
version, OS, arch and `minimum_windows`, and downloads the zip to `MIDNA_HOME\updates\<version>\`,
as macOS does. It unpacks it with the zip crate (no paths outside the folder, no links, 2 GiB at
most) and checks the build: `midna-bundle.txt` is there and its `midnad.exe --selftest` reports
the feed's version. Then Settings and the status bar say "Update ready", as on macOS. Restart to
apply (or quitting) starts the staged `midna-app.exe --apply-update <install folder> --wait
<pid>` and the app quits. That helper waits for it to exit, copies each new file in beside its
old one as `<name>.new`, then one by one renames the old file to `<name>.old` (Windows renames a
running exe) and the new one into place, `midna-bundle.txt` last; if any rename fails it renames
everything back. A swap that went all the way lists the `.old` files it made in
`midna-update-leftovers.txt`; nothing else is ever deleted, so after a failed or interrupted swap
the old files stay. It starts the app (new or old) and exits. The new app deletes the listed
`.old` files and the staged builds no newer than itself, and starts as usual, which brings midnad onto its
build. An update that wasn't installed leaves its error in `updates\apply-failed.txt`, and the
app it started shows it as a failed check. `midna-app.exe --quit` (a script about to change the
install) leaves a ready update for next time. Builds aren't Authenticode-signed yet, so there's
no signer check; the signed feed pins the zip's sha256.

How releases build and publish it is in `docs/RELEASING.md` ("Windows").

## How each piece maps

| Area | macOS | Windows |
|---|---|---|
| Socket | AF_UNIX (`std::os::unix::net`) | AF_UNIX via `uds_windows` (`midna_proto::ipc`); a socket path is at most 108 bytes |
| Peer identity | `LOCAL_PEERPID` + audit token, codesign | `SIO_AF_UNIX_GETPEERPID`; no token or signature, so midnad matches the app against the install's record (`peer_windows.rs`, docs/SECURITY.md "On Windows") |
| Terminals | openpty + fork, `setsid` | ConPTY per terminal (`pty_windows.rs`): Microsoft's newer one beside midnad.exe, else Windows' own (see Terminals: which ConPTY); shell in a job object |
| Hang-up / kill | SIGHUP to the foreground group, then SIGKILL | `ClosePseudoConsole` (CTRL_CLOSE_EVENT), then `TerminateJobObject` |
| Signals (`sys::Sig`) | kill(2) | Hup/Term/Kill → TerminateProcess; Stop/Cont → NtSuspendProcess/NtResumeProcess; a "group" is the process plus its descendants |
| Process info (`procs`) | libproc, sysctl | Toolhelp snapshot for every process; one process (its parent, name, start; `bsd_info`, `parent_of`, `peer::ancestry`) asked of itself through one handle, with a snapshot only for one that can't be opened. GetProcessTimes, NtQueryInformationProcess (parent, command line), the PEB (cwd), GetExtendedTcpTable (listeners) |
| Load / memory guard | `getloadavg`, `vm_stat` | EWMA of GetSystemTimes busy share × CPUs; GlobalMemoryStatusEx |
| Keep awake | IOPMAssertion | PowerCreateRequest / PowerSetRequest(SystemRequired) |
| Lid and scheduled wakes | the lid's state; `pmset` wakes for scheduled work | the lid counts as open (`lid_none.rs`), and nothing wakes the PC |
| Agent terminals' `nice` | set in the child before exec | a priority class the keeper starts the shell with (`Spawn.nice`, `Priority::of_nice`), which its children inherit |
| `midna permissions` | each grant's state from macOS | notifications read as `unknown` (midnad can't see the switch); `open` goes to the matching `ms-settings:` page |
| Secrets (webhooks) | Keychain | Credential Manager (`CredWriteW`, generic, `"{service}/{id}"`) |
| Default shell | `$SHELL -l` | `MIDNA_SHELL`, else `SHELL` if it is a Windows path, else pwsh, else Windows PowerShell (`-NoLogo`) |
| PATH for terminals and agents | the login shell re-reads it | `sys::user_path()`: the system's and the user's from the registry, read fresh for each terminal, then midnad's own. A tool installed while midnad runs is found |
| Canonical paths | `std::fs::canonicalize` | `paths::canonical()` drops the `\\?\` prefix canonicalize adds, so projects and cwds are stored and shown as `D:\x` |
| Paths kept as text | split and checked on `/` | `midna_proto::paths` helpers (`base_name`, `program_name`, `is_absolute`, `is_under`, `inside`, `same_path`, `trim_end_sep`, `native`, `home_var`): `\` and `/` both separate, case doesn't count, `.exe` comes off a program's name, git's `C:/x` becomes `C:\x`, and `~` is `%USERPROFILE%`. On macOS each does what the inline code it replaced did |
| Agents' shell commands | Claude Code's `Bash` tool | `Bash` and `PowerShell` (`system::is_shell_tool`), which Windows agents mostly use: the load guard holds and queues PowerShell builds (`tool_command` reads `\` as a separator and the backtick as the escape), insights and links read its commands, and a rule for either shell covers both (`Bash(git push --force*)` also catches `PowerShell(git push --force)`) |
| Daemon start | launchd, `--launchd` | `midnad` detaches with `CREATE_NO_WINDOW` (breakaway from the job when allowed) |
| Installed binaries | `bin/current` symlink | `bin/current` is a text file naming the version dir; midnad finds `midna.exe` there (`install::current_cli`) or next to itself. The global hooks run `bin\midna.exe`, a copy each install refreshes (`install::stable_cli`) |
| Typed `claude` / `codex` (adopt) | sh shims in `MIDNA_HOME/shims` | the sh shims for Git Bash, plus `claude.exe` and `codex.exe` there: copies of midna.exe that run as `midna shim <agent>` under those names (`adopt::exe_shims`, refreshed when midna.exe changes; a running one is renamed aside). Every shell runs them, cmd included, with no argument mangling. `midna-shims.txt` marks the dir so the shim never takes one for the real agent |
| Shell integration | zsh (`ZDOTDIR`), bash (`--init-file`) and fish (`XDG_DATA_DIRS`) run midna's startup file: shims kept first on PATH, `claude`/`codex` aliases routed through them; zsh marks its prompt (OSC 133) | **PowerShell** (5.1 and 7) starts with `-NoExit -EncodedCommand`, a command that runs `shell/powershell/midna.ps1` after the profiles (no execution policy applies to it). Its wrapper around the user's prompt keeps the shims first, makes PowerShell's location the process's working folder (`Set-Location` never changes it, and midna reads a terminal's folder from there), and marks the prompt and input (OSC 133 A, B). With PSReadLine, Enter marks the output (C) unless the command is unfinished. ConPTY on Windows 10 passes a mark on at once but text on its next paint, so a mark written with text arrives ahead of it: each mark is written on its own, after a 15 ms pause. **Git Bash** gets `init.bash` as bash does on macOS (matched by program name, `bash.exe`), with `MIDNA_SHIMS` turned into a `/c/…` path by `cygpath`. Like bash on macOS it has no marks. Its `cd` moves the process's folder. **cmd**: the shims are first on PATH at start, and `cd` moves the folder |
| In-place upgrade / restart | exec with the same pid, terminals kept | a new midnad takes every terminal over from its keeper, so the pid changes; terminals kept (`upgrade_windows.rs`) |
| Agents' config folders | `CLAUDE_CONFIG_DIR` / `CODEX_HOME`, else `~/.claude` / `~/.codex` under `$HOME` | the same, with `~` as `%USERPROFILE%` (`paths::home_var`, as everywhere midna expands `~/`). A midnad started at login has no `HOME` (Git Bash sets one, Windows doesn't) |
| Held agent (`guard.hold_agents_at`) | a `sh -c` wrapper waits for its go file, then execs the agent | `midna.exe admit-wait GO MSG -- AGENT…` waits, then runs the agent as its child; midnad counts it started once it has a child (`admit::waiting`), or, for a Git Bash wrapper an older build left running, once its `.started` mark appears |
| Claude hooks | a `command` line run by sh | `command` is `midna.exe` and `args` its arguments, so Claude Code (2.1.139 or later) starts it without a shell. It runs a command line in Git Bash, or in PowerShell on a PC without Git, and a quoted path works in only one of them. `statusLine` has no `args`, so it's `midna hook claude statusline`: `midna.exe`'s folder is first on a terminal's PATH |
| Codex `notify` | `sh -c` wrapper chains the previous notify | `midna.exe hook codex notify [--global] -- PREV…`; the CLI runs PREV with the payload |
| Notifications | midnad: `osascript` and `afplay` when the app isn't running | midnad posts toasts itself (`notify_windows.rs`, XML in `midna_proto::toast`) and gives their app id its name and icon when nothing else registered it. A WAV plays through `PlaySoundW` at its volume beside a silent toast; any other file gets Windows' own sound |
| Title bar | hidden; AppKit draws the traffic lights and drags by the top | hidden; `ui/caption.rs` draws a 32px row above each window: the caption (`WindowControlArea::Drag`: move, Snap, double-click) and minimise / maximise / close |
| App icon and name | the bundle's `Midna.icns` and `CFBundleName` | `midna-app/build.rs` links in `packaging/assets/Midna.ico` (from `make-icon.py`; Midna Dev: `MidnaDev.ico`, inverted) as icon resource 1, where GPUI loads the window icon from, and a version resource whose `FileDescription` ("Midna", or "Midna Dev") is the name Task Manager shows |
| Notifications (app) | `UNUserNotificationCenter`; osascript in dev builds | WinRT toasts (`midna-app/src/notify_windows.rs`) under an AppUserModelID the app registers for the user at launch, `HKCU\Software\Classes\AppUserModelId\com.mrgnhnt.midna` with the name and icon (debug builds and Midna Dev: `com.mrgnhnt.midna.dev`). Group = the terminal (`clear`), tag = `notify.send`'s id (replace, `withdraw`). Clicks and buttons, from a banner or Action Center, come through a COM activator the app serves, with what to report carried as JSON in the toast's arguments; dismissals come from the toast's `Dismissed` event. A sound file plays through `PlaySoundW` beside a silent toast. Windows has no prompt: the permission is whether the human turned midna's toasts off |
| Floating badge | a non-activating `NSPanel` | GPUI's `PopUp` as a topmost tool window that is never activated (`WS_EX_NOACTIVATE`, `MA_NOACTIVATE`), clicked through where nothing is drawn (`ui/badge.rs`, `w32`) |
| One copy | LaunchServices: one app per bundle | a named event per `MIDNA_HOME` (`Local\midna-app-show-<hash>`, `instance.rs`): a second launch sets it and exits, and the running app brings its window to the front. Runs with the fake backend, under Slate and for snapshots always start |
| Console | n/a | a release `midna-app.exe` is a GUI program (`windows_subsystem = "windows"`): no console window. Console programs it runs get `CREATE_NO_WINDOW`. Debug builds keep their console |
| "You're looking at it" | `is_window_active` | `windows::in_use` / `windows::active_window`: also midna must be the foreground app. GPUI's Windows backend calls a window active while it's its thread's active window, which it stays after another app comes in front or it's minimized |
| "You're using this one" (`window.used`) | seconds since the last HID event | `GetLastInputInfo` (`used.rs`) |
| A terminal dragged out of its window | a borderless panel the size of the display, blind to the mouse | the same `PopUp`, given the badge's window styles (`badge::pass_clicks`) |

Codex's notify can't go through a sh wrapper on Windows: Git Bash's runtime re-parses a native
command line and mangles JSON (`{"type":"x"}` arrives empty, `a"b` turns into `a\b`).

Windows production paths (`midna_proto::paths::production_paths`): `%LOCALAPPDATA%\com.mrgnhnt.midna`,
`%LOCALAPPDATA%\Programs\Midna`, `~\.local\bin\midna.exe` and the Start menu's `Midna.lnk`. Midna
Dev never writes them.

## Shortcuts and wording

GPUI's `cmd` is the Windows key off macOS, and Windows keeps most Win+key combinations for itself,
so the defaults differ there. In a terminal a plain Ctrl+letter belongs to the shell and the agents
(^C, ^R, ^T, ^W, ^K), so midna's own shortcuts work like Windows Terminal's: they add Shift.

- Settings (`keys.*`): `midna-proto/src/settings.rs` gives each a second default (`keys(mac, other)`),
  used everywhere but macOS. ⌘X → Ctrl+Shift+X; ⇧⌘X, which would clash with it, → Ctrl+Alt+X; ⌥⌘X
  → Alt+Shift+X; ⌥⇧⌘X → Ctrl+Alt+Shift+X. Some follow Windows instead: Settings Ctrl+, · next and
  previous terminal Ctrl+Tab / Ctrl+Shift+Tab · new window Ctrl+Shift+N · mute Ctrl+Shift+M · focus
  the other split Ctrl+] · approve and deny Ctrl+Enter / Ctrl+Backspace (both fall through to the
  terminal when nothing is waiting, as ⌘↩ does).
  Added since the fork: move a terminal up or down Ctrl+Alt+Shift+↑ / ↓ · move to a new window
  Alt+Shift+N.
- The terminal's own keys (`actions::term_keys`, `TerminalView::own_key`): copy Ctrl+Shift+C, and
  Ctrl+C when something is selected (with nothing selected, or a second time on the same selection,
  it's ^C); paste Ctrl+V or Ctrl+Shift+V; cut Ctrl+Shift+X; select all Ctrl+Shift+A; paste as secret
  Alt+Shift+V; find Ctrl+Shift+F (F3 / Shift+F3 in it); scroll Ctrl+Shift+Home, End, PgUp, PgDn;
  undo and redo in Claude's input Ctrl+Z / Ctrl+Shift+Z (not Ctrl+Y, Claude Code's yank). Projects
  1–9 are Ctrl+1–9. `terminal.cmd_enter_sends` sends on Ctrl+Enter. Undoing a terminal's move to
  another window is Ctrl+Shift+Z while its toast shows.
- Overlays, text fields, Settings and clicks use plain Ctrl (`Modifiers::secondary()`, which is ⌘ on
  macOS): Ctrl+Z / Ctrl+Y, Ctrl+A/C/X/V, Ctrl+←/→ by words in text fields, Ctrl+click opens a link.
- Labels say "Ctrl+Shift+T" (`actions::pretty`); hints written in glyphs go through
  `actions::glyph_keys` (⌘ read as Ctrl).
- Hide (⌘H) and the composer's keys are macOS only. The macOS editing layer in the terminal (⌘← ⌘→
  ⌘⌫, ⌘↑ ⌘↓ in Claude's input) has no Windows twin.
- AltGr is Ctrl+Alt to Windows. GPUI types the AltGr character when the focused view takes text, so
  a Ctrl+Alt shortcut on a key with an AltGr character (Ctrl+Alt+E is € on a German layout) types
  the character there instead.

Text that names keys or the platform is picked when it's compiled: `midna_proto::wording::os(mac,
other)` gives the macOS literal on macOS and the Windows one elsewhere, so macOS text stays exactly
as written and `static` tables keep `&'static str`. `wording` also has the names for text put
together at run time (`MAC` "PC", `FINDER` "File Explorer", `SYSTEM_SETTINGS`). The setting
descriptions, the CLI's help and output, midnad's messages and the app's windows use it. Tests in
midna-proto, midna-cli and midna-app check, off macOS, that the settings, Settings window and help
name no Mac, macOS, Finder or Mac key (`wording::mac_words`).

Settings leaves out the rows for what only macOS has: Finder's "Open in Midna", haptics, waking for
scheduled work, the kernel-panic hold, Kass and the Accessibility grant. Nearby and everything
about other Macs is hidden on Windows, so its text keeps macOS wording, as do log lines and text on
paths that only run on macOS.

## What works

In CI, on every pull request (`windows-2022`, the newer ConPTY): midna-proto, midna-pty and
midna-cli's tests and midnad's unit tests, less
`a_killed_keeper_ends_its_terminal_and_what_the_shell_started`, which hits a race in
`Master::wait_exit` on the runner. midna-app's unit tests run too, one at a time, less
`temp_folders_are_listed_only_with_a_terminal_open`. midnad's integration tests are compiled
there but not run (see below), except `owner_windows`, which checks who gets the owner's role.

On the fork, on Windows 10 19045:

- midnad's integration tests: 194 to 196 of 204 on Windows' own ConPTY, fewer failures on the newer
  one.
- Agent calls are as quick as on macOS: 0.3 ms an agent RPC and 0.6 ms an `agent.hook` against a test daemon (0.1 ms for a human's call), with one terminal or five. They were 20 ms and 88 ms, because finding the caller's terminal and agent took a snapshot of every process (about 10 ms each), up to a few dozen times a hook.
- End to end, with `midnad.exe --foreground` on a temp `MIDNA_HOME` and the real `midna.exe`:
  - Terminals open and run commands for Windows PowerShell 5.1 (the default shell), cmd and Git Bash. `send` and `read --screen` work, `list` shows the console titles, and cwd is honoured.
  - A terminal's `PATH` is midna's shims dir followed by the inherited entries. `MIDNA_SESSION` and `TERM_PROGRAM=midna` are set.
  - `midna` run inside a terminal claims its terminal, and midnad checks the claim against the caller's pid and its ancestry.
  - `close` ends the terminal. Killing the daemon by PID leaves none of its descendants alive (conhost, the shells).
- The app draws through DirectX, starts a dev midnad and connects to it. Its windows move, snap,
  minimise, maximise and close through the title row.
- The app's toasts, in the background on a temp home: `notify test` and `notify send` post, with
  buttons, and `withdraw` and `notify clear` take them away. In Action Center, a click on a toast
  brought midna forward on its terminal, and a button's label reached a waiting `notify send --wait`.
- midnad's toasts, read back from Windows' toast history: `notify test` and `notify send` (with
  buttons) post, and sending the same id again replaces the toast.

## Not done yet

1. **Opening a folder.** `midna <path>` (open a folder in the app) still says it's macOS only.
   **Code signing**: the exes aren't signed, so SmartScreen warns the first time.
2. **Owner check without a signature.** midnad knows the app by the file the install recorded in
   `MIDNA_HOME\app.json` (docs/SECURITY.md, "On Windows"). A program running as the same user can
   rewrite that record, which signing would close. A release midnad needs the record, so an app
   from `cargo build --release` that was never installed gets an agent's role; a debug build with
   no record still goes by the exe's name.
3. **macOS wording.** The agents' reference (RPC catalog, `midna guide`, skill docs) still
   describes macOS.
4. **Integration tests: the product gaps they show.** The tests run on Windows through the helpers in `crates/midnad/tests/common/mod.rs` (and midna-cli's): `tmp()`, `sh()` and `posix_bin()` (Git for Windows' `usr\bin` tools, as 8.3 paths), `script()` (a `.sh` with a `.cmd` that runs it), and a copy of the test binary standing in for `nc -U`. Each test binary sets `MIDNA_SHELL` to Git's `sh`, so one-line commands get a POSIX shell as on macOS. What's Unix only is `cfg(unix)` with its reason: `shell_integration.rs`, in-place upgrade and restart (`upgrade.rs` checks the refusal instead), file modes, `/` as the root, and `adopt.rs`, whose fake agents are sh scripts (`adopt_windows.rs` covers Windows). The tests that still fail do so on the product:
   - **`.cmd` agents** used to get broken arguments: a `.cmd` ran as `cmd /d /s /c "…"`, and cmd drops every argument after a newline (Claude's system hint) and acts on `|`, `<`, `>` and `&` inside them (Codex's hint). Now a `.cmd` or `.bat` that is only a shim (npm's cmd-shim output, as in `claude.cmd` and `codex.cmd`, or one line ending in `%*` such as the tests' fake agents) is read and its program started directly, with the arguments quoted for it (`midna_proto::cmd_shim`). That covers terminals, typed `claude`/`codex` (`midna shim`) and the Codex notify command chained after midna's. npm's shim runs the `node.exe` beside it when there is one, else `node` from PATH. Any other batch file still runs through cmd, with the old limits. agent_args, global_hooks and agent_screen_prompts pass.
   - **Windows 10's own ConPTY**, used when the newer one isn't beside midnad (a cargo build without `.toolchain/conpty`), drops faint text (SGR 2), so Claude's dim placeholder reads as typed text and a queued restart waits forever (restart_queue). It also clears a new terminal's screen, so an exited agent's last screen isn't kept above its shell (shell_on_exit). That screen was also how midna told a "No" typed into Claude's folder-trust dialog from a "Yes"; it now also checks that the agent is still running (`trust::confirm`). It keeps an app's kitty keyboard push, and probably its mouse mode, to itself (prompt jumps in a full-screen view fail; the Enter tests expect legacy keys on it). Its first title is the program's path. The newer ConPTY fixes the rest (the title wasn't checked on it): restart_queue, shell_on_exit, the jumps and the kitty Enter tests pass on it. On the fork, with real Claude, a queued prompt and its follow-up were both typed and answered.
   - **One handle leaks** per terminal open and close on Windows' own ConPTY (`resources.rs`: 146 → 346 over 200 cycles). On the newer ConPTY `resources.rs` passes (twice so far: in a full run and alone).
   - **Intermittent: typed input gets lost.** Bytes sent to a fresh Git Bash terminal sometimes go missing: the first (`stream_attach_frames_roundtrip` once read `cho streamed-…`), a `\0` typed in a command, or the final Enter (`stream_keys_scroll_and_selection` fails about two runs in three). `steps_for_a_refused_prompt_clear_it_from_the_input_box`, `shell_session_input_read_close`, `apps_register_their_own_link_patterns`, `another_terminals_id_is_a_link_to_it` and `a_gui_size_undone_at_once_never_reaches_the_app` fail now and then too, in a full run only. Since the merge with beta.58, so have `osc_title_is_tracked`, `pr_refs_link_to_the_terminals_github_repo`, `link_pattern_previews_run_only_as_link_at_gave_them` and `keys_an_app_isnt_reading_dont_stop_its_output` (its 200 KB flood outlasts the 30 s wait under the full run's load); each passes alone. Whether the merge made this worse isn't known: a pre-merge build to compare with would have to fetch Ghostty's source again. Until the client set its read timeout on the reader's socket handle as well (a clone is a handle of its own on Windows), a lost frame hung `stream_attach_frames_roundtrip` for good instead of failing it.
5. **Shell integration, what's left.** A PowerShell alias for `claude` that names a full path skips the shims, and a profile that rebinds Enter to its own handler gets no output mark. Git Bash and cmd have no prompt marks: each prints its prompt in one write, which ConPTY would reorder. Marks depend on ConPTY painting within 15 ms, so on a very busy machine one may land early.
6. **Upgrades, and what they can lose.** Each terminal runs in a keeper (`midna-pty.exe`) that
   outlives midnad.
   - `daemon.upgrade` and `daemon.restart` hand every terminal to the new midnad
     (`upgrade_windows.rs`): the old one snapshots each screen into `handoff\handoff.json` (with
     each keeper's pipe and pid), lets go of the keepers, closes the socket and starts the new
     one, which attaches to every keeper, binds the socket, restores the screens and writes
     `handoff\resumed`. Session ids, screens and what runs in them are kept; midnad's pid
     changes, and clients reconnect. A new one that exits, or hasn't resumed in time, is ended,
     and the old one takes its socket and keepers back (`daemon.upgrade_failed`). A busy PC
     postpones it unless `force`, as on macOS.
   - A new build from before the keepers (its `--selftest` lists no `handoff_versions`) restarts
     once every agent is idle (`force` goes at once): every terminal closes, and the new midnad
     reopens each under its id, a shell in its folder below its old screen, an agent in its
     conversation. Whatever ran in a shell is lost, and a monitor isn't reopened. With Windows
     10's own ConPTY an agent never looks idle (see above), so only `force` restarts.
   - A midnad that's killed or crashes (`taskkill /F`) leaves each terminal running in its
     keeper, and the next one re-attaches to them (`pty_recover_windows.rs`), reading the visible
     screen back from the console. Scrollback, colours past the 16, the alternate screen's flag
     and modes an app asked for (mouse, kitty keys, bracketed paste) are lost until the app sets
     them again, and some output can show twice until the next change redraws it. A keeper the
     new midnad can't attach to is ended, and its session can be restarted. `daemon.started`
     lists the sessions re-attached.
7. **Global hooks.** `bin\current` is a text file, not a link, so the global entries name `bin\midna.exe` instead, a copy of the current `midna.exe` that stays at the same path (`install::stable_cli`, used by `global_hooks::global_cli`). `midnad --install-self` refreshes it after each update, and midnad does it again whenever it finds the copy out of date. A copy a hook is running can't be replaced, so it's renamed aside and removed later. Nothing in midna deletes it, `--uninstall` included (MIDNA_HOME stays). Claude's entries and Codex's notify entry call that midna.exe directly, with no shell to check that it's there first (the macOS sh lines check `-x`), so if someone deletes MIDNA_HOME by hand without `midna hooks uninstall`, Claude's hooks report errors and the previous notify command stops too. In a `claude` outside midna, midna.exe runs for each hook and does nothing. An install from before Claude's hooks ran without a shell shows as out of date until it's installed again. No program built into Windows could stand in for the check: cmd.exe would put Codex's JSON, and the model's text in it, through cmd's parser, and PowerShell 5.1 and cscript drop its quotes.
8. **Console windows.**
   - midnad runs with a hidden console (`CREATE_NO_WINDOW`) so its git and other console children share it and no windows flash. With `DETACHED_PROCESS` each one opened a window.
   - A daemon killed with `taskkill /F` can leave a headless `conhost.exe` (a terminal's host on Windows' own ConPTY) behind; a normal stop closes them. On the newer ConPTY, one such kill left no `OpenConsole.exe` or shell behind.
9. **Socket path length.** A `MIDNA_HOME` deep enough to push `midnad.sock` past 108 bytes fails with "path must be shorter than SUN_LEN". The default home is short; a deep temp dir isn't.
10. **Not on Windows:**
   - **In the app**: the composer, audio in the attach sheet (playing, recording, transcripts:
     `nonmac/audio.rs`), path chips and their Quick Look (`terminal/path_chips.rs`), the open-in-editor
     menu (it looks for Mac apps), haptics, Kass and the badge's sling (a drop goes straight into the
     corner). Each is hidden or does nothing. HEIC images can't be attached. Windows can't say when the
     screen's shared, so `notify.badge.sharing` `hide` and `count` keep the badge out of every capture.
     Moving terminals between windows is in, but has only been compiled and unit tested on Windows.
   - **Nearby** (pairing with other Midnas, sharing with them, driving them) is built on Bonjour (`dns_sd`), CoreFoundation, `poll` and Unix file calls. On Windows `src/nearby_none.rs` stands in for `src/nearby/` with the same calls: `peers.list` reports Nearby off ("Nearby isn't on Windows yet"), the other `peers.*`, `share.*`, `drive.*` and `inbox.list` calls refuse with that, and the hooks other modules call do nothing. `nearby.rs` and `nearby_objects.rs` are Unix only.
   - **Streams' producers** start in their own process group (`sys::new_group`) and stop with their tree (`sys::signal_group`), but `stream_producers.rs` is Unix only (its producers are `/bin/sh` scripts, checked with `ps` and `setsid`), so they're untested on Windows.
   - **Open-file limit** (`fd_limit`): Windows has no soft limit to raise; running out of handles (ERROR_TOO_MANY_OPEN_FILES) gets the same "out of handles" message. **Zombie reaping** (`reaper`) is Unix only: Windows keeps no zombies. Their tests are Unix only.
   - **Link preview commands** moved into `midna_proto::preview_cmd`. On Windows a command runs with no console window and only it is killed at the timeout (no process groups); PATH comes from the environment (no login shell); a bare name is also looked up with `.exe`, `.cmd` and `.bat`. Apps declare no preview command (there's no bundle `Info.plist`), so only link patterns' `preview:` commands run.
