#!/bin/bash
# Check that a Linux build (packaging/build-linux.sh) starts on the systems a release promises:
# fails when a program or library in it needs a newer glibc than MIDNA_MAX_GLIBC (default 2.35,
# Ubuntu 22.04's), or a library that's neither bundled nor expected of every desktop.
#
#   packaging/check-linux-runtime.sh DIR
#   packaging/check-linux-runtime.sh --bundled    list the libraries a build bundles
#
# A library new to the lists below goes in BUNDLED, or in SYSTEM when the AppImage project says
# every desktop has it (https://github.com/AppImageCommunity/pkg2appimage/blob/master/excludelist).
# Either way the .deb has to depend on it (packaging/linux/control).
set -euo pipefail

GLIBC="ld-linux-x86-64.so.2 libc.so.6 libm.so.6 libdl.so.2 libpthread.so.0 librt.so.1 libutil.so.1 libgcc_s.so.1"
SYSTEM="libfontconfig.so.1 libfreetype.so.6 libxcb.so.1 libX11.so.6 libX11-xcb.so.1 libwayland-client.so.0"
BUNDLED="libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1"
if [ "${1:-}" = --bundled ]; then
  tr ' ' '\n' <<< "$BUNDLED"
  exit 0
fi

DIR="${1:-}" MAX="${MIDNA_MAX_GLIBC:-2.35}"
[ -n "$DIR" ] && [ -f "$DIR/midna-app" ] || { echo "usage: check-linux-runtime.sh DIR (what packaging/build-linux.sh makes)" >&2; exit 2; }

bad=0 newest=0
shopt -s nullglob
for f in "$DIR"/midna-app "$DIR"/midnad "$DIR"/midna "$DIR"/lib/*.so*; do
  name="${f#"$DIR"/}"
  allowed=" $GLIBC "
  # midnad and midna also run in MIDNA_HOME/bin, away from lib/ and from any desktop.
  case "$name" in midnad|midna) ;; *) allowed+="$SYSTEM $BUNDLED " ;; esac
  needed="$(objdump -p "$f" | awk '$1 == "NEEDED" { print $2 }')"
  [ -n "$needed" ] || { echo "check-linux-runtime.sh: $name lists no libraries" >&2; exit 1; }
  for lib in $needed; do
    case "$allowed" in *" $lib "*) ;; *) echo "check-linux-runtime.sh: $name needs $lib, which nothing provides" >&2; bad=1; continue ;; esac
    case " $BUNDLED " in *" $lib "*) [ -f "$DIR/lib/$lib" ] || { echo "check-linux-runtime.sh: $name needs $lib, and lib/ doesn't have it" >&2; bad=1; } ;; esac
  done
  glibc="$(objdump -T "$f" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n 1)"
  echo "    $name: glibc $glibc; $(echo $needed)"
  newest="$(printf '%s\n%s\n' "$newest" "$glibc" | sort -V | tail -n 1)"
done
if [ "$(printf '%s\n%s\n' "$newest" "$MAX" | sort -V | tail -n 1)" != "$MAX" ]; then
  echo "check-linux-runtime.sh: needs glibc $newest, newer than $MAX; build it on an older system" >&2
  bad=1
fi
[ "$bad" = 0 ] || exit 1
echo "==> $DIR needs glibc $newest"
