#!/bin/bash
# Run spike phases as LaunchAgents (so each probe is its own responsible process, like
# midnad under launchd, not a child of the terminal). See README.md.
#   run.sh <phase>...   phases: helper-v1 helper-v2 exec-v3 smapp loose-1 loose-2 loose-3 | all
# After each phase it prints what macOS logged: prompts (nehelper), answers, Bonjour verdicts
# (mDNSResponder) and the Local Network rules for the spike identifier.
set -uo pipefail
D="$(cd "$(dirname "$0")" && pwd)"
H="${LN_HOME:-$HOME/Library/Application Support/midna-ln-spike}"
BID="${LN_ID:-com.mrgnhnt.midna.dev.lnspike2}"
L="$H/logs"; mkdir -p "$L" "$H/agents"
APP() { echo "$H/bin/$1/LN Spike.app/Contents/MacOS/lnprobe"; }

wait_results() { # <log> <count>
  local i
  for ((i = 0; i < 1000; i++)); do
    [ "$(grep -c RESULT "$1" 2>/dev/null || true)" -ge "$2" ] && return 0
    sleep 1
  done
  echo "timed out waiting for $1"; return 1
}

job() { # <phase> <results> <program> [args...]
  local phase=$1 n=$2; shift 2
  local label="$BID.$phase" plist="$H/agents/$BID.$phase.plist" log="$L/$phase.log" a
  : > "$log"
  { cat <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array>
P
    for a in "$1" "$log" "${@:2}"; do printf '    <string>%s</string>\n' "$a"; done
    cat <<P
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><false/>
</dict></plist>
P
  } > "$plist"
  launchctl bootout "gui/$UID/$label" 2>/dev/null
  launchctl bootstrap "gui/$UID" "$plist" || { echo "bootstrap failed"; return 1; }
  wait_results "$log" "$n"
  launchctl bootout "gui/$UID/$label" 2>/dev/null
}

phase() {
  local p=$1
  echo "=== $p $(date '+%H:%M:%S')"
  python3 -I "$D/rules.py" "$BID" > "$L/$p.rules-before"
  local since; since="$(date '+%Y-%m-%d %H:%M:%S')"
  case $p in
    helper-v1) job $p 1 "$(APP v1)" ;;
    helper-v2) job $p 1 "$(APP v2)" ;;
    exec-v3)   job $p 2 "$(APP v2)" --exec "$(APP v3)" ;;
    loose-1)   job $p 1 "$H/loose/lnprobe" ;;
    loose-3)   job $p 1 "$H/build/l2/lnprobe" ;;
    loose-2)   cp "$H/build/l2/lnprobe" "$H/loose/.lnprobe.new" && mv "$H/loose/.lnprobe.new" "$H/loose/lnprobe"
               job $p 1 "$H/loose/lnprobe" ;;
    smapp)     : > "$L/smapp.log"
               "$H/LN Spike Host.app/Contents/MacOS/lnhost" register "$BID.smapp.plist" | tee "$L/smapp.register"
               launchctl print "gui/$UID/$BID.smapp" 2>&1 | grep -E "program|state|path" | head -5 | tee -a "$L/smapp.register"
               wait_results "$L/smapp.log" 1
               "$H/LN Spike Host.app/Contents/MacOS/lnhost" unregister "$BID.smapp.plist" | tee -a "$L/smapp.register" ;;
    *) echo "unknown phase $p"; return 2 ;;
  esac
  python3 -I "$D/rules.py" "$BID" > "$L/$p.rules-after"
  sleep 2
  /usr/bin/log show --start "$since" --style compact --info --predicate \
    '(process == "nehelper" AND (eventMessage CONTAINS "prompting" OR eventMessage CONTAINS "responded")) OR (process == "mDNSResponder" AND eventMessage CONTAINS "Local network") OR (process == "kernel" AND eventMessage CONTAINS "lnprobe" AND eventMessage CONTAINS[c] "local")' \
    2>/dev/null | grep -v '^Timestamp' | cut -c1-220 > "$L/$p.verdicts"
  cat "$L/$p.log"
  echo "--- macOS verdicts during $p:"; cat "$L/$p.verdicts"
  echo "--- rules after $p:"; cat "$L/$p.rules-after"
}

[ "${1:-}" = all ] && set -- helper-v1 helper-v2 exec-v3 smapp loose-1 loose-2 loose-3
for p in "$@"; do phase "$p"; done
