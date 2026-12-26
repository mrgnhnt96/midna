#!/bin/bash
# Package a built Midna as an update: the archive plus a signed feed entry.
#   packaging/make-update.sh --app dist/0.1.1/Midna.app --url-base https://midna.dev/updates/files \
#       [--channel stable] [--notes "…"] [--out dist/updates] [--key ~/.config/midna-dev/update-ed25519.key]
#       [--arch universal|aarch64|x86_64] [--min-macos 12.0]
#   packaging/make-update.sh --windows dist/0.1.1-windows/Midna --url-base … [--min-windows 10.0.17763] …
#   packaging/make-update.sh --linux release/Midna-0.1.1-x86_64.AppImage --url-base … [--min-glibc 2.35] …
# macOS: writes <out>/Midna-<version>.app.tar.gz and <out>/<channel>.json (signed with
# midna-update-v1). Windows (--windows, the folder packaging/build-windows.sh makes): writes
# <out>/Midna-<version>-windows-<arch>.zip and <out>/windows-<channel>.json (midna-update-v2,
# arch x86_64 unless --arch says otherwise). Linux (--linux, the AppImage packaging/package-linux.sh
# makes, which is the archive as it is): copies it to <out> and writes <out>/linux-<channel>.json
# (v2 too). Upload the archive to <url-base>/ and the JSON to the feed URL (updates.feed_url,
# {channel} -> channel, windows-<channel> on Windows, linux-<channel> on Linux).
# MIDNA_RELEASE_TOOL: a prebuilt packaging/release-tool binary to use instead of building it
# (CI builds it once and hands it to the job that packs the notarized app).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="" WIN="" LINUX="" URL_BASE="" CHANNEL=stable NOTES="" OUT="$ROOT/dist/updates" KEY="${MIDNA_UPDATE_KEY:-$HOME/.config/midna-dev/update-ed25519.key}"
ARCH="" MIN=12.0 MIN_WINDOWS=10.0.17763 MIN_GLIBC=2.35
while [ $# -gt 0 ]; do
  case "$1" in
    --app) APP="$2"; shift 2 ;;
    --windows) WIN="$2"; shift 2 ;;
    --linux) LINUX="$2"; shift 2 ;;
    --url-base) URL_BASE="${2%/}"; shift 2 ;;
    --channel) CHANNEL="$2"; shift 2 ;;
    --notes) NOTES="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --key) KEY="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    --min-macos) MIN="$2"; shift 2 ;;
    --min-windows) MIN_WINDOWS="$2"; shift 2 ;;
    --min-glibc) MIN_GLIBC="$2"; shift 2 ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) echo "make-update.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
usage="usage: make-update.sh --app PATH/Midna.app --url-base URL, or --windows PATH/Midna or --linux FILE.AppImage in place of --app"
[ "$(printf '%s\n' "$APP" "$WIN" "$LINUX" | grep -c .)" -le 1 ] || { echo "make-update.sh: only one of --app, --windows and --linux" >&2; exit 2; }
[ -n "$URL_BASE" ] || { echo "$usage" >&2; exit 2; }
if [ -n "$WIN" ]; then
  # It asks the build's midnad.exe for the version and zips with Windows' own tar.
  case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) ;; *) echo "make-update.sh: --windows runs on Windows, from Git Bash" >&2; exit 2 ;; esac
  [ -f "$WIN/midna-bundle.txt" ] && [ -f "$WIN/midnad.exe" ] ||
    { echo "make-update.sh: $WIN isn't a Midna for Windows folder (no midna-bundle.txt and midnad.exe; packaging/build-windows.sh makes one)" >&2; exit 2; }
elif [ -n "$LINUX" ]; then
  # It runs the AppImage to read the version inside.
  [ "$(uname -s)" = Linux ] || { echo "make-update.sh: --linux runs on Linux" >&2; exit 2; }
  [ -x "$LINUX" ] || { echo "make-update.sh: no AppImage at $LINUX (packaging/package-linux.sh makes one)" >&2; exit 2; }
else
  [ -d "$APP" ] || { echo "$usage" >&2; exit 2; }
