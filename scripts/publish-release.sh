#!/bin/sh
set -eu

# Mirrors all assets from a GitHub Release (CLI, Desktop binaries,
# .exe/.deb/.dmg installers, icons, checksums, install scripts) to an HTTPS mirror.
# Uses direct server-side curl downloads when the GitHub release is public,
# falling back to local `gh release download` + scp otherwise.
host="${1:-${SRV_BUILD_HOST:?usage: publish-release.sh user@host [tag]}}"
tag="${2:-}"
repo="${SRV_GITHUB_REPO:-MiracleWeb3/srv}"
remote_dir="${SRV_RELEASE_DIR:-/var/www/srv-release}"
key="${SRV_DEPLOY_KEY:-$HOME/.ssh/id_ed25519}"

ssh_opts="-o BatchMode=yes -o ConnectTimeout=10 -o LogLevel=ERROR"
if [ -f "$key" ]; then
    ssh_opts="-i $key -o IdentitiesOnly=yes $ssh_opts"
fi

if [ -n "$tag" ]; then
    api_url="https://api.github.com/repos/$repo/releases/tags/$tag"
else
    api_url="https://api.github.com/repos/$repo/releases/latest"
fi

# Fast path: let the remote mirror fetch public GitHub Release assets directly in parallel.
remote_ok=false
if curl -fsSI "$api_url" >/dev/null 2>&1; then
    printf 'Syncing %s release directly on %s:%s...\n' "$repo" "$host" "$remote_dir"
    if ssh $ssh_opts "$host" sh -s -- "$api_url" "$remote_dir" <<'EOF'
set -eu
api_url="$1"
remote_dir="$2"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$remote_dir"
urls="$(curl -fsSL "$api_url" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("\n".join(a["browser_download_url"] for a in d.get("assets", [])))')"
[ -n "$urls" ] || exit 1
printf '%s\n' "$urls" | xargs -r -I {} -P 6 sh -c 'url="$1"; name="${url##*/}"; curl -fsSL --retry 2 "$url" -o "$2/$name"' _ {} "$tmp"
mv -f "$tmp"/* "$remote_dir/"
find "$remote_dir" -maxdepth 1 -type f -exec chmod 644 {} + 2>/dev/null || true
chmod 755 "$remote_dir"/join "$remote_dir"/srv-linux-* "$remote_dir"/srv-darwin-* "$remote_dir"/srv-desktop-linux-* "$remote_dir"/srv-desktop-darwin-* "$remote_dir"/srv-installer-linux-* 2>/dev/null || true
EOF
    then
        remote_ok=true
    fi
fi

if ! "$remote_ok"; then
    printf 'Direct fetch unavailable; falling back to gh release download + scp...\n'
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    if [ -n "$tag" ]; then
        gh release download "$tag" -R "$repo" --dir "$stage"
    else
        gh release download -R "$repo" --dir "$stage"
    fi
    ssh $ssh_opts "$host" "mkdir -p '$remote_dir'"
    scp $ssh_opts "$stage"/* "$host:$remote_dir/"
    ssh $ssh_opts "$host" "find '$remote_dir' -maxdepth 1 -type f -exec chmod 644 {} + && chmod 755 '$remote_dir'/srv-linux-* '$remote_dir'/srv-darwin-* '$remote_dir'/srv-desktop-linux-* '$remote_dir'/srv-desktop-darwin-* 2>/dev/null || true"
fi

printf 'Published release assets to %s:%s\n' "$host" "$remote_dir"
