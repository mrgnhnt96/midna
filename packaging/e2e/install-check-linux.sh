#!/bin/bash
# Install a Midna for Linux release file the way a person would, use it, and uninstall it.
#   packaging/e2e/install-check-linux.sh Midna-0.2.0-amd64.deb 0.2.0 [options]
#   packaging/e2e/install-check-linux.sh Midna-0.2.0-x86_64.AppImage 0.2.0 …
#     --claude                 also run the real Claude Code in it (step 4)
#     --update DIR|released    also update it (step 5)
#     --shots DIR              keep pictures of the app
#
# 1. Installs the .deb with apt, or puts the AppImage in ~/Applications, and starts the app under
#    X11: its window opens, midnad runs as the user's service, and the desktop entry, the icon and
#    the midna command are there.
# 2. Opens a terminal with the midna command and reads what it printed.
# 3. midnad takes the app for the owner's, and refuses a copy of midna named midna-app, also from
#    a terminal.
# 4. With --claude: installs Claude Code the way Anthropic's docs do, points it at
#    stub-claude-api.py (no account needed), and runs it in a terminal. midna follows its turn
#    from its hooks. Step 7 does the same under Wayland.
# 5. With --update: DIR holds linux-feed.json, a signed entry for a newer version at
#    http://127.0.0.1:8791/, and that AppImage. `released` changes nothing in the app, which then
#    finds the newest release in the feed it was built with. The .deb says it's out and stays as
#    it is. The AppImage replaces itself, starts again, and the terminal from step 2 is still
#    running.
# 6. Quits the app and restarts the user's systemd, as signing out and in does: midnad is back.
# 7. Under Wayland, `midna <folder>` in a Midna terminal starts the app, on that folder, and it's
#    still the owner's.
# 8. Uninstalls: everything step 1 added is gone, no Midna process is left, and the home (the
#    person's projects and settings) stays.
#
# It installs the real Midna for this user and then removes it, and --claude writes this user's
# Claude Code config, so it only runs on a throwaway machine: CI must be set, and no Midna
# installed. package-linux.yml runs it on every build before a release can publish, and
# check-release-linux.yml on the published files. It needs sudo, systemd, and what those install.
set -Eeuo pipefail

