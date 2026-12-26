---
title: Install and update
description: Install midna on a Mac or Windows PC, what it sets up on first launch, how updates work, and how to uninstall.
---

## Requirements

- **Mac:** Apple Silicon and macOS 12 or later. There's no Intel build.
- **Windows:** 64-bit (x64) Windows 10 version 1809 or later, or Windows 11. There's no Arm build.
- [Claude Code](https://docs.anthropic.com/en/docs/claude-code) or [Codex](https://github.com/openai/codex) if you want to run agents; midna doesn't install them. On Windows, midna's Claude Code hooks need Claude Code 2.1.139 or later. Install [Git for Windows](https://gitforwindows.org) if you want a Git Bash terminal.

## Install on a Mac

1. Go to the [download page](/download/). The newest `.dmg` downloads from GitHub. You can also get it from the [Releases page](https://github.com/mrgnhnt96/midna/releases).
2. Open the `.dmg` and drag **Midna** into **Applications**.
3. Open Midna.

## Install on Windows

1. Go to the [download page](/download/). The newest `Midna-<version>-windows-x86_64.zip` downloads from GitHub. You can also get it from the [Releases page](https://github.com/mrgnhnt96/midna/releases).
2. Right-click the zip and choose **Extract All…**.
3. Run `midna-app.exe` in the extracted **Midna** folder. These builds aren't code-signed yet, so Windows may show **Windows protected your PC**. Click **More info**, then **Run anyway**.

The first run copies Midna into `%LOCALAPPDATA%\Programs\Midna`, adds it to the Start menu and to **Settings › Apps**, and starts it there. It needs no administrator rights. Start Midna from the Start menu after that; you can delete the zip and the extracted folder.

## What the first launch sets up

On a Mac, midna checks these on every launch, so nothing needs redoing after an update.

- **The daemon.** `midnad` is installed into `~/Library/Application Support/com.mrgnhnt.midna/bin/` and registered as a login item, so your terminals are running when you log in. If macOS holds the login item back, **Settings › Permissions › Login item** shows **Fix**, which opens **System Settings › General › Login Items**.
- **The CLI.** `midna` is linked into `~/.local/bin` if that folder is on your `PATH`. If it isn't, **Settings › Agents › midna CLI** shows the line to add to your shell config. midna never edits your shell files. Inside midna terminals the CLI is always on `PATH`.

On Windows:

- **The daemon.** `midnad` is installed into `%LOCALAPPDATA%\com.mrgnhnt.midna` and started when you sign in. You can switch that off in **Settings › Apps › Startup** or Task Manager.
- **The CLI.** `midna.exe` is copied into `%USERPROFILE%\.local\bin`, and that folder is added to your user `Path` if it isn't there. Terminals opened before that need to be reopened.

A short setup screen walks through notifications, a first project, webhooks and a theme. Every step can be skipped and done later from Settings.

**Permissions.** midna needs nothing special to run terminals. macOS asks about notifications the first time midna has one to show. On a Mac, Accessibility is optional and only asked for when [Kass](https://kass.mrgnhnt.com) dictation needs it; read [the note on the security page](/docs/security/#accessibility) before granting it.

## Differences on Windows

- **Shortcuts.** These docs show Mac keys. On Windows, use Ctrl instead of <kbd>⌘</kbd>, and in a terminal usually add <kbd>Shift</kbd> (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>K</kbd> opens the command bar, <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>T</kbd> a new agent). Approve and deny are <kbd>Ctrl</kbd> <kbd>Enter</kbd> and <kbd>Ctrl</kbd> <kbd>Backspace</kbd>. **Settings** lists every key and lets you change it.
- **Not there yet.** Nearby (other computers), the composer, audio attachments, Kass dictation and opening a folder with `midna <path>`.

## Updates

midna checks for updates a few seconds after launch and every 6 hours after that. A new version is downloaded in the background and verified before anything happens:

- its SHA-256 matches the update feed
- the feed entry carries midna's ed25519 signature
- on a Mac, the app's code signature is valid and from the same Apple Team ID

When it's ready, the status bar shows **Update ready · restart to apply**. midna swaps the app in one step and relaunches, then upgrades `midnad` and keeps your terminals running. Updates never go to an older version.

**Channels.** `updates.channel` is `stable` or `beta`, which also gets prereleases. The default is `stable` on a Mac; on Windows a beta build follows `beta`. Switch in **Settings › Updates** or with:

```bash
midna settings set updates.channel beta
```

Going back to stable doesn't downgrade you; you stay on the beta until a newer stable release comes out.

```bash
midna updates status    # running and available versions
midna updates check     # check now
```

`midna updates install` is yours to run. An agent that asks gets a Needs you item, unless you turn on **Settings › Agents may install updates** (`agents.may_install_updates`) for one that should install and test each beta as it lands.

## Uninstall

**On a Mac:**

1. Quit midna.
2. In Terminal.app (not a midna terminal), run:

   ```bash
   /Applications/Midna.app/Contents/MacOS/midna-app --uninstall
   ```

   This stops the daemon, which **ends every terminal**, removes the login item and removes the CLI link.
3. Move Midna to the Trash.

**On Windows:** open **Settings › Apps**, find **Midna** and choose **Uninstall**. This quits midna and stops the daemon, which **ends every terminal**.

Your projects, rules, triggers, settings and event log stay in `~/Library/Application Support/com.mrgnhnt.midna` on a Mac and `%LOCALAPPDATA%\com.mrgnhnt.midna` on Windows. Delete that folder to remove them too.
