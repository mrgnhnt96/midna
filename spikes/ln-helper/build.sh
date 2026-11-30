#!/bin/bash
# Build every probe for the Local Network identity spike into $LN_HOME (see README.md).
# Each build compiles probe.c with its own BUILD tag, so each has its own Mach-O UUID, like
# a new midnad release.
set -euo pipefail
D="$(cd "$(dirname "$0")" && pwd)"
H="${LN_HOME:-$HOME/Library/Application Support/midna-ln-spike}"
ID="${MIDNA_SIGN_IDENTITY:-Developer ID Application: Morgan Hunt (U2G2XV3688)}"
BID="${LN_ID:-com.mrgnhnt.midna.dev.lnspike2}"; NAME="${LN_NAME:-LN Spike 2}"
SIGN=(/usr/bin/codesign --force --sign "$ID" --options runtime --timestamp --entitlements "$D/../../packaging/entitlements.plist")
OUT="$H/build"; rm -rf "$OUT" "$H/bin" "$H/loose" "$H/LN Spike Host.app"; mkdir -p "$OUT"

probe() { # <tag> <out>
  /usr/bin/clang -O2 -mmacosx-version-min=12.0 -arch arm64 -DBUILD="\"$1\"" -o "$2" "$D/probe.c"
}

helper() { # <tag> <version> <dir>: <dir>/LN Spike.app
  local app="$3/LN Spike.app"
  mkdir -p "$app/Contents/MacOS"
  probe "$1" "$app/Contents/MacOS/lnprobe"
  cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$BID</string>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleExecutable</key><string>lnprobe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$2</string>
  <key>CFBundleVersion</key><string>$2</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSBackgroundOnly</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Spike: midnad's Local Network identity test (T3309). Safe to allow.</string>
  <key>NSBonjourServices</key><array><string>_midna-dev._tcp</string></array>
</dict>
</plist>
PLIST
  "${SIGN[@]}" "$app"
}

# Helper builds outside any app, at versioned paths like MIDNA_HOME/bin/<version>/.
helper hv1 1.0.1 "$H/bin/v1"
helper hv2 1.0.2 "$H/bin/v2"
helper hv3 1.0.3 "$H/bin/v3"

# Loose builds (today's midnad shape): L1 installed at a fixed path, L2 staged to replace it.
mkdir -p "$H/loose" "$OUT/l2"
probe lv1 "$H/loose/lnprobe";  "${SIGN[@]}" -i "$BID.loose" "$H/loose/lnprobe"
probe lv2 "$OUT/l2/lnprobe";   "${SIGN[@]}" -i "$BID.loose" "$OUT/l2/lnprobe"

# Host app: helper build hv4 nested in Contents/Helpers, a LaunchAgent registered with
# SMAppService whose BundleProgram points into the nested helper.
HOST="$H/LN Spike Host.app"
mkdir -p "$HOST/Contents/MacOS" "$HOST/Contents/Helpers" "$HOST/Contents/Library/LaunchAgents"
/usr/bin/xcrun --sdk macosx swiftc -O -target arm64-apple-macos13.0 -o "$HOST/Contents/MacOS/lnhost" "$D/host.swift"
helper hv4 1.0.4 "$HOST/Contents/Helpers"
cat > "$HOST/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$BID.host</string>
  <key>CFBundleName</key><string>$NAME Host</string>
  <key>CFBundleExecutable</key><string>lnhost</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1.0</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSBackgroundOnly</key><true/>
</dict>
</plist>
PLIST
cat > "$HOST/Contents/Library/LaunchAgents/$BID.smapp.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$BID.smapp</string>
  <key>BundleProgram</key><string>Contents/Helpers/LN Spike.app/Contents/MacOS/lnprobe</string>
  <key>ProgramArguments</key>
  <array><string>lnprobe</string><string>$H/logs/smapp.log</string></array>
  <key>AssociatedBundleIdentifiers</key><array><string>$BID.host</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><false/>
</dict>
</plist>
PLIST
"${SIGN[@]}" "$HOST"
/usr/bin/codesign --verify --deep --strict "$HOST"
for f in "$H"/bin/*/"LN Spike.app/Contents/MacOS/lnprobe" "$H/loose/lnprobe" "$OUT/l2/lnprobe" "$HOST/Contents/Helpers/LN Spike.app/Contents/MacOS/lnprobe"; do
  printf '%s  %s\n' "$(dwarfdump --uuid "$f" | awk '{print $2}')" "${f#"$H"/}"
done
