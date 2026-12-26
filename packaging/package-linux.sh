#!/bin/bash
# Make Midna's two Linux packages from what packaging/build-linux.sh collected:
#
#   Midna-<version>-amd64.deb          installs into /usr/lib/midna; apt replaces and removes it
#   Midna-<version>-x86_64.AppImage    one file that runs anywhere and updates itself
#
#   packaging/package-linux.sh --from dist/<version>-linux/Midna --out DIR [options]
#     --version V     the version both packages say they are (default: midnad's own)
#     --key FILE      the update key to sign the app with (default: $MIDNA_UPDATE_KEY, else
#                     ~/.config/midna-dev/update-ed25519.key)
#
# The app is signed inside its own executable (docs/RELEASING.md, "Signing the Linux app"), which
# is how midnad knows it. Nothing may change midna-app after that, so it's the last thing done to
# it here, and both packages hold the same signed file.
#
# Both lay their files out alike, under usr/: lib/midna (the programs and midna-bundle.txt, whose
# first line tells the app which package it's in; crates/midna-app/src/nonmac/install_linux.rs),
# the desktop entry and the icon. Only the AppImage carries lib/midna/lib, the bundled libraries;
# the .deb depends on the system's.
#
# Needs dpkg-deb, mksquashfs (squashfs-tools) and curl, which fetches the AppImage runtime.
# MIDNA_RELEASE_TOOL: a prebuilt packaging/release-tool binary to use instead of building it.
set -euo pipefail
umask 022
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# The program at the front of an AppImage that mounts the rest and starts it: static, so it needs
# no libfuse. Pinned by its hash, since it ships inside Midna.
RUNTIME_URL=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

FROM="" OUT="" VERSION="" KEY="${MIDNA_UPDATE_KEY:-$HOME/.config/midna-dev/update-ed25519.key}"
while [ $# -gt 0 ]; do
  case "$1" in
    --from) FROM="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    --key) KEY="$2"; shift 2 ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "package-linux.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
{ [ -n "$FROM" ] && [ -n "$OUT" ]; } || { echo "usage: package-linux.sh --from DIR/Midna --out DIR" >&2; exit 2; }
for f in midna-app midnad midna lib Fonts; do
  [ -e "$FROM/$f" ] || { echo "package-linux.sh: $FROM has no $f (packaging/build-linux.sh makes one)" >&2; exit 2; }
done
[ -f "$KEY" ] || { echo "package-linux.sh: no signing key at $KEY (packaging/gen-update-key.sh makes a dev one)" >&2; exit 1; }
VERSION="${VERSION:-$("$FROM/midnad" --version | awk '{print $2}')}"
if [ -n "${MIDNA_RELEASE_TOOL:-}" ]; then
  TOOL="$MIDNA_RELEASE_TOOL"
else
  TOOL="$ROOT/packaging/release-tool/target/release/midna-release"
  cargo build --release -q --manifest-path "$ROOT/packaging/release-tool/Cargo.toml" --target-dir "$ROOT/packaging/release-tool/target"
fi
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# ---------------------------------------------------------------- sign
PUB="$("$TOOL" pubkey "$KEY")"
# midnad would take an app signed with any other key for an agent.
grep -qaF -- "$PUB" "$FROM/midnad" || { echo "package-linux.sh: $FROM/midnad wasn't built to accept this key ($PUB); set MIDNA_UPDATE_PUBKEY for packaging/build-linux.sh" >&2; exit 1; }
cp "$FROM/midna-app" "$WORK/midna-app"
"$TOOL" sign-app "$KEY" "$WORK/midna-app"
"$TOOL" verify-app "$WORK/midna-app" "$PUB"

# ---------------------------------------------------------------- what both packages hold
ID=com.mrgnhnt.midna
# files <root> <deb|appimage>
files() {
  local usr="$1/usr" kind="$2" f
  install -Dm755 "$WORK/midna-app" "$usr/lib/midna/midna-app"
  install -Dm755 "$FROM/midnad" "$usr/lib/midna/midnad"
  install -Dm755 "$FROM/midna" "$usr/lib/midna/midna"
  for f in "$FROM"/Fonts/*; do install -Dm644 "$f" "$usr/lib/midna/Fonts/$(basename "$f")"; done
  cat > "$usr/lib/midna/midna-bundle.txt" <<END
Midna $VERSION $kind. With this file next to it, midna-app runs as an installed Midna: it
installs midnad into its home and starts it when you sign in.
END
  install -Dm644 "$ROOT/packaging/linux/$ID.desktop" "$usr/share/applications/$ID.desktop"
  install -Dm644 "$ROOT/packaging/assets/Midna-256.png" "$usr/share/icons/hicolor/256x256/apps/$ID.png"
  install -Dm644 "$ROOT/packaging/assets/Midna.png" "$usr/share/icons/hicolor/512x512/apps/$ID.png"
  install -Dm644 "$ROOT/LICENSE" "$usr/share/doc/midna/copyright"
}

# ---------------------------------------------------------------- the .deb
DEB="$OUT/Midna-$VERSION-amd64.deb"
echo "==> $DEB"
root="$WORK/deb"
files "$root" deb
mkdir -p "$root/usr/bin" "$root/DEBIAN"
ln -s ../lib/midna/midna-app "$root/usr/bin/midna-app"
ln -s ../lib/midna/midna "$root/usr/bin/midna"
# 1.0.0~beta.2 sorts before 1.0.0, which 1.0.0-beta.2 wouldn't.
sed -e "s/@VERSION@/$(sed 's/-/~/' <<< "$VERSION")/" -e "s/@SIZE@/$(du -sk "$root/usr" | cut -f1)/" "$ROOT/packaging/linux/control" > "$root/DEBIAN/control"
( cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums )
install -m755 "$ROOT/packaging/linux/prerm" "$root/DEBIAN/prerm"
dpkg-deb --root-owner-group -Zxz --build "$root" "$DEB"

# ---------------------------------------------------------------- the AppImage
APPIMAGE="$OUT/Midna-$VERSION-x86_64.AppImage"
echo "==> $APPIMAGE"
root="$WORK/appimage"
files "$root" appimage
for f in "$FROM"/lib/*; do install -Dm644 "$f" "$root/usr/lib/midna/lib/$(basename "$f")"; done
# What an AppImage has at its top: the program, one desktop entry, and its icon.
ln -s usr/lib/midna/midna-app "$root/AppRun"
ln -s "usr/share/applications/$ID.desktop" "$root/$ID.desktop"
ln -s "usr/share/icons/hicolor/256x256/apps/$ID.png" "$root/$ID.png"
ln -s "$ID.png" "$root/.DirIcon"
curl -fsSL --retry 5 --retry-all-errors "$RUNTIME_URL" -o "$WORK/runtime"
echo "$RUNTIME_SHA256  $WORK/runtime" | sha256sum -c - >/dev/null || { echo "package-linux.sh: the AppImage runtime isn't the one expected" >&2; exit 1; }
mksquashfs "$root" "$WORK/app.squashfs" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$WORK/runtime" "$WORK/app.squashfs" > "$APPIMAGE"
chmod 755 "$APPIMAGE"
ls -l "$DEB" "$APPIMAGE"