fi
[ -f "$KEY" ] || { echo "no signing key at $KEY (packaging/gen-update-key.sh makes a dev one)" >&2; exit 1; }
if [ -n "${MIDNA_RELEASE_TOOL:-}" ]; then
  TOOL="$MIDNA_RELEASE_TOOL"
else
  TOOL="$ROOT/packaging/release-tool/target/release/midna-release"
  cargo build --release -q --manifest-path "$ROOT/packaging/release-tool/Cargo.toml" --target-dir "$ROOT/packaging/release-tool/target"
fi
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"   # tar runs from the app's folder, so a relative --out would miss

if [ -n "$WIN" ]; then
  ARCH="${ARCH:-x86_64}"
  # The folder has no version file (the marker is prose), so midnad says it.
  VERSION="$("$WIN/midnad.exe" --version | awk '{print $2}' | tr -d '\r')"
  [ -n "$VERSION" ] || { echo "make-update.sh: $WIN/midnad.exe --version printed no version" >&2; exit 1; }
  ARCHIVE="$OUT/Midna-$VERSION-windows-$ARCH.zip"
  FEED="$OUT/windows-$CHANNEL.json"
  rm -f "$ARCHIVE"
  # The folder sits at the top of the zip, as Midna.app does in the macOS archive. Windows'
  # own tar (bsdtar, in every Windows 10 since 1803) writes zips; Git Bash's GNU tar doesn't.
  ( cd "$(dirname "$WIN")" && "$SYSTEMROOT/System32/tar.exe" -a -c -f "$(cygpath -w "$ARCHIVE")" "$(basename "$WIN")" )
  "$TOOL" feed "$KEY" "$ARCHIVE" --version "$VERSION" --url "$URL_BASE/$(basename "$ARCHIVE")" \
    --notes "$NOTES" --os windows --min-windows "$MIN_WINDOWS" --arch "$ARCH" > "$FEED"
elif [ -n "$LINUX" ]; then
  ARCH="${ARCH:-x86_64}"
  LINUX="$(realpath "$LINUX")"
  # Read the way the updater does (crates/midna-app/src/update_linux.rs), which refuses an
  # AppImage whose version isn't the feed's.
  scratch="$(mktemp -d)"
  ( cd "$scratch" && "$LINUX" --appimage-extract usr/lib/midna/midna-bundle.txt >/dev/null )
  VERSION="$(awk 'NR == 1 && $3 == "appimage." { print $2 }' "$scratch/squashfs-root/usr/lib/midna/midna-bundle.txt")"
  rm -rf "$scratch"
  [ -n "$VERSION" ] || { echo "make-update.sh: $LINUX doesn't say its version" >&2; exit 1; }
  ARCHIVE="$OUT/$(basename "$LINUX")"
  FEED="$OUT/linux-$CHANNEL.json"
  [ "$LINUX" -ef "$ARCHIVE" ] || cp "$LINUX" "$ARCHIVE"
  "$TOOL" feed "$KEY" "$ARCHIVE" --version "$VERSION" --url "$URL_BASE/$(basename "$ARCHIVE")" \
    --notes "$NOTES" --os linux --min-glibc "$MIN_GLIBC" --arch "$ARCH" > "$FEED"
else
  ARCH="${ARCH:-$(uname -m | sed 's/arm64/aarch64/')}"
  /usr/bin/codesign --verify --deep --strict "$APP"
  VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")"
  ARCHIVE="$OUT/Midna-$VERSION.app.tar.gz"
  FEED="$OUT/$CHANNEL.json"
  # COPYFILE_DISABLE: no AppleDouble ._ files (they'd break the code signature check).
  ( cd "$(dirname "$APP")" && COPYFILE_DISABLE=1 tar -czf "$ARCHIVE" "$(basename "$APP")" )
  "$TOOL" feed "$KEY" "$ARCHIVE" --version "$VERSION" --url "$URL_BASE/$(basename "$ARCHIVE")" \
    --notes "$NOTES" --min-macos "$MIN" --arch "$ARCH" > "$FEED"
fi
"$TOOL" verify "$FEED" "$("$TOOL" pubkey "$KEY")" "$ARCHIVE" >/dev/null
echo "wrote $ARCHIVE"
echo "wrote $FEED:"
cat "$FEED"
