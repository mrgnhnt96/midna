#!/bin/bash
# Install a Midna for Linux release file the way a person would, use it, and uninstall it.
#   packaging/e2e/install-check-linux.sh Midna-0.2.0-amd64.deb 0.2.0 [--update DIR] [--shots DIR]
#   packaging/e2e/install-check-linux.sh Midna-0.2.0-x86_64.AppImage 0.2.0 …
#
# 1. Installs the .deb with apt, or puts the AppImage in ~/Applications, and starts the app under
#    X11: its window opens, midnad runs as the user's service, and the desktop entry, the icon and
#    the midna command are there.
# 2. Opens a terminal with the midna command and reads what it printed.
# 3. midnad takes the app for the owner's, and refuses a copy of midna named midna-app.
# 4. With --update: DIR holds linux-feed.json, a signed entry for a newer version at
#    http://127.0.0.1:8791/, and that AppImage. The .deb says it's out and stays as it is. The
#    AppImage replaces itself, starts again, and the terminal from step 2 is still running.
# 5. Quits the app and restarts the user's systemd, as signing out and in does: midnad is back.
# 6. Under Wayland, `midna <folder>` in a Midna terminal starts the app, on that folder, and it's
#    still the owner's.
# 7. Uninstalls: everything step 1 added is gone, no Midna process is left, and the home (the
#    person's projects and settings) stays.
#
# --shots DIR keeps a picture of the app from steps 1 and 6.
#
# It installs the real Midna for this user and then removes it, so it only runs on a throwaway
# machine: CI must be set, and no Midna installed. package-linux.yml runs it on every build before
# a release can publish. It needs sudo, systemd, and what that workflow installs.
set -Eeuo pipefail

usage() { echo "usage: install-check-linux.sh FILE VERSION [--update DIR] [--shots DIR]" >&2; exit 2; }
[ $# -ge 2 ] || usage
file=$(realpath "$1") version=$2 update="" shots=""
shift 2
while [ $# -gt 0 ]; do
  case "$1" in
    --update) update=$(realpath "$2"); shift 2 ;;
    --shots) mkdir -p "$2"; shots=$(realpath "$2"); shift 2 ;;
    *) usage ;;
  esac
done
case "$file" in *.deb) kind=deb ;; *.AppImage) kind=appimage ;; *) usage ;; esac

id=com.mrgnhnt.midna
home="$HOME/.local/share/$id"
unit="$id.daemon.service"
unit_file="$HOME/.config/systemd/user/$unit"
wants="$HOME/.config/systemd/user/default.target.wants/$unit"
entry="$HOME/.local/share/applications/$id.desktop"
icon="$HOME/.local/share/icons/hicolor/256x256/apps/$id.png"
link="$HOME/.local/bin/midna"
appimage="$HOME/Applications/Midna.AppImage"
if [ "$kind" = deb ]; then app=/usr/bin/midna-app cli=/usr/bin/midna; else app=$appimage cli=$link; fi

[ -n "${CI:-}" ] || { echo "This installs and removes the real Midna. It only runs on CI." >&2; exit 2; }
[ ! -e "$home" ] && [ ! -e "$unit_file" ] && [ ! -e /usr/lib/midna ] && [ ! -e "$link" ] || { echo "Midna is already on this machine." >&2; exit 2; }

