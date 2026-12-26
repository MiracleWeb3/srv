#!/bin/sh
set -eu

src=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
output=$src/dist
if [ "$#" -gt 0 ]; then
    output=$1
fi
mkdir -p "$output"
output=$(CDPATH='' cd "$output" && pwd)

cd "$src"
cargo test --release --manifest-path srv-core/Cargo.toml
cargo build --release --manifest-path srv-core/Cargo.toml --bin srv

os=$(uname -s | tr '[:upper:]' '[:lower:]')
arch=$(uname -m)
case "$arch" in
    x86_64|amd64) arch=amd64 ;;
    aarch64|arm64) arch=arm64 ;;
esac

asset="srv-${os}-${arch}"
cp srv-core/target/release/srv "$output/$asset"
chmod +x "$output/$asset"
(
    cd "$output"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$asset" > "$asset.sha256"
    else
        shasum -a 256 "$asset" > "$asset.sha256"
    fi
)
printf 'Done (Pure Rust): %s/%s\n' "$output" "$asset"
