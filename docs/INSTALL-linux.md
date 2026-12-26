# Installing Midna on Linux

Midna for Linux comes as a `.deb` for Ubuntu and Debian, and as an AppImage, one file that runs on
most other distributions and updates itself.

**Needs:** 64-bit x86 (x86_64), glibc 2.35 or later (Ubuntu 22.04, Debian 12, Fedora 36), X11 or
Wayland, a Vulkan driver, and systemd to start Midna's background service when you sign in. Midna
doesn't install the programs you run in it: get Claude Code or Codex for agents.

| Compare | `.deb` | AppImage |
|---|---|---|
| Runs on | Ubuntu 22.04 and later, Debian 12 and later | Any distribution with what's above, and FUSE |
| Installing needs `sudo` | Yes | No |
| Who has it | Everyone on the computer | You |
| Updates | Tells you a new version is out; you install it | Replaces itself |

Use one of them, not both. To change from the AppImage to the `.deb`, uninstall the AppImage first
([section 6](#6-uninstall)); your projects and settings stay.

## 1. Download

Open [Midna's releases](https://github.com/mrgnhnt96/midna/releases) and pick the newest release. Betas are marked
**Pre-release**. Under Assets, download one of:

- `Midna-<version>-amd64.deb`
- `Midna-<version>-x86_64.AppImage`

**Update channels** is a release that only holds the update feeds. It has nothing to download.

## 2. Install

Follow the part for the file you downloaded.

### The .deb

Install it with apt, which also installs the libraries Midna needs:

```sh
sudo apt install ~/Downloads/Midna-<version>-amd64.deb
```

Give the path to the file: with only its name, apt looks for a package called that. Then open **Midna** from your list of apps, or run `midna-app`.

### The AppImage

Put the file where it can stay, under a name without the version, and let it run:

```sh
mkdir -p ~/Applications
mv ~/Downloads/Midna-<version>-x86_64.AppImage ~/Applications/Midna.AppImage
chmod +x ~/Applications/Midna.AppImage
~/Applications/Midna.AppImage
```

An update replaces the file and keeps its name, so a version in the name would soon be wrong. The
folder has to be one you can write to, or Midna can't update itself.

Opening an AppImage takes FUSE's `fusermount3` (or `fusermount`). If it's missing, install the
`fuse3` package. Where you can't, `APPIMAGE_EXTRACT_AND_RUN=1 ~/Applications/Midna.AppImage` unpacks
the file and runs it without FUSE.

If you move the file later, open it once from its new place. The entry in your list of apps then
starts it from there.

## 3. First run

The first time Midna opens, it sets itself up for your account:

- It copies the background daemon, `midnad`, into Midna's home (see "Where Midna keeps its files").
- It adds midnad to your systemd user services and starts it. From then on it starts when you sign
  in. The daemon owns your terminals, so they keep running when you close the app.
- The AppImage also adds **Midna** to your list of apps, and links the `midna` command. The `.deb`
  brings both itself.

To keep midnad from starting when you sign in, run
`systemctl --user disable com.mrgnhnt.midna.daemon.service`. Midna leaves it off, and starts it when
you open the app. **Fix**, next to Settings ▸ System ▸ **Login item**, switches it back on.

## 4. The `midna` command

`midna` is the command-line tool that agents, and you, use to drive Midna (`midna --help`,
`midna ls`, …). `midna <folder>` opens a folder in the app. Terminals that Midna opens already have
the command.

- **The .deb** puts it in `/usr/bin`, so every terminal has it.
- **The AppImage** links it at `~/.local/bin/midna`. If `~/.local/bin` isn't on your PATH, sign out
  and in: Ubuntu and Fedora add the folder once it exists. Elsewhere, add
  `export PATH="$HOME/.local/bin:$PATH"` to your shell's startup file. Midna never edits those files.

A `midna` in `~/.local/bin` that isn't Midna's is left alone. Settings ▸ Agents ▸ **midna CLI** shows
where the command is, or what's wrong.

## 5. Updates

Midna checks for a new version every 6 hours while the app is open. Settings ▸ General ▸ **Updates**
shows what it found, and **Check now** checks right away.

- **The AppImage** downloads the new version and shows *<version> ready*. **Restart to apply**
  replaces the file and opens Midna again. Quitting replaces it too, for the next time you open it.
- **The .deb** shows *<version> is out*. **Get it** opens the release's page. Download the new `.deb`,
  install it with the same `sudo apt install` command, then quit and reopen Midna.

Your terminals keep running through both kinds of update. An AppImage in a folder you can't write to
behaves like the `.deb`: it says what's out and doesn't replace itself.

Where the updates come from:

- **Feed.** Midna looks at the `channels` release of `mrgnhnt96/midna` on GitHub
  (`https://github.com/mrgnhnt96/midna/releases/download/channels/linux-<channel>.json`). It's
  compiled into the build; the setting `updates.feed_url` changes it.
- **Channel.** `updates.channel` is `beta` or `stable`. A build of a beta version
  (`0.1.0-beta.58`) follows `beta` until you pick one, because those builds are published only to the
  beta feed. `beta` offers the newest Linux build of any kind; `stable` only builds of a stable
  version, and until the first of those is published, it reads as up to date.
- **Signature.** Every feed entry is signed. Midna checks the signature against the update key built
  into it, then the AppImage's sha256, and then that the file is the version the feed named. It
  refuses a feed or file that fails any of these.

## 6. Uninstall

**This closes every terminal in Midna**, so run it from another terminal app. Midna refuses to
uninstall from one of its own.

The `.deb`:

```sh
sudo apt remove midna
```

The AppImage:

```sh
~/Applications/Midna.AppImage --uninstall
rm ~/Applications/Midna.AppImage
```

Both quit the app, stop midnad, and remove its service and the `midna` command. The entry in your list
of apps and its icon go too.

They leave Midna's **home**, `~/.local/share/com.mrgnhnt.midna`: your projects, settings, terminal
history and logs. Delete that folder for a clean slate; if you install again without deleting it, you
pick up where you left off. The global agent hooks Midna put in Claude's or Codex's settings stay as
well. To remove them, run `midna hooks uninstall` before you uninstall, with Midna open, and approve
it there.

**Other people on the computer.** `apt remove` takes the service off every account that's signed in at
the time. Someone who wasn't signed in still has theirs, running its own copy of midnad. They can
remove it with:

```sh
~/.local/share/com.mrgnhnt.midna/bin/current/midnad --remove-service
```

## Where Midna keeps its files

| What | The .deb | The AppImage |
|---|---|---|
| The app | `/usr/lib/midna`, with `/usr/bin/midna-app` | The file you downloaded |
| The `midna` command | `/usr/bin/midna` | `~/.local/bin/midna` |
| Entry in the list of apps | `/usr/share/applications/com.mrgnhnt.midna.desktop` | `~/.local/share/applications/com.mrgnhnt.midna.desktop` |
| Icon | `com.mrgnhnt.midna.png` under `/usr/share/icons/hicolor` | `com.mrgnhnt.midna.png` under `~/.local/share/icons/hicolor` |

Both keep the rest under your own account:

| What | Where |
|---|---|
| The home: state, settings, logs (`app.log`, `midnad.log`), the daemon's socket, downloaded updates (`updates/`) | `~/.local/share/com.mrgnhnt.midna` |
| The daemon that runs, and its `midna` | `~/.local/share/com.mrgnhnt.midna/bin/current` |
| The service | `~/.config/systemd/user/com.mrgnhnt.midna.daemon.service` |

`$XDG_DATA_HOME` replaces `~/.local/share` and `$XDG_CONFIG_HOME` replaces `~/.config` where you set
them. If you set them only in a shell's startup file, `apt remove` can't see them: run
`midna-app --uninstall` yourself first.

## When something goes wrong

Midna's own log is `~/.local/share/com.mrgnhnt.midna/app.log`; the daemon's is `midnad.log` beside it.

- **The AppImage says it can't mount, or names `fusermount`.** Install `fuse3` (section 2).
- **No window opens.** Run `midna-app`, or the AppImage, from another terminal app to see what it
  says. Midna draws with Vulkan: on Ubuntu and Debian, `mesa-vulkan-drivers` has the driver for Intel
  and AMD graphics, and one that needs no graphics card. NVIDIA's comes with its own driver.
- **"Couldn't register" next to Login item.** systemd didn't take the service, and the row says why.
  Midna still starts midnad, so terminals work until you sign out.
- **"Couldn't open the file picker".** Midna uses the desktop's own. Install `xdg-desktop-portal` and
  the backend for your desktop, such as `xdg-desktop-portal-gtk`, then sign in again.
- **`midna <folder>` says it can't tell where the Midna app is.** Open the app once yourself first.
- **The app is refused things only you may do,** and `midnad.log` says `gets an agent's role`. An app
  started directly in one of Midna's terminals counts as an agent. Quit it and open it from your
  list of apps, or with `midna <folder>`.
- **An update failed.** Settings ▸ General ▸ Updates shows why, and the old version keeps running.
  Download the new AppImage and put it in the old one's place.
