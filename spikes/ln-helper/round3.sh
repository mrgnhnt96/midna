#!/bin/bash
# Round 3: the helper lives at a FIXED path inside a host app, and each new build replaces the
# whole host app in place (the way an app update swaps Midna.app). See README.md.
#   round3.sh build            three host builds (h1 h2 h3), each with its own helper UUID
#   round3.sh run              install h1 and run it, swap in h2 and run it, then swap in h3
#                              under a running h2 and execv the same path (daemon.upgrade)
#   round3.sh execv            only that last step, with fresh h2/h3 builds
#   LN_ID=…lnspike4 LN_NAME="LN Spike 4" round3.sh late
#                              a fresh id whose first run connects before it browses
#   LN_ID=…lnspike5 LN_NAME="LN Spike 5" round3.sh loose
#                              a loose program in the host's Contents/MacOS (today's midnad
#                              shape), run in place, then run again after the app is swapped
#   LN_ID=…lnspike6 round3.sh fixed
#                              a loose program at one fixed path outside any app: first run,
#                              a new build renamed over it and execv'd, then a third build fresh
set -uo pipefail
D="$(cd "$(dirname "$0")" && pwd)"
H="${LN_HOME:-$HOME/Library/Application Support/midna-ln-spike3}"
ID="${MIDNA_SIGN_IDENTITY:-Developer ID Application: Morgan Hunt (U2G2XV3688)}"
BID="${LN_ID:-com.mrgnhnt.midna.dev.lnspike3}" NAME="${LN_NAME:-LN Spike 3}"
SIGN=(/usr/bin/codesign --force --sign "$ID" --options runtime --timestamp --entitlements "$D/../../packaging/entitlements.plist")
HOST="$H/Apps/$NAME Host.app"
EXE="$HOST/Contents/Helpers/$NAME.app/Contents/MacOS/lnprobe"
L="$H/logs"

build_one() { # <tag> <version>
  local app="$H/build/$1/$NAME Host.app" helper
  helper="$app/Contents/Helpers/$NAME.app"
  rm -rf "$H/build/$1"; mkdir -p "$app/Contents/MacOS" "$helper/Contents/MacOS"
  /usr/bin/clang -O2 -mmacosx-version-min=12.0 -arch arm64 -DBUILD="\"$1\"" -o "$helper/Contents/MacOS/lnprobe" "$D/probe.c"
  /usr/bin/clang -O2 -mmacosx-version-min=12.0 -arch arm64 -DBUILD="\"$1-host\"" -o "$app/Contents/MacOS/lnhost" "$D/probe.c"
  plist() { # <id> <name> <exe> <version>
    cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$1</string>
  <key>CFBundleName</key><string>$2</string>
  <key>CFBundleExecutable</key><string>$3</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$4</string>
  <key>CFBundleVersion</key><string>$4</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSBackgroundOnly</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Spike: midnad's Local Network identity test (T3309). Safe to allow.</string>
  <key>NSBonjourServices</key><array><string>_midna-dev._tcp</string></array>
</dict>
</plist>
PLIST
  }
  plist "$BID" "$NAME" lnprobe "$2" > "$helper/Contents/Info.plist"
  plist "$BID.host" "$NAME Host" lnhost "$2" > "$app/Contents/Info.plist"
  /usr/bin/clang -O2 -mmacosx-version-min=12.0 -arch arm64 -DBUILD="\"$1-loose\"" -o "$app/Contents/MacOS/lnloose" "$D/probe.c"
  "${SIGN[@]}" -i "$BID.loose" "$app/Contents/MacOS/lnloose" 2>/dev/null
  "${SIGN[@]}" "$helper" 2>/dev/null && "${SIGN[@]}" "$app" 2>/dev/null
  /usr/bin/codesign --verify --deep --strict "$app"
  echo "$1: $(dwarfdump --uuid "$helper/Contents/MacOS/lnprobe" | awk '{print $2}')"
}

install() { # <tag>: swap the whole host app in place, as an update does
  mkdir -p "$H/Apps"
  rm -rf "$HOST.new" "$HOST.old"
  /usr/bin/ditto "$H/build/$1/$NAME Host.app" "$HOST.new"
  [ -e "$HOST" ] && mv "$HOST" "$HOST.old"
  mv "$HOST.new" "$HOST"
  rm -rf "$HOST.old"
}

verdicts() { # <since> <phase>
  sleep 2
  /usr/bin/log show --start "$1" --style compact --info --predicate \
    '(process == "nehelper" AND (eventMessage CONTAINS "prompting" OR eventMessage CONTAINS "responded")) OR (process == "mDNSResponder" AND eventMessage CONTAINS "Local network")' \
    2>/dev/null | grep -v '^Timestamp' | cut -c1-220 > "$L/$2.verdicts"
  cat "$L/$2.log"; echo "--- macOS verdicts during $2:"; cat "$L/$2.verdicts"
  echo "--- rules:"; python3 -I "$D/rules.py" "$BID"
}

