#!/usr/bin/env bash
set -euo pipefail

# Fast remote release build on a Linux build host (requires SSH access)
# without touching srv-personal or any running services.
HOST="${SRV_BUILD_HOST:-srv1}"
KEY="${SRV_DEPLOY_KEY:-$HOME/.ssh/id_ed25519}"
REMOTE_DIR="${SRV_BUILD_DIR:-/root/srv-build}"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SSH_OPTS=(-i "$KEY" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)

MODE="release"
RUN_TESTS=1
INSTALL_LOCAL=1
for arg in "$@"; do
    case "$arg" in
        --debug) MODE="debug" ;;
        --no-test) RUN_TESTS=0 ;;
        --no-install) INSTALL_LOCAL=0 ;;
        *) echo "Unknown arg: $arg" >&2; exit 2 ;;
    esac
done

echo "==> Syncing desktop sources to $HOST:$REMOTE_DIR ..."
ssh "${SSH_OPTS[@]}" "$HOST" "mkdir -p '$REMOTE_DIR/desktop'"
rsync -az --delete \
    --exclude '/target/' \
    --exclude '/.git/' \
    -e "ssh ${SSH_OPTS[*]}" \
    "$REPO_ROOT/desktop/" "$HOST:$REMOTE_DIR/desktop/"

BUILD_CMD="cd '$REMOTE_DIR/desktop' && export PATH=\"/usr/local/bin:\$HOME/.cargo/bin:\$PATH\""
if [ "$RUN_TESTS" -eq 1 ]; then
    BUILD_CMD="$BUILD_CMD && cargo test"
fi
if [ "$MODE" = "release" ]; then
    BUILD_CMD="$BUILD_CMD && cargo build --release"
    REMOTE_BIN="$REMOTE_DIR/desktop/target/release/srv-desktop"
else
    BUILD_CMD="$BUILD_CMD && cargo build"
    REMOTE_BIN="$REMOTE_DIR/desktop/target/debug/srv-desktop"
fi

echo "==> Building on $HOST ($MODE) ..."
ssh "${SSH_OPTS[@]}" "$HOST" "$BUILD_CMD"

if [ "$INSTALL_LOCAL" -eq 1 ]; then
    mkdir -p "$HOME/.local/bin"
    TMP_BIN="$HOME/.local/bin/.srv-desktop.new.$$"
    echo "==> Downloading compiled binary to ~/.local/bin/srv-desktop ..."
    scp -C "${SSH_OPTS[@]}" "$HOST:$REMOTE_BIN" "$TMP_BIN"
    chmod 0755 "$TMP_BIN"
    mv -f "$TMP_BIN" "$HOME/.local/bin/srv-desktop"
    ls -lh "$HOME/.local/bin/srv-desktop"
fi
