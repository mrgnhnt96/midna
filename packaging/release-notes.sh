#!/bin/bash
# Print a version's release notes: its section of CHANGELOG.md, or the Unreleased section when
# the version has none yet, or a link to the changelog when that's empty too.
#   packaging/release-notes.sh 0.2.0
# release.yml, package-windows.yml and package-linux.yml use it, so the release page and each
# platform's update feed say the same.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="${1:?usage: release-notes.sh VERSION}"
section() {
  awk -v v="$1" '
    /^## / { if (found) exit; found = ($2 == v || $2 == "[" v "]"); next }
    found' CHANGELOG.md
}
notes="$(section "$VERSION")"
[ -n "$notes" ] || notes="$(section Unreleased)"
[ -n "$notes" ] || notes="See the [changelog](https://midna.mrgnhnt.com/changelog/)."
printf '%s\n' "$notes"