job() { # <phase> <results> [args...]: run the installed helper as a LaunchAgent
  local phase=$1 n=$2 label="$BID.$1" plist="$H/agents/$BID.$1.plist" log="$L/$1.log" a i; shift 2
  : > "$log"; mkdir -p "$H/agents"
  { printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
    printf '<plist version="1.0"><dict><key>Label</key><string>%s</string><key>ProgramArguments</key><array>\n' "$label"
    for a in "$EXE" "$log" "$@"; do printf '<string>%s</string>\n' "$a"; done
    printf '</array><key>RunAtLoad</key><true/><key>KeepAlive</key><false/></dict></plist>\n'; } > "$plist"
  launchctl bootout "gui/$UID/$label" 2>/dev/null
  launchctl bootstrap "gui/$UID" "$plist" || return 1
  JOB_LOG=$log
  if [ "$n" = 0 ]; then return 0; fi
  for ((i = 0; i < 1000; i++)); do [ "$(grep -c RESULT "$log")" -ge "$n" ] && break; sleep 1; done
  launchctl bootout "gui/$UID/$label" 2>/dev/null
}

execv_phase() { # <phase> <since>: a running build waits, h3 goes in under it, then it execv's
  job "$1" 0 --exec "$EXE" --delay 15
  for ((i = 0; i < 1000; i++)); do grep -q "waiting" "$JOB_LOG" && break; sleep 1; done
  install h3
  for ((i = 0; i < 1000; i++)); do [ "$(grep -c RESULT "$JOB_LOG")" -ge 2 ] && break; sleep 1; done
  launchctl bootout "gui/$UID/$BID.$1" 2>/dev/null
  verdicts "$2" "$1"
}

case "${1:-}" in
  build) build_one h1 3.0.1; build_one h2 3.0.2; build_one h3 3.0.3 ;;
  run)
    mkdir -p "$L"
    echo "=== r3-first: install h1 at the fixed path and run it"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    install h1; job r3-first 1; verdicts "$s" r3-first
    echo; echo "=== r3-update: replace the app with h2 (same path, new UUID) and run it"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    install h2; job r3-update 1; verdicts "$s" r3-update
    echo; echo "=== r3-execv: h2 running; replace the app with h3, then execv the same path"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    execv_phase r3-execv "$s"
    echo; echo "=== r3-relaunch: launchd starts h3 fresh (crash restart / login after the upgrade)"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    job r3-relaunch 1; verdicts "$s" r3-relaunch ;;
  loose)
    mkdir -p "$L"; build_one h1 5.0.1; build_one h2 5.0.2; install h1
    EXE="$HOST/Contents/MacOS/lnloose"
    echo "=== r5-first: loose program at a fixed path inside the app"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    job r5-first 1; verdicts "$s" r5-first
    echo; echo "=== r5-update: app swapped for build 2, loose program run again"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    install h2; job r5-update 1; verdicts "$s" r5-update ;;
  fixed)
    mkdir -p "$L" "$H/bin"; EXE="$H/bin/lnfixed"
    for t in f1 f2 f3; do
      mkdir -p "$H/build/$t"
      /usr/bin/clang -O2 -mmacosx-version-min=12.0 -arch arm64 -DBUILD="\"$t\"" -o "$H/build/$t/lnfixed" "$D/probe.c"
      "${SIGN[@]}" -i "$BID.fixed" "$H/build/$t/lnfixed" 2>/dev/null
      echo "$t: $(dwarfdump --uuid "$H/build/$t/lnfixed" | awk '{print $2}')"
    done
    put() { cp "$H/build/$1/lnfixed" "$EXE.new" && mv -f "$EXE.new" "$EXE"; } # rename over, like install-self would
    put f1
    echo "=== r6-first: loose program at a fixed path outside any app"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    job r6-first 1; verdicts "$s" r6-first
    echo; echo "=== r6-execv: f1 running; f2 renamed over it, then execv the same path"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    job r6-execv 0 --exec "$EXE" --delay 15
    for ((i = 0; i < 1000; i++)); do grep -q "waiting" "$JOB_LOG" && break; sleep 1; done
    put f2
    for ((i = 0; i < 1000; i++)); do [ "$(grep -c RESULT "$JOB_LOG")" -ge 2 ] && break; sleep 1; done
    launchctl bootout "gui/$UID/$BID.r6-execv" 2>/dev/null; verdicts "$s" r6-execv
    echo; echo "=== r6-relaunch: f3 renamed over it, fresh start"; s="$(date '+%Y-%m-%d %H:%M:%S')"
    put f3; job r6-relaunch 1; verdicts "$s" r6-relaunch ;;
  late)
    mkdir -p "$L"; build_one h1 4.0.1; s="$(date '+%Y-%m-%d %H:%M:%S')"; install h1
    echo "=== r4-late: first run connects first, browses once that is allowed"
    job r4-late 1 --late 1; verdicts "$s" r4-late ;;
  execv)
    mkdir -p "$L"; build_one h2 3.0.4; build_one h3 3.0.5; install h2
    echo "=== r3-execv2: h2 running; replace the app with h3, then execv the same path"
    execv_phase r3-execv2 "$(date '+%Y-%m-%d %H:%M:%S')" ;;
  *) sed -n '2,8p' "$0"; exit 2 ;;
esac
