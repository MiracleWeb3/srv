#!/bin/sh
set -eu

VERSION="${1:-2.1.0}"
DESKTOP_BIN="${2:?usage: build-dmg.sh VERSION DESKTOP_BIN CLI_BIN OUT_DMG}"
CLI_BIN="${3:?usage: build-dmg.sh VERSION DESKTOP_BIN CLI_BIN OUT_DMG}"
OUT_DMG="${4:?usage: build-dmg.sh VERSION DESKTOP_BIN CLI_BIN OUT_DMG}"

ROOT="$(CDPATH='' cd "$(dirname "$0")/../.." && pwd)"
CLEAN_VER="$(printf '%s' "$VERSION" | sed 's/^v//')"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

APP="$STAGE/SRV.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

install -m 0755 "$DESKTOP_BIN" "$APP/Contents/MacOS/srv-desktop"
install -m 0755 "$CLI_BIN" "$APP/Contents/MacOS/srv"

ICONSET="$STAGE/AppIcon.iconset"
mkdir -p "$ICONSET"
SRC_PNG="$ROOT/desktop/assets/srv-desktop.png"
for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$SRC_PNG" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$SRC_PNG" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>SRV</string>
  <key>CFBundleExecutable</key>
  <string>srv-desktop</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>io.srv.desktop</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>SRV</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${CLEAN_VER}</string>
  <key>CFBundleVersion</key>
  <string>${CLEAN_VER}</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>io.srv.desktop.invite</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>srv</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true

DMG_ROOT="$STAGE/dmg"
mkdir -p "$DMG_ROOT"
cp -R "$APP" "$DMG_ROOT/SRV.app"
ln -s /Applications "$DMG_ROOT/Applications"

mkdir -p "$(dirname "$OUT_DMG")"
rm -f "$OUT_DMG"
hdiutil create -volname "SRV" -srcfolder "$DMG_ROOT" -ov -format UDZO "$OUT_DMG" >/dev/null
echo "Built $OUT_DMG"