usage() { echo "usage: install-check-linux.sh FILE VERSION [--claude] [--update DIR|released] [--shots DIR]" >&2; exit 2; }
[ $# -ge 2 ] || usage
file=$(realpath "$1") version=$2 update="" shots="" claude=""
here=$(cd "$(dirname "$0")" && pwd)
shift 2
while [ $# -gt 0 ]; do
  case "$1" in
    --claude) claude=1; shift ;;
    --update) if [ "$2" = released ]; then update=released; else update=$(realpath "$2"); fi; shift 2 ;;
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
pids=() claude_terminal=""
fail() {
  trap - ERR
  set +e # an empty log is no reason to stop here
  {
    for log in "$home/app.log" "$home/midnad.log" "$work"/*.log; do
      [ -f "$log" ] || continue
      echo "--- $log"
      grep -v 'keysym\|xkbcomp' "$log" | tail -60
    done
    if [ -n "$claude_terminal" ]; then
      echo "--- Claude's terminal"
      "$cli" read "$claude_terminal" --screen || true
      "$cli" explain "$claude_terminal" || true
    fi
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
setting() { "$cli" settings get "$1" --json | jq -r .value; }
state_of() { "$cli" get "$1" --json | jq -r .status.state; }
in_state() { grep -qxE "$2" <<<"$(state_of "$1")"; }
shot() { # shot <name>: a picture of the display in use
  [ -n "$shots" ] || return 0
  sleep 3 # let the window draw
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then grim "$shots/$kind-$1.png"; else import -window root "$shots/$kind-$1.png"; fi
}
role_of() { "$1" call daemon.info | jq -r .role; }
appimage_is() { [ "$(sha256sum <"$appimage")" = "$1  -" ]; }
no_process() { ! pgrep -x 'midnad|midna-app|midna' && ! app_pid; }

# Claude Code, with what a person's first run answers: the theme, the key and this folder's trust.
install_claude() {
  local key=sk-ant-stub-0000000000000000000000000000
  curl -fsSL --retry 5 https://claude.ai/install.sh | bash >"$work/claude-install.log" 2>&1 || fail "Claude Code installs"
  echo "  ok  Claude Code is installed: $("$HOME/.local/bin/claude" --version)"
  mkdir -p "$work/project" "$HOME/.claude"
  jq -n --arg key "$key" '{env: {ANTHROPIC_BASE_URL: "http://127.0.0.1:8765", ANTHROPIC_API_KEY: $key,
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", DISABLE_AUTOUPDATER: "1"}}' >"$HOME/.claude/settings.json"
  jq -n --arg key "${key: -20}" --arg project "$work/project" '{hasCompletedOnboarding: true, theme: "dark",
    customApiKeyResponses: {approved: [$key], rejected: []},
    projects: {($project): {hasTrustDialogAccepted: true}}}' >"$HOME/.claude.json"
}
# claude_turn <x11|wayland>: run it in a terminal and watch midna follow its turn.
claude_turn() {
  local id said
  start stub python3 "$here/stub-claude-api.py" 8765
  id=$("$cli" open --agent claude --name "claude-$1" --cwd "$work/project" --prompt 'What does the stub say?')
  "$cli" focus "$id" >/dev/null
  claude_terminal=$id
  until_ok 90 "midna shows Claude working" in_state "$id" working
  shot "$1-claude-working"
  until_ok 90 "then done" in_state "$id" 'done|idle'
  until_ok 10 "Claude shows the stub's answer" shows "$id" 40217
  shot "$1-claude-done"
  # Only Claude's own hooks tell midna the prompt's words and the conversation's id.
  said=$("$cli" explain "$id")
  ok "the state came from Claude's hooks" grep -q 'agent\.prompt_submitted.*What does the stub say' <<<"$said"
  ok "midna knows the conversation" test "$("$cli" get "$id" --json | jq -r '.agent_info.conversation_id // empty')"
  claude_terminal=""
  kill "${pids[-1]}"
}

# ---------------------------------------------------------------- a signed-in user
echo "==> $(basename "$file") on $(. /etc/os-release && echo "$PRETTY_NAME")"
uid=$(id -u)
sudo loginctl enable-linger "$(id -un)"
export XDG_RUNTIME_DIR="/run/user/$uid" DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus"
until_ok 30 "the user has a systemd" systemctl --user show-environment
unset DISPLAY WAYLAND_DISPLAY
export LIBGL_ALWAYS_SOFTWARE=1
for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do export VK_DRIVER_FILES=$icd; done

# Setup is done, and the updater looks at the feed step 5 serves. Without --update it looks
# where it always does.
mkdir -p "$home"
echo '{"onboarding":{"finished":true}}' >"$home/app-state.json"
if [ "$update" = released ]; then
  echo '{"version":1,"settings":{"agents.may_install_updates":true}}' >"$home/state.json"
elif [ -n "$update" ]; then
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
"$cli" focus "$terminal" >/dev/null
shot x11
ok "the app is still running" app_pid

echo "==> Only the app is the owner"
until_ok 60 "midnad took the app for the owner's" reported
ok "midnad didn't turn it down" not refused_app
mkdir "$work/copy"
cp "$home/bin/current/midna" "$work/copy/midna-app"
ok "a copy of midna named midna-app is an agent" test "$(role_of "$work/copy/midna-app")" = agent
ok "it can't stop midnad" not "$work/copy/midna-app" call daemon.stop
ok "midnad still runs" daemon_is
ok "agents.may_force_close is off" test "$(setting agents.may_force_close)" = false
# shellcheck disable=SC2016
refused=$("$cli" open --name renamed-copy -- bash -c '"$0" settings set agents.may_force_close true --no-wait; echo "exit=$?"; exec sleep 1000' "$work/copy/midna-app")
until_ok 30 "the copy is refused an owner-only setting in a terminal" shows "$refused" 'exit=[1-9]'
ok "agents.may_force_close is still off" test "$(setting agents.may_force_close)" = false
"$cli" focus "$refused" >/dev/null
shot x11-refused

if [ -n "$claude" ]; then
  echo "==> Claude Code"
  install_claude
  claude_turn x11
fi

if [ -n "$update" ]; then
  echo "==> Update"
  if [ "$update" = released ]; then
    feed="$work/linux-feed.json"
    curl -fsSL --retry 5 https://github.com/mrgnhnt96/midna/releases/download/channels/linux-beta.json -o "$feed"
    for s in updates.channel updates.feed_url; do
      ok "$s is at its default" test "$("$cli" settings get "$s" --json | jq '.value == .default')" = true
    done
  else
    feed="$update/linux-feed.json"
  fi
  newer=$(jq -r .version "$feed")
  before=$(app_pid) old_sum=$(sha256sum <"$(realpath "$app")")
  "$cli" updates check >/dev/null
  if [ "$kind" = deb ]; then
    until_ok 60 "it says $newer is out" state_is available
    ok "it names the version" test "$("$cli" updates --json | jq -r '(.status // .).available_version')" = "$newer"
    ok "it didn't replace itself" test "$(sha256sum <"$(realpath "$app")")" = "$old_sum"
    shot x11-update-out
  else
    until_ok 300 "it has $newer ready" state_is ready
    shot x11-update-ready
    "$cli" updates install >/dev/null
    until_ok 60 "the AppImage is $newer" appimage_is "$(jq -r .sha256 "$feed")"
    until_ok 60 "the app started again" app_changed "$before"
    until_ok 60 "its window is open" xdotool search --onlyvisible --class "$id"
    said=$(reported_at)
    sleep 2 # it's in whole seconds
    "$cli" updates check >/dev/null
    until_ok 60 "it's still the owner's" reported_since "$said"
    ok "midnad didn't turn it down" not refused_app
    ok "it runs $newer" grep -q "^Midna $newer appimage\." "$(dirname "$(readlink "/proc/$(app_pid)/exe")")/midna-bundle.txt"
    if [ "$update" = released ]; then
      version=$newer
      until_ok 120 "midnad is $newer too" daemon_is
    fi
    shot x11-updated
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
shot wayland
ok "the app is still running" app_pid
if [ -n "$claude" ]; then claude_turn wayland; fi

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
