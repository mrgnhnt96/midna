# Linux status

midnad, its terminals and the `midna` CLI build and run on x86_64 Linux (`midna-proto`, `midnad`,
`midna-cli`). The app (`midna-app`), packages, updates and releases aren't here yet, so there's
nothing to install: this is for building and testing. It's built and tested on Ubuntu 24.04.

Terminals, live upgrade and the socket are the same `cfg(unix)` code macOS runs. Linux code is in
`cfg(target_os = "linux")` modules or branches, and Apple-only code stays `cfg(target_os = "macos")`.

## Build

Needs Rust 1.99.1, a C toolchain, `git`, `curl`, `xz` and Python 3 (tests only). Some tests also use
`zsh`, `fish` and the `sound-theme-freedesktop` package.

```sh
scripts/setup-toolchain.sh   # Zig 0.15.2 and Ghostty's source, in .toolchain/
. ./env.sh
cargo build -p midnad -p midna-cli
scripts/test.sh -p midnad -p midna-cli
```

`.github/workflows/build-linux.yml` builds and tests all this on every pull request.

The Secret Service test needs a keyring, so it only runs when asked. In a private bus:

```sh
dbus-run-session -- bash -ec '
  echo -n test | gnome-keyring-daemon --unlock --components=secrets
  MIDNA_TEST_KEYRING=1 cargo test -p midnad --lib through_the_keyring'
```

## How each piece works

| Piece | On Linux | Where |
|---|---|---|
| Secrets | The Secret Service on the session bus (GNOME Keyring, KWallet, KeePassXC). With none, setting a secret fails and says what to install; it's never written to a file. | `webhooks/secret_service.rs` |
| Notifications | `org.freedesktop.Notifications` on the session bus. Clicking one does nothing yet: there's no app to open. | `notify_linux.rs` |
| Sounds | The freedesktop theme's sounds and midna's own, through `pw-play`, `paplay` or `aplay`. | `notify_linux.rs`, `notify_media.rs` |
| Keep awake | A logind idle inhibitor, and GNOME's session manager where there is one. Closing the lid still suspends. | `keep_awake_linux.rs` |
| Processes, CPU, memory | `/proc`. | `procs_linux.rs`, `guard.rs` |
| Memory pressure | From the share of memory in use: warning from 85%, critical from 95%. | `guard.rs` |
| Which app opens a link | `mimeapps.list` and `mimeinfo.cache`. | `schemes_linux.rs` |
| Start at sign-in | A systemd user service (below). | `service.rs` |
| Folders | Home is `$XDG_DATA_HOME/com.mrgnhnt.midna` (`~/.local/share/…`); the unit goes in `$XDG_CONFIG_HOME/systemd/user`. | `midna-proto/src/paths.rs` |

Two things about Linux ptys that differ from macOS (`pty.rs`):

- `FIONREAD` on a master counts the terminal's output, not the app's unread input, and the kernel
  keeps input that doesn't fit. So a write never waits for room.
- A write to a terminal nothing has open succeeds and is dropped. midnad asks for `POLLHUP` first,
  so a message queued for an ended terminal fails instead of counting as sent.

## The service

`midnad --install-service` writes `com.mrgnhnt.midna.daemon.service`, enables it, and starts it
when no midnad answers on the socket yet. `midnad --remove-service` stops and removes it. Both act
on the `MIDNA_HOME` they're given.

- `KillMode=process`: stopping midnad ends its own terminals its own way; systemd kills nothing else.
- `KillSignal=SIGINT`: midnad takes SIGTERM as "restart in place", SIGINT as "stop".
- A midnad started before the desktop has no `DISPLAY` or `WAYLAND_DISPLAY`. New terminals get them
  from the systemd user manager, which desktops tell.

## Who the caller is

Every caller on the socket is an agent, so owner-only calls are refused whoever makes them: no
program name makes a process the app (`peer.rs`). Telling the owner's app from an agent comes with
the app. `MIDNA_APP_PATH` names the app in debug builds only, for the tests.

## Not on Linux

These are off, and left out of `midna settings list`; `midna help` leaves Nearby out too:

- **Nearby** (pairing with other Midnas, sharing with them): `nearby_none.rs` stands in, and its
  calls say "Nearby isn't on Linux yet".
- **Scheduled wakes** (`keep_awake.wake`): setting an RTC alarm takes root.

`midna <folder>` and `midna permissions open` say they aren't on Linux: the first needs the app,
the second opens a macOS settings pane.
