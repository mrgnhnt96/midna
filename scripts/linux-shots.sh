#!/bin/bash
# Linux: open the app on virtual displays, drawn by the software Vulkan driver, and save
# screenshots. Nothing shows on a real screen. It runs the fake backend, so no midnad.
#
#   scripts/linux-shots.sh <folder for the pictures> [path to midna-app]
#   ONLY='wayland-*' scripts/linux-shots.sh …   # just the pictures with those names
#
# - X11: Xvfb with openbox, and picom so the badge can float.
# - Wayland, title bars by the compositor: sway.
# - Wayland, title bars by the app: weston, which like GNOME doesn't draw them.
#
# Fails when a window doesn't open or the app stops. What it looks like is for someone to check.
#
# Ubuntu: xvfb openbox picom xdotool imagemagick sway grim weston dunst dbus-daemon
#         mesa-vulkan-drivers libxkbcommon-x11-0 fonts-dejavu-core
set -euo pipefail

if [ -z "${MIDNA_SHOTS_BUS:-}" ]; then
  # A session bus of its own: the desktop's notifications and portals stay out of it.
  export MIDNA_SHOTS_BUS=1
  exec dbus-run-session -- "$0" "$@"
fi

mkdir -p "${1:?usage: scripts/linux-shots.sh <folder> [midna-app]}"
out=$(cd "$1" && pwd)
app=$(realpath "${2:-${CARGO_TARGET_DIR:-target}/debug/midna-app}")
work=$(mktemp -d)
pids=()
# shellcheck disable=SC2317
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

# Only this script's settings reach the app, and nothing from a Midna terminal it's run in.
for v in $(compgen -e | grep '^MIDNA_' | grep -v '^MIDNA_SHOTS_BUS$' || true); do unset "$v"; done
unset DISPLAY WAYLAND_DISPLAY
export MIDNA_BACKEND=fake MIDNA_DEV=1 MIDNA_HOME="$work/home" MIDNA_REDUCE_MOTION=1
export MIDNA_W=1200 MIDNA_H=760
export XDG_RUNTIME_DIR="$work/run" LIBGL_ALWAYS_SOFTWARE=1
mkdir -m 700 "$XDG_RUNTIME_DIR"
mkdir "$work/state"
for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do export VK_DRIVER_FILES=$icd; done

fail() {
  for log in "$work"/*.log; do echo "--- ${log##*/}"; grep -v 'keysym\|xkbcomp' "$log" | tail -40; done >&2
  echo "linux-shots: $1" >&2
  exit 1
}

# until_ok <what> <command…>: wait up to 30 s for the command to work.
until_ok() {
  local what=$1 i
  shift
  for i in $(seq 150); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 0.2
  done
  fail "gave up waiting for $what"
}

start() { # start <name> <command…>
  local name=$1
  shift
  "$@" >"$work/$name.log" 2>&1 &
  last=$!
  pids+=("$last")
}

stop() { # TERM: a script's background jobs ignore INT
  kill "$1" 2>/dev/null || true
  wait "$1" 2>/dev/null || true
}

# app_shot <name> <what takes the picture> [VAR=value…]: run the app that way and take one.
app_shot() {
  local name=$1 shoot=$2 app_pid
  shift 2
  # shellcheck disable=SC2053
  if [[ $name != ${ONLY:-*} ]]; then return 0; fi
  # With the fake backend the app keeps its state in the current folder. Setup is done, except
  # where the picture is of it.
  rm -f "$work/state/app-state.json"
  if [ "$name" != x11-setup ]; then echo '{"onboarding":{"finished":true}}' >"$work/state/app-state.json"; fi
  start "app-$name" env -C "$work/state" "$@" "$app"
  app_pid=$last
  until_ok "the app's window ($name)" window_up
  sleep "${SETTLE:-4}"
  kill -0 "$app_pid" 2>/dev/null || fail "the app stopped ($name)"
  "$shoot" "$out/$name.png" || fail "no picture ($name)"
  stop "$app_pid"
  echo "$out/$name.png"
}

# --- X11
export DISPLAY=:97
start xvfb Xvfb "$DISPLAY" -screen 0 1400x900x24 -nolisten tcp
until_ok "Xvfb" xdotool getdisplaygeometry
xsetroot -solid '#345' 2>/dev/null || true
start openbox openbox --sm-disable
start picom picom --backend xrender --config /dev/null
sleep 1
window_up() { xdotool search --onlyvisible --class com.mrgnhnt.midna; }
x11_shot() { import -window root "$1"; }

app_shot x11-setup x11_shot
app_shot x11-main x11_shot
app_shot x11-light x11_shot MIDNA_FAKE_SETTINGS=theme=light
app_shot x11-settings x11_shot MIDNA_DEBUG_SETTINGS=1
app_shot x11-badge x11_shot MIDNA_DEBUG_BADGE=list MIDNA_W=700 MIDNA_H=500 MIDNA_DEBUG_BADGE_DOCK=1
unset DISPLAY

# --- Wayland under sway
printf 'output HEADLESS-1 resolution 1400x900\nxwayland disable\nfloating_modifier none\nfor_window [app_id=".*"] floating enable\n' >"$work/sway.conf"
start sway env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$work/sway.conf"
socket() { find "$XDG_RUNTIME_DIR" -maxdepth 1 -name "${1:-wayland-*}" ! -name '*.lock' | head -1 | grep .; }
until_ok "sway" socket
WAYLAND_DISPLAY=$(basename "$(socket)")
export WAYLAND_DISPLAY
SWAYSOCK=$(socket 'sway-ipc.*')
export SWAYSOCK
window_up() { swaymsg -t get_tree | grep -q '"app_id": "com.mrgnhnt.midna'; }

app_shot wayland-main grim
app_shot wayland-settings grim MIDNA_DEBUG_SETTINGS=1
swaymsg exit >/dev/null 2>&1 || true
unset WAYLAND_DISPLAY SWAYSOCK

# --- Wayland where the app draws the title row. weston runs as a window on the X display: with no
# display at all it has no mouse or keyboard, which GPUI won't start without.
export DISPLAY=:97
start weston weston --backend=x11 --renderer=pixman --width=1400 --height=860 --socket=midna-weston --idle-time=0 --no-config
until_ok "weston" socket midna-weston
export WAYLAND_DISPLAY=midna-weston
window_up() { sleep 3; } # weston doesn't say which windows are open

app_shot wayland-title-row x11_shot
