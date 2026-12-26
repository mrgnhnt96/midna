#!/bin/bash
# Build release binaries for Linux and collect what a Midna package holds: a folder with
# midna-app, midnad and midna, the fonts' licenses, and lib/, the few libraries a desktop may not
# have, which only the AppImage takes along. packaging/package-linux.sh makes the .deb and the
# AppImage of it.
#
#   packaging/build-linux.sh [options]
#     --version V         version for every binary (default: workspace Cargo version)
#     --out DIR           output directory (default: dist/<version>-linux); the build is DIR/Midna
#     --no-build          reuse the binaries from the last build (same --target-dir)
#     --target-dir DIR    cargo target dir (default: target/package, kept apart from dev builds)
#
# The binaries run on systems with this one's glibc or a newer one, so a release is built on
# Ubuntu 22.04 (glibc 2.35; package-linux.yml uses its container). check-linux-runtime.sh fails a
# build that needs more than MIDNA_MAX_GLIBC (default 2.35).
#
# Env: MIDNA_UPDATE_PUBKEY, the update key to compile in (one base64 ed25519 public key;
# package-linux.yml passes the repository variable of that name). The app takes only updates
# signed with it, and midnad takes only an app signed with it for the owner's.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="" OUT="" BUILD=1 TARGET_DIR="$ROOT/target/package"
while [ $# -gt 0 ]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --no-build) BUILD=0; shift ;;
    --target-dir) TARGET_DIR="$2"; shift 2 ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "build-linux.sh: unknown option $1" >&2; exit 2 ;;
  esac
done

[ "$(uname -sm)" = "Linux x86_64" ] || { echo "build-linux.sh: run it on x86_64 Linux" >&2; exit 2; }
if [ -z "$VERSION" ]; then
  VERSION="$(awk '/^\[workspace.package\]/{p=1} p && /^version *=/{gsub(/[" ]/,"",$0); sub(/version=/,""); print; exit}' Cargo.toml)"
fi
OUT="${OUT:-$ROOT/dist/$VERSION-linux}"
case "$OUT" in /*) ;; *) OUT="$ROOT/$OUT" ;; esac
DEST="$OUT/Midna"
# shellcheck disable=SC1091
. "$ROOT/env.sh"

# ---------------------------------------------------------------- build
BIN="$TARGET_DIR/release"
if [ "$BUILD" = 1 ]; then
  echo "==> cargo build --release (midna $VERSION, target $TARGET_DIR)"
  case "${MIDNA_UPDATE_PUBKEY:-}" in
    "") unset MIDNA_UPDATE_PUBKEY
        echo "build-linux.sh: no update key (MIDNA_UPDATE_PUBKEY): this build never updates itself, and its midnad refuses the app what only the owner may do" >&2 ;;
    # The app would take a list, but midnad (crates/midnad/src/peer_linux.rs) reads one key.
    *[,\ ]*) echo "build-linux.sh: MIDNA_UPDATE_PUBKEY must be one key" >&2; exit 2 ;;
    *) export MIDNA_UPDATE_PUBKEY ;;
  esac
  # An rpath, not LD_LIBRARY_PATH: that one would reach every program Midna starts. The old kind
  # (--disable-new-dtags) also covers what the bundled libraries need themselves. A package with
  # no lib/ beside the app uses the system's. RUSTFLAGS would replace these.
  unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
  # shellcheck disable=SC2016
  MIDNA_BUILD_VERSION="$VERSION" CARGO_TARGET_DIR="$TARGET_DIR" CARGO_BUILD_BUILD_DIR="$TARGET_DIR" \
    cargo build --locked --config 'target.x86_64-unknown-linux-gnu.rustflags=["-C", "link-arg=-Wl,-rpath,$ORIGIN/lib", "-C", "link-arg=-Wl,--disable-new-dtags"]' \
      --release -p midna-app -p midnad -p midna-cli --bin midna-app --bin midnad --bin midna
fi
for b in midna-app midnad midna; do [ -x "$BIN/$b" ] || { echo "missing $BIN/$b" >&2; exit 1; }; done

# ---------------------------------------------------------------- collect
echo "==> collecting $DEST"
rm -rf "$DEST"
mkdir -p "$DEST/Fonts" "$DEST/lib"
cp "$BIN/midna-app" "$BIN/midnad" "$BIN/midna" "$DEST/"
# The fonts are compiled into midna-app (include_bytes!); their licenses travel with it.
cp crates/midna-app/assets/fonts/OFL-*.txt "$DEST/Fonts/"
# This system's own copies, so they need no newer glibc than the binaries do.
while read -r lib path; do
  cp -L "$path" "$DEST/lib/$lib"
  package="$(dpkg -S "$(realpath "$path")" | cut -d: -f1)"
  cp "/usr/share/doc/$package/copyright" "$DEST/lib/$package-copyright.txt"
done < <(ldd "$BIN/midna-app" | awk 'NR == FNR { want[$1]; next } ($1 in want) && $2 == "=>" { print $1, $3 }' <(packaging/check-linux-runtime.sh --bundled) -)
packaging/check-linux-runtime.sh "$DEST"
echo "==> built $DEST"
