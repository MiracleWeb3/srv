#!/bin/sh
set -eu

src=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
output=$src/dist
if [ "$#" -gt 0 ]; then
    output=$1
fi
mkdir -p "$output"
output=$(CDPATH='' cd "$output" && pwd)
staging=$(mktemp -d "$output/.build.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT
trap 'exit 1' HUP INT TERM

cd "$src"
for os in linux darwin; do
    for arch in amd64 arm64; do
        asset=srv-$os-$arch
        printf 'Building %s\n' "$asset"
        CGO_ENABLED=0 GOOS=$os GOARCH=$arch go build -mod=readonly -trimpath -ldflags='-s -w' -o "$staging/$asset" ./cmd/srv
    done
done

asset=srv-windows-amd64.exe
printf 'Building %s\n' "$asset"
CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -mod=readonly -trimpath -ldflags='-s -w' -o "$staging/$asset" ./cmd/srv

(
    cd "$staging"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum srv-* > SHA256SUMS
    else
        shasum -a 256 srv-* > SHA256SUMS
    fi
)
for file in "$staging"/srv-* "$staging/SHA256SUMS"; do
    mv -f "$file" "$output/"
done
printf 'Done: %s\n' "$output"

