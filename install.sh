#!/bin/sh
set -eu

install_desktop=true
for arg in "$@"; do
    case "$arg" in
        --desktop) install_desktop=true ;;
        --cli-only|--no-desktop) install_desktop=false ;;
    esac
done

primary_release="${SRV_RELEASE_URL:-https://github.com/MiracleWeb3/srv/releases/latest/download}"
fallback_release="https://get.95.133.236.222.sslip.io"

fetch() {
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 "$@"
}

release="${primary_release%/}"
if ! manifest="$(fetch "$release/SHA256SUMS" 2>/dev/null)"; then
    if [ -z "${SRV_RELEASE_URL:-}" ] && manifest="$(fetch "$fallback_release/SHA256SUMS" 2>/dev/null)"; then
        release="$fallback_release"
    else
        printf 'srv: failed to download SHA256SUMS from %s\n' "$release" >&2
        exit 1
    fi
fi

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

parse_sum() {
    printf '%s\n' "$1" | awk -v asset="$2" '{
        f = $2; sub(/^\*/, "", f);
        if (f == asset) { print tolower($1); exit }
    }'
}

verify_and_install() {
    _asset="$1"
    _dest="$2"
    _manifest="$3"
    _expected="$(parse_sum "$_manifest" "$_asset")"
    case "$_expected" in
        ''|*[!0-9a-f]*) printf 'srv: missing valid checksum for %s.\n' "$_asset" >&2; exit 1 ;;
    esac
    if [ "${#_expected}" -ne 64 ]; then
        printf 'srv: invalid SHA-256 length for %s.\n' "$_asset" >&2
        exit 1
    fi
    _tmp="$(mktemp "$(dirname "$_dest")/.srv-dl.XXXXXXXX")"
    fetch "$release/$_asset" -o "$_tmp"
    _actual="$(sha256_of "$_tmp")"
    if [ "$_actual" != "$_expected" ]; then
        rm -f "$_tmp"
        printf 'srv: SHA-256 checksum mismatch for %s.\n' "$_asset" >&2
        exit 1
    fi
    chmod 755 "$_tmp"
    mv -f "$_tmp" "$_dest"
}

umask 022
bin="$HOME/.local/bin"
dest="$bin/srv"
mkdir -p "$bin"

case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    *) printf 'srv: supported platforms are Linux and macOS.\n' >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=amd64 ;;
    arm64|aarch64) arch=arm64 ;;
    *) printf 'srv: supported architectures are x86-64 and ARM64.\n' >&2; exit 1 ;;
esac

asset="srv-$os-$arch"
printf 'Downloading %s...\n' "$asset"
verify_and_install "$asset" "$dest" "$manifest"

# Install native SRV Desktop + app/desktop icons on supported desktop platforms
desktop_installed=false
desktop_asset=""
if "$install_desktop"; then
    if [ "$os" = "linux" ] && [ "$arch" = "amd64" ]; then
        desktop_asset="srv-desktop-linux-amd64"
    elif [ "$os" = "darwin" ] && [ "$arch" = "arm64" ]; then
        desktop_asset="srv-desktop-darwin-arm64"
    fi
fi

if [ -n "$desktop_asset" ]; then
    printf 'Downloading %s...\n' "$desktop_asset"
    if d_manifest="$(fetch "$release/$desktop_asset.sha256" 2>/dev/null)"; then
        verify_and_install "$desktop_asset" "$bin/srv-desktop" "$d_manifest"
        desktop_installed=true
    else
        printf 'srv: %s is not available in this release; installed CLI only.\n' "$desktop_asset" >&2
    fi
fi

