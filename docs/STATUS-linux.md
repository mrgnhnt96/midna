# Linux status

midnad, its terminals, the `midna` CLI and the app build and run on x86_64 Linux, the app under X11
and Wayland. Every release carries a `.deb` and an AppImage ([INSTALL-linux.md](INSTALL-linux.md));
how they're made is in [RELEASING.md](RELEASING.md#linux). They run on glibc 2.35 or later. The tests
run on Ubuntu 24.04.

Terminals, live upgrade and the socket are the same `cfg(unix)` code macOS runs. Linux code is in
`cfg(target_os = "linux")` modules or branches, and Apple-only code stays `cfg(target_os = "macos")`.
What the app does the same off macOS is shared with Windows (`cfg(not(target_os = "macos"))`,
`midna-app/src/nonmac/`).

## Build

Needs Rust 1.99.1, a C toolchain, `git`, `curl`, `xz` and Python 3 (tests only). Some tests also use
`zsh`, `fish` and the `sound-theme-freedesktop` package. The app also needs, on Ubuntu:

```sh
sudo apt install libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libfontconfig-dev mesa-vulkan-drivers
```

```sh
scripts/setup-toolchain.sh   # Zig 0.15.2 and Ghostty's source, in .toolchain/
. ./env.sh
cargo build -p midnad -p midna-cli -p midna-app
scripts/test.sh -p midnad -p midna-cli -p midna-app
scripts/linux-shots.sh shots   # open the app on virtual displays and save pictures of it
```

`.github/workflows/build-linux.yml` builds and tests all this on every pull request, and keeps the
pictures as the run's `linux-screenshots` artifact. `scripts/linux-shots.sh` says what it needs
installed. It draws with Mesa's software Vulkan driver, so it needs no graphics card.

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
| Notifications | `org.freedesktop.Notifications` on the session bus. midnad posts them itself while no app is connected, and clicking one of those does nothing. | `notify_linux.rs` |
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

## The app

| Piece | On Linux | Where in `midna-app/src` |
|---|---|---|
| Title bar | The window manager's. Where it leaves that to the app (GNOME on Wayland), midna draws a 32px row with the buttons and sides the desktop is set to, and resizes by the window's edges. | `ui/caption.rs` |
| One copy | One app per `MIDNA_HOME`: a second launch brings the first one's window forward and exits. | `instance_linux.rs` |
| Notifications | `org.freedesktop.Notifications`, with buttons where the service has them. Linux has no permission to ask for: "off" means nothing on the desktop shows notifications. | `notify_linux.rs` |
| Links and files | `xdg-open`; showing a file in its folder asks the file manager over D-Bus (`org.freedesktop.FileManager1`), else opens the folder. | `opener.rs` |
| Choosing files | The desktop's own picker, through its portal (`xdg-desktop-portal` and a backend such as `xdg-desktop-portal-gtk`). With none, a notification says what to install. | `opener.rs` (`pick`) |
| Floating badge | X11 with a compositor only. Wayland doesn't let an app place its window or keep it on top, and without a compositor it can't be see-through. Elsewhere it's docked in the main window. | `ui/badge.rs`, `ui/badge_x11.rs` |
| "Keep on top" for a pop-out | X11. Hidden on Wayland. | `ui/popout.rs` |
| Dragging a terminal out of its window | X11, as on Windows. On Wayland the row is drawn in the window it came from, and can't be dropped in another. | `ui/drag_overlay.rs`, `ui/row_drag.rs` |
| Reduced motion | GNOME's Reduce Animation, read at launch. | `ui/twilight.rs` |
| Symbols | ⎿, ⏵ and ⏺ are drawn as └, ▶ and ●: desktops often have no font with them. | `terminal.rs` (`drawn`) |

## Install and updates

Only a packaged build installs itself: one with `midna-bundle.txt` beside `midna-app`, whose first
line says which package it came in. Any other build is dev mode.

| Piece | On Linux | Where in `midna-app/src` |
|---|---|---|
| First launch | Copies midnad and `midna` into `MIDNA_HOME/bin/current` and registers the service (below). An AppImage also writes its own desktop entry and icon, and links `~/.local/bin/midna`. | `nonmac/install_linux.rs` |
| Updates | An AppImage replaces its own file. A `.deb` says what's out, and apt replaces it. | `updater.rs`, `update_linux.rs` |
| `midna <folder>` | The user's systemd starts the app (`systemd-run --user`), so that it isn't an agent of the terminal it was typed in. The app writes where it is to `MIDNA_HOME/bin/app-path` at each launch. | `midna-cli/src/main.rs` |
| Uninstall | `midna-app --uninstall`. The `.deb`'s `prerm` runs it for each signed-in account. | `lifecycle.rs`, `packaging/linux/prerm` |

## Shortcuts and wording

Shortcuts are Windows' (docs/STATUS-windows.md, "Shortcuts and wording") except in a terminal, where
**Ctrl+C and Ctrl+V always go to the shell**, selection or not. Copy is Ctrl+Shift+C; paste is
Ctrl+Shift+V or Shift+Insert (`actions::term_keys`).

Text that names the platform goes through `midna_proto::pc!("Windows", "Linux")`.

## The service

`midnad --install-service` writes `com.mrgnhnt.midna.daemon.service`, enables it, and starts it
when no midnad answers on the socket yet. `midnad --remove-service` stops and removes it. Both act
on the `MIDNA_HOME` they're given.

- `KillMode=process`: stopping midnad ends its own terminals its own way; systemd kills nothing else.
- `KillSignal=SIGINT`: midnad takes SIGTERM as "restart in place", SIGINT as "stop".
- A midnad started before the desktop has no `DISPLAY` or `WAYLAND_DISPLAY`. New terminals get them
  from the systemd user manager, which desktops tell.

## Who the caller is

Only the owner's app may make owner-only calls. Linux has no code signatures, so midnad checks what
the kernel says about the process on the other end of the socket (`peer_linux.rs`): it runs as the
same user, its program carries our signature, and it doesn't come from midnad or one of its
terminals. Whatever can't be read makes the caller an agent. `docs/SECURITY.md` ("Role detection")
has the details and what this can't stop.

For the app to be recognized:

- Build midnad with `MIDNA_UPDATE_PUBKEY`, and sign `midna-app` with that key's secret half after
  every other change to the file. `packaging/package-linux.sh` does (`docs/RELEASING.md`, "Signing
  the Linux app").
- Start the app from the desktop or with `midna <folder>`. One started directly inside a Midna
  terminal, or by midnad, is an agent.

Debug builds can name the app by path instead (`MIDNA_APP_PATH`) or trust another key
(`MIDNA_APP_PUBKEY`, base64).

## Not on Linux

These are off, and left out of `midna settings list`; `midna help` leaves Nearby out too:

- **Nearby** (pairing with other Midnas, sharing with them): `nearby_none.rs` stands in, and its
  calls say "Nearby isn't on Linux yet".
- **Scheduled wakes** (`keep_awake.wake`): setting an RTC alarm takes root.

`midna permissions open` says it isn't on Linux: it opens a macOS settings pane.
