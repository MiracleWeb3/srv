#!/bin/sh
set -eu

src=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
host=${1:-root@95.133.236.222}
key=${SRV_DEPLOY_KEY:-/home/definitive/.config/layer7/layer7_srv}
ssh_opts="-i $key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"

"$src/scripts/build-release.sh" "$src/dist"
ssh $ssh_opts "$host" 'mkdir -p /var/www/srv-release'
scp $ssh_opts "$src/dist"/srv-* "$src/dist/SHA256SUMS" "$src/install.sh" "$src/install.ps1" "$host:/var/www/srv-release/"
ssh $ssh_opts "$host" 'chmod 755 /var/www/srv-release/srv-* && chmod 644 /var/www/srv-release/SHA256SUMS /var/www/srv-release/install.sh /var/www/srv-release/install.ps1'
printf 'Опубликовано на %s:/var/www/srv-release\n' "$host"