# Install Linux desktop entry, hicolor icons, and ~/Desktop shortcut
if "$desktop_installed" && [ "$os" = "linux" ]; then
    icon_png_dir="$HOME/.local/share/icons/hicolor/512x512/apps"
    icon_svg_dir="$HOME/.local/share/icons/hicolor/scalable/apps"
    pixmap_dir="$HOME/.local/share/pixmaps"
    app_dir="$HOME/.local/share/applications"
    mkdir -p "$icon_png_dir" "$icon_svg_dir" "$pixmap_dir" "$app_dir"

    icon_value="srv-desktop"
    if fetch "$release/srv-desktop.png" -o "$icon_png_dir/srv-desktop.png" 2>/dev/null; then
        cp -f "$icon_png_dir/srv-desktop.png" "$pixmap_dir/srv-desktop.png"
        icon_value="$icon_png_dir/srv-desktop.png"
    fi
    fetch "$release/srv-desktop.svg" -o "$icon_svg_dir/srv-desktop.svg" 2>/dev/null || true

    desktop_file="$app_dir/srv-desktop.desktop"
    cat > "$desktop_file" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=SRV
GenericName=Remote AI Agent Workspace
Comment=Native GPU Workspace for Remote AI Agents, Code Editing & SSH Servers
Exec=$bin/srv-desktop
Icon=$icon_value
Terminal=false
Categories=Development;System;TerminalEmulator;
StartupWMClass=srv-desktop
StartupNotify=true
Keywords=ssh;terminal;ai;agent;remote;ide;srv;
EOF
    chmod 644 "$desktop_file"

    if [ -d "$HOME/Desktop" ]; then
        cp -f "$desktop_file" "$HOME/Desktop/srv-desktop.desktop"
        chmod 755 "$HOME/Desktop/srv-desktop.desktop"
        if command -v gio >/dev/null 2>&1; then
            gio set "$HOME/Desktop/srv-desktop.desktop" metadata::trusted true 2>/dev/null || true
        fi
    fi

    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q "$app_dir" >/dev/null 2>&1 || true
    fi
fi

# Ensure ~/.local/bin is on PATH
# shellcheck disable=SC2016
path_line='export PATH="$HOME/.local/bin:$PATH"'
for rc in "$HOME/.zshrc" "$HOME/.bashrc"; do
    if [ -f "$rc" ] && ! grep -Fqx "$path_line" "$rc" 2>/dev/null; then
        printf '\n%s\n' "$path_line" >> "$rc"
    fi
done

interactive=false
if [ "${SRV_NONINTERACTIVE:-0}" != "1" ] && ( : </dev/tty ) 2>/dev/null; then
    interactive=true
fi

if [ -n "${SRV_JOIN_URL:-}" ]; then
    printf '\nsrv installed at %s\n' "$dest"
    "$dest" join "$SRV_JOIN_URL"
    if "$interactive"; then
        exec "$dest" </dev/tty >/dev/tty
    fi
    exit 0
fi

key="$HOME/.ssh/id_ed25519"
if [ ! -e "$key" ] && [ ! -L "$key" ]; then
    if "$interactive" && command -v ssh-keygen >/dev/null 2>&1 && [ ! -e "$key.pub" ] && [ ! -L "$key.pub" ]; then
        printf 'Generate an Ed25519 SSH key? [y/N] ' >/dev/tty
        if IFS= read -r answer </dev/tty; then
            case "$answer" in
                [Yy]|[Yy][Ee][Ss])
                    mkdir -p "$HOME/.ssh"
                    chmod 700 "$HOME/.ssh"
                    ssh-keygen -t ed25519 -f "$key" </dev/tty >/dev/tty 2>&1 || true
                    ;;
            esac
        fi
    fi
fi

cfg="${XDG_CONFIG_HOME:-$HOME/.config}/srv/config.yaml"
if "$interactive" && [ ! -e "$cfg" ] && [ ! -L "$cfg" ] && ! "$desktop_installed"; then
    "$dest" init </dev/tty >/dev/tty || true
fi

printf '\nSRV CLI installed:     %s\n' "$dest"
if "$desktop_installed"; then
    printf 'SRV Desktop installed: %s\n' "$bin/srv-desktop"
    if [ "$os" = "linux" ]; then
        printf 'Application shortcut and icon installed in menu and Desktop.\n'
    elif [ "$os" = "darwin" ]; then
        printf 'For /Applications installation, SRV-Desktop-macos-arm64.dmg is also available in Releases.\n'
    fi
fi
printf 'Launch: srv-desktop (GUI) or srv (CLI/TUI)\n'
