#!/bin/sh
# As the reference image's docker-entrypoint.sh: run directly when started as non-root
# (Kubernetes securityContext, rootless Podman); as root, optionally remap the user to
# PUID/PGID, own the data directory, then drop privileges.
set -e

DATA_DIR="${ACCORDANCE_DATA_PATH:-${SHARKORD_DATA_PATH:-/home/bun/.config/accordance}}"
# uploaded files, when they live on their own volume
STORAGE_DIR="${ACCORDANCE_STORAGE_PATH:-$DATA_DIR}"

if [ "$(id -u)" -ne 0 ]; then
  mkdir -p "$DATA_DIR" "$STORAGE_DIR"
  exec /usr/local/bin/accordance-server "$@"
fi

if [ -n "$PUID" ] && [ -n "$PGID" ]; then
  echo "Setting accordance user to UID=$PUID GID=$PGID"

  if [ "$(getent group accordance | cut -d: -f3)" != "$PGID" ]; then
    groupmod -o -g "$PGID" accordance
  fi

  if [ "$(id -u accordance)" != "$PUID" ]; then
    usermod -o -u "$PUID" accordance
  fi
fi

mkdir -p "$DATA_DIR" "$STORAGE_DIR"
chown -R accordance:accordance /home/bun "$DATA_DIR" "$STORAGE_DIR"

exec setpriv --reuid=accordance --regid=accordance --init-groups \
  /usr/local/bin/accordance-server "$@"
