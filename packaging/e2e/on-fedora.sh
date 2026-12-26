#!/bin/bash
# Run a command from this folder's checks on a clean, current Fedora: a container that boots
# systemd, as the user "tester", in the current folder.
#   packaging/e2e/on-fedora.sh packaging/e2e/install-check-linux.sh Midna-0.2.0-x86_64.AppImage 0.2.0
# Each run starts from a new container. The kernel is this machine's. Needs podman and sudo.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: on-fedora.sh COMMAND [ARG…]" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)

sudo podman build -q --build-arg "UID=$(id -u)" -t midna-fedora -f "$here/fedora.Containerfile" "$here" >/dev/null
box=$(sudo podman run -d --rm --systemd=always --privileged --device /dev/fuse -v "$PWD:$PWD" midna-fedora)
trap 'sudo podman stop -t 5 "$box" >/dev/null' EXIT
for _ in $(seq 60); do
  state=$(sudo podman exec "$box" systemctl is-system-running 2>/dev/null || true)
  case "$state" in running|degraded) break ;; esac
  sleep 0.5
done
sudo podman exec "$box" su - tester -c "cd $(printf %q "$PWD") && CI=1 $(printf '%q ' "$@")"
