#!/bin/sh
set -eu

VERSION="${1:-2.1.0}"
DESKTOP_BIN="${2:?usage: build-deb.sh VERSION DESKTOP_BIN CLI_BIN OUT_DEB}"
CLI_BIN="${3:?usage: build-deb.sh VERSION DESKTOP_BIN CLI_BIN OUT_DEB}"
OUT_DEB="${4:?usage: build-deb.sh VERSION DESKTOP_BIN CLI_BIN OUT_DEB}"

ROOT="$(CDPATH='' cd "$(dirname "$0")/../.." && pwd)"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
chmod 0755 "$STAGE"

mkdir -p \
    "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/pixmaps" \
    "$STAGE/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "$DESKTOP_BIN" "$STAGE/usr/bin/srv-desktop"
install -m 0755 "$CLI_BIN" "$STAGE/usr/bin/srv"
install -m 0644 "$ROOT/desktop/assets/srv-desktop.desktop" "$STAGE/usr/share/applications/srv-desktop.desktop"
install -m 0644 "$ROOT/desktop/assets/srv-desktop.svg" "$STAGE/usr/share/icons/hicolor/scalable/apps/srv-desktop.svg"
install -m 0644 "$ROOT/desktop/assets/srv-desktop.png" "$STAGE/usr/share/pixmaps/srv-desktop.png"

for sz in 48 64 128 256 512; do
    dir="$STAGE/usr/share/icons/hicolor/${sz}x${sz}/apps"
    mkdir -p "$dir"
    if [ "$sz" = "512" ]; then
        install -m 0644 "$ROOT/desktop/assets/srv-desktop.png" "$dir/srv-desktop.png"
    elif command -v python3 >/dev/null 2>&1 && python3 -c "import PIL" >/dev/null 2>&1; then
        python3 -c "from PIL import Image; Image.open('$ROOT/desktop/assets/srv-desktop.png').convert('RGBA').resize(($sz, $sz), Image.Resampling.LANCZOS).save('$dir/srv-desktop.png', optimize=True)"
    elif command -v convert >/dev/null 2>&1; then
        convert "$ROOT/desktop/assets/srv-desktop.png" -resize "${sz}x${sz}" "$dir/srv-desktop.png"
    else
        install -m 0644 "$ROOT/desktop/assets/srv-desktop.png" "$dir/srv-desktop.png"
    fi
done

INSTALLED_KB="$(du -sk "$STAGE/usr" | awk '{print $1}')"
CLEAN_VER="$(printf '%s' "$VERSION" | sed 's/^v//')"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: srv-desktop
Version: ${CLEAN_VER}
Section: devel
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libvulkan1, libasound2t64 | libasound2
Maintainer: SRV <https://github.com/MiracleWeb3/srv>
Homepage: https://github.com/MiracleWeb3/srv
Description: Native GPU workspace for remote AI agents and SSH servers
 SRV Desktop is a native Rust + GPUI workspace for remote AI coding agents,
 live file editing, multi-stream/QUIC file transfer, and SSH servers.
 Includes both the native srv-desktop app and the srv CLI/TUI.
EOF

cat > "$STAGE/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications >/dev/null 2>&1 || true
fi
EOF
chmod 0755 "$STAGE/DEBIAN/postinst"

cat > "$STAGE/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications >/dev/null 2>&1 || true
fi
EOF
chmod 0755 "$STAGE/DEBIAN/postrm"

find "$STAGE/usr" -type d -exec chmod 0755 {} +
find "$STAGE/usr/share" -type f -exec chmod 0644 {} +

mkdir -p "$(dirname "$OUT_DEB")"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT_DEB"
echo "Built $OUT_DEB"
