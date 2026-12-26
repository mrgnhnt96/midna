---
title: Troubleshooting
description: "Fix midna on Mac, Windows or Linux: the app won't open, midnad isn't running, or the midna command isn't found."
---

## "midnad not running"

The app can't reach the daemon. It retries every second and reconnects on its own.

- **midnad restarting…** is normal for a few seconds during an update or `midna daemon restart`.
- On a Mac, check **Settings › Permissions › Login item**. If it isn't on, click **Fix**, which opens **System Settings › General › Login Items**, and allow Midna under **Allow in the Background**.
- On Linux, **Couldn't register** next to **Settings › System › Login item** means systemd didn't take the service; the row says why. **Retry** tries again.
- Quit and reopen midna. Every launch makes sure the daemon is installed and running.
- Still stuck? Check `midnad.log` (see [Logs](#logs)).

If the daemon crashed or was killed on a Mac or Linux, its terminals are gone and show as exited. On Windows they keep running and midna re-attaches to them, though scrollback is lost.

## `midna: command not found`

Inside a midna terminal, `midna` is always on `PATH`. On Windows, open a new terminal outside midna after installing; if it's still not found, **Settings › Agents › midna CLI** has **Add to Path**. On Linux with the AppImage, make sure `~/.local/bin` is on your `PATH` (signing out and in is enough on Ubuntu and Fedora). On a Mac, outside a midna terminal, open **Settings › Agents › midna CLI**:

- If `~/.local/bin` isn't on your `PATH`, it shows the line to add to your shell config, like `export PATH="$HOME/.local/bin:$PATH"`.
- If it says **Not installed**, click **Install to ~/.local/bin**.
- If something else is already at `~/.local/bin/midna`, midna leaves it alone. Remove it first.

## macOS won't open Midna

- Download it from the [download page](/download/) and drag it into Applications.
- midna needs Apple Silicon and macOS 12 or later.
- If macOS still blocks it, look in **System Settings › Privacy & Security** for an **Open Anyway** button.

## Windows won't run Midna

- **Windows protected your PC:** the app isn't code-signed yet. Click **More info**, then **Run anyway**.
- Extract the whole zip first, and run `midna-app.exe` from a folder that holds only what was in it.
- midna needs 64-bit (x64) Windows 10 version 1809 or later, or Windows 11.
- If nothing happens, `%LOCALAPPDATA%\com.mrgnhnt.midna\app.log` says why.

## Midna won't open on Linux

- **The AppImage says it can't mount, or names `fusermount`:** install the `fuse3` package.
- **No window opens:** run `midna-app`, or the AppImage, from another terminal app to see what it says. Midna draws with Vulkan; on Ubuntu and Debian, `mesa-vulkan-drivers` has the driver for Intel and AMD graphics. NVIDIA's comes with its own driver.
- **The file picker won't open:** install `xdg-desktop-portal` and the backend for your desktop, such as `xdg-desktop-portal-gtk`, then sign in again.
- **Midna refuses things only you may do:** an app started directly inside a midna terminal counts as an agent. Quit it and open it from your list of apps.

## An agent can't do something

That's often on purpose. Most refusals say what to do next, and many raised a Needs you item. Use the **Test** field in [Rules](/docs/rules/#testing-an-action) or `midna check` to see what decides an action.

## A terminal is stuck on "needs you"

Press <kbd>⌘</kbd> <kbd>J</kbd> (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>J</kbd> on Windows and Linux) to see what it's waiting on. If the agent's dialog is already gone, **Dismiss** the item. `midna explain <terminal-id>` shows why the terminal has its status.

## A typed `claude` doesn't show its status

Agents typed into a shell are picked up through a small wrapper on `PATH`. If your shell config replaces `PATH` in an unusual way, or the **Hooks** item in the status bar is amber, open it and reinstall. `midna hooks status` shows the state per agent.

## Webhooks aren't arriving

- Check the delivery path strip in **Triggers**, or `midna webhooks status`, for whether Tailscale Funnel is up and which URL to use.
- In GitHub's webhook settings, check **Recent Deliveries**. A 401 means the secrets don't match.
- In midna, check the trigger's deliveries. **Filtered** says which filter said no; **no trigger** means nothing listens to that event or the trigger has no secret.
- A trigger only fires when it's switched on.

## Logs

Both logs are in `~/Library/Application Support/com.mrgnhnt.midna` on a Mac, `%LOCALAPPDATA%\com.mrgnhnt.midna` on Windows and `~/.local/share/com.mrgnhnt.midna` on Linux:

- `app.log`: the app, including updates
- `midnad.log`: the daemon

`midna events --follow` shows everything happening as it happens.

## Something else

[Report an issue](https://github.com/mrgnhnt96/midna/issues/new/choose) with your version (`midna info`) and what's in the logs. <kbd>⌘</kbd> <kbd>K</kbd> (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>K</kbd>) › **Report an issue…** fills in the details for you.
