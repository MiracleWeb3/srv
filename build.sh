#!/bin/sh
set -eu
cd "$(dirname "$0")"
dest="${1:-$HOME/.local/bin/srv}"
mkdir -p "$(dirname "$dest")"
tmp=$(mktemp "$dest.XXXXXX")
trap 'rm -f "$tmp"' EXIT
CGO_ENABLED=0 go build -mod=readonly -trimpath -ldflags="-s -w" -o "$tmp" ./cmd/srv
chmod 755 "$tmp"
mv -f "$tmp" "$dest"
