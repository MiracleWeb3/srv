#!/bin/sh
set -eu

# Mirrors all assets from the latest GitHub Release (CLI, Desktop binaries,
# .exe/.deb/.dmg installers, icons, checksums, install scripts) to the HTTPS mirror.
host="${1:-root@95.133.236.222}"
tag="${2:-}"
key="${SRV_DEPLOY_KEY:-/home/definitive/.config/layer7/layer7_srv}"
ssh_opts="-i $key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

if [ -n "$tag" ]; then
    gh release download "$tag" --dir "$stage"
else
    gh release download --dir "$stage"
fi

ssh $ssh_opts "$host" 'mkdir -p /var/www/srv-release'
scp $ssh_opts "$stage"/* "$host:/var/www/srv-release/"
ssh $ssh_opts "$host" 'chmod 644 /var/www/srv-release/* && chmod 755 /var/www/srv-release/srv-linux-* /var/www/srv-release/srv-darwin-* /var/www/srv-release/srv-desktop-linux-* /var/www/srv-release/srv-desktop-darwin-* 2>/dev/null || true'
printf 'Опубликовано на %s:/var/www/srv-release\n' "$host"