work=$(mktemp -d)
pids=()
fail() {
  {
    for log in "$home/app.log" "$home/midnad.log" "$work"/*.log; do
      [ -f "$log" ] || continue
      echo "--- $log"
      grep -v 'keysym\|xkbcomp' "$log" | tail -60
    done
    echo "--- journal"
    journalctl --user -n 40 --no-pager 2>&1 || true
    pgrep -a -f midna || true
  } >&2
  echo "::error::FAIL $1" >&2
  exit 1
}
trap 'fail "line $LINENO: $BASH_COMMAND"' ERR
# shellcheck disable=SC2317
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
}
trap cleanup EXIT

# ok <what> <command…>: it works. until_ok <seconds> <what> <command…>: it does within that time.
ok() {
  local what=$1
  shift
  "$@" >/dev/null 2>&1 || fail "$what"
  echo "  ok  $what"
}
until_ok() {
  local seconds=$1 what=$2 end
  shift 2
  end=$((SECONDS + seconds))
  until "$@" >/dev/null 2>&1; do
    [ "$SECONDS" -lt "$end" ] || fail "$what (waited $seconds s)"
    sleep 0.3
  done
  echo "  ok  $what"
}
not() { ! "$@"; }
start() { # start <name> <command…>
  local name=$1
  shift
  "$@" >"$work/$name.log" 2>&1 </dev/null &
  pids+=("$!")
}

# The app's process: an AppImage's own is called AppRun, so by its executable.
# Other users' processes can't be read, and the ERR trap would report each one as a failure.
app_pid() {
  local p
  for p in /proc/[0-9]*; do
    case "$(readlink "$p/exe" 2>/dev/null || true)" in */usr/lib/midna/midna-app) echo "${p##*/}"; return 0 ;; esac
  done
  return 1
}
app_changed() { local p; p=$(app_pid) && [ "$p" != "$1" ]; }
daemon() { "$cli" call daemon.info; }
daemon_is() { [ "$(daemon | jq -r .version)" = "$version" ]; }
daemon_pid() { daemon | jq -r .pid; }
new_daemon() { local p; p=$(daemon_pid) && [ -n "$p" ] && [ "$p" != "$1" ]; }
shows() { grep -q "$2" <<<"$("$cli" read "$1" --screen)"; }
update_state() { "$cli" updates --json | jq -r '(.status // .).state'; }
state_is() { [ "$(update_state)" = "$1" ]; }
# Only the owner's app may report its update state, so any report means midnad took it for that.
reported() { local s; s=$(update_state) && [ -n "$s" ] && [ "$s" != unknown ]; }
reported_at() { "$cli" updates --json | jq -r '(.status // .).reported_at'; }
reported_since() { reported && [ "$(reported_at)" != "$1" ]; }
refused_app() { grep -q "gets an agent's role" "$home/midnad.log"; }
role_of() { "$1" call daemon.info | jq -r .role; }
no_process() { ! pgrep -x 'midnad|midna-app|midna' && ! app_pid; }

# ---------------------------------------------------------------- a signed-in user
echo "==> $(basename "$file") on $(. /etc/os-release && echo "$PRETTY_NAME")"
uid=$(id -u)
sudo loginctl enable-linger "$(id -un)"
export XDG_RUNTIME_DIR="/run/user/$uid" DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus"
until_ok 30 "the user has a systemd" systemctl --user show-environment
unset DISPLAY WAYLAND_DISPLAY
export LIBGL_ALWAYS_SOFTWARE=1
for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do export VK_DRIVER_FILES=$icd; done

# Setup is done, and the updater looks at the feed step 4 serves. Without --update it looks
# where it always does.
mkdir -p "$home"
echo '{"onboarding":{"finished":true}}' >"$home/app-state.json"
if [ -n "$update" ]; then
  start feed python3 -m http.server 8791 --bind 127.0.0.1 --directory "$update"
  echo '{"version":1,"settings":{"updates.feed_url":"http://127.0.0.1:8791/linux-feed.json","agents.may_install_updates":true}}' >"$home/state.json"
fi

echo "==> Install"
if [ "$kind" = deb ]; then
  sudo apt-get install -y -q "$file"
  ok "the desktop entry starts it" test -f "/usr/share/applications/$id.desktop"
  ok "its icon is there" test -f "/usr/share/icons/hicolor/256x256/apps/$id.png"
  ok "midna is on the PATH" test "$(command -v midna)" = /usr/bin/midna
else
  mkdir -p "$(dirname "$appimage")"
  install -m755 "$file" "$appimage"
fi

echo "==> Start it under X11"
export DISPLAY=:97
start xvfb Xvfb "$DISPLAY" -screen 0 1400x900x24 -nolisten tcp
until_ok 30 "a display" xdotool getdisplaygeometry
start openbox openbox --sm-disable
sleep 1
start app-x11 "$app"
until_ok 60 "its window is open" xdotool search --onlyvisible --class "$id"
until_ok 60 "midnad $version is running" daemon_is
ok "midnad is the user's service" systemctl --user is-active "$unit"
ok "it starts at sign-in" systemctl --user is-enabled "$unit"
if [ "$kind" = appimage ]; then
  until_ok 15 "the desktop entry starts the AppImage" grep -qxF "Exec=\"$appimage\"" "$entry"
  ok "the desktop entry is valid" desktop-file-validate "$entry"
  ok "its icon is there" test -f "$icon"
else
  ok "the .deb's own entry is the only one" not test -e "$entry"
fi

echo "==> Open a terminal"
# It prints a sum, so the command line itself never matches.
# shellcheck disable=SC2016
terminal=$("$cli" open --name install-check -- bash -c 'echo $((40000 + 217)); exec sleep 1000')
until_ok 30 "the terminal shows what its program printed" shows "$terminal" 40217
sleep 3
if [ -n "$shots" ]; then import -window root "$shots/$kind-x11.png"; fi
ok "the app is still running" app_pid

echo "==> Only the app is the owner"
until_ok 60 "midnad took the app for the owner's" reported
ok "midnad didn't turn it down" not refused_app
mkdir "$work/copy"
cp "$home/bin/current/midna" "$work/copy/midna-app"
ok "a copy of midna named midna-app is an agent" test "$(role_of "$work/copy/midna-app")" = agent
ok "it can't stop midnad" not "$work/copy/midna-app" call daemon.stop
ok "midnad still runs" daemon_is

if [ -n "$update" ]; then
  echo "==> Update"
  newer=$(jq -r .version "$update/linux-feed.json")
  before=$(app_pid) old_sum=$(sha256sum <"$(realpath "$app")")
  "$cli" updates check >/dev/null
  if [ "$kind" = deb ]; then
    until_ok 60 "it says $newer is out" state_is available
    ok "it names the version" test "$("$cli" updates --json | jq -r '(.status // .).available_version')" = "$newer"
    ok "it didn't replace itself" test "$(sha256sum <"$(realpath "$app")")" = "$old_sum"
  else
    until_ok 120 "it has $newer ready" state_is ready
    "$cli" updates install >/dev/null
    until_ok 60 "the AppImage is $newer" cmp "$appimage" "$update/$(jq -r '.url | split("/") | last' "$update/linux-feed.json")"
    until_ok 60 "the app started again" app_changed "$before"
    until_ok 60 "its window is open" xdotool search --onlyvisible --class "$id"
    said=$(reported_at)
    "$cli" updates check >/dev/null
    until_ok 60 "it's still the owner's" reported_since "$said"
    ok "midnad didn't turn it down" not refused_app
    ok "it runs $newer" grep -q "^Midna $newer appimage\." "$(dirname "$(readlink "/proc/$(app_pid)/exe")")/midna-bundle.txt"
  fi
  ok "the terminal is still running" shows "$terminal" 40217
fi

echo "==> Sign out and in"
ok "the app quits" "$app" --quit
until_ok 30 "it's gone" not app_pid
before=$(daemon_pid)
sudo systemctl restart "user@$uid.service"
until_ok 60 "midnad is back, with no app running" new_daemon "$before"
ok "it's the service" systemctl --user is-active "$unit"
ok "nothing started the app" not app_pid
kill "${pids[@]}" 2>/dev/null || true
unset DISPLAY

echo "==> Start it under Wayland, with midna <folder> in a terminal"
printf 'output HEADLESS-1 resolution 1400x900\nxwayland disable\nfor_window [app_id=".*"] floating enable\n' >"$work/sway.conf"
start sway env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$work/sway.conf"
socket() { find "$XDG_RUNTIME_DIR" -maxdepth 1 -name "$1" ! -name '*.lock' | head -1 | grep .; }
until_ok 30 "a compositor" socket 'sway-ipc.*'
until_ok 30 "its display" socket 'wayland-*'
WAYLAND_DISPLAY=$(basename "$(socket 'wayland-*')")
SWAYSOCK=$(socket 'sway-ipc.*')
export WAYLAND_DISPLAY SWAYSOCK
window_up() { grep -q "\"app_id\": \"$id" <<<"$(swaymsg -t get_tree)"; }
folder_open() { grep -qF "$work/a folder" <<<"$("$cli" list --json)"; }
mkdir "$work/a folder"
"$cli" open --name folder -- env "WAYLAND_DISPLAY=$WAYLAND_DISPLAY" "$cli" "$work/a folder" >/dev/null
until_ok 60 "its window is open" window_up
until_ok 60 "it's the owner's" reported
ok "midnad didn't turn it down" not refused_app
until_ok 30 "it opened the folder" folder_open
sleep 3
if [ -n "$shots" ]; then grim "$shots/$kind-wayland.png"; fi
ok "the app is still running" app_pid

echo "==> Uninstall"
if [ "$kind" = deb ]; then
  sudo apt-get remove -y -q midna
  ok "the package's files are gone" not test -e /usr/lib/midna
  ok "the desktop entry is gone" not test -e "/usr/share/applications/$id.desktop"
else
  "$appimage" --uninstall
  ok "the desktop entry is gone" not test -e "$entry"
  ok "the icon is gone" not test -e "$icon"
  rm "$appimage"
fi
until_ok 30 "no Midna process is left" no_process
ok "the service is gone" not test -e "$unit_file"
ok "it won't start at sign-in" not test -L "$wants"
ok "the midna command is gone" not test -e "$cli"
ok "the home stays" test -f "$home/state.json"
echo "Midna $version installs, runs and uninstalls."
