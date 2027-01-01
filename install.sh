#!/bin/sh
set -eu

install_mode="ask"
arcade_only=false
direct_game=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --desktop) install_mode="both" ;;
        --desktop-only) install_mode="desktop" ;;
        --cli-only|--no-desktop) install_mode="cli" ;;
        --arcade) arcade_only=true ;;
        --game)
            shift
            direct_game="${1:-}"
            ;;
    esac
    shift
done

primary_release="${SRV_RELEASE_URL:-https://github.com/MiracleWeb3/srv/releases/latest/download}"
fallback_release="https://get.95.133.236.222.sslip.io"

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
installer_asset="srv-installer-$os-$arch"
desktop_asset=""
if [ "$os" = "linux" ] && [ "$arch" = "amd64" ]; then
    desktop_asset="srv-desktop-linux-amd64"
elif [ "$os" = "darwin" ] && [ "$arch" = "arm64" ]; then
    desktop_asset="srv-desktop-darwin-arm64"
fi

release="${primary_release%/}"
cli_installed=false
desktop_installed=false
icons_fetched=false
launch_desktop=false
restart_old_desktop=false
running_pids=""
receipt_shown=false
chosen_theme=""

icon_png_dir="$HOME/.local/share/icons/hicolor/512x512/apps"
icon_svg_dir="$HOME/.local/share/icons/hicolor/scalable/apps"
pixmap_dir="$HOME/.local/share/pixmaps"
app_dir="$HOME/.local/share/applications"

fetch() {
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 "$@"
}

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

interactive=false
if [ "${SRV_NONINTERACTIVE:-0}" != "1" ] && ( : </dev/tty ) 2>/dev/null; then
    interactive=true
fi

# Fetch, SHA-256 verify, and cache the tiny Pure-Rust native installer + 60 FPS Arcade binary (~1.9 MB)
_tty_status() {
    if "$interactive"; then
        printf '\r\033[2K%b' "$1" >/dev/tty 2>/dev/null || true
    fi
}

_tty_clear() {
    if "$interactive"; then
        printf '\r\033[2K' >/dev/tty 2>/dev/null || true
    fi
}

find_or_fetch_native_installer() {
    if [ -n "${SRV_INSTALLER_BIN:-}" ] && [ -x "$SRV_INSTALLER_BIN" ]; then
        printf '%s' "$SRV_INSTALLER_BIN"
        return 0
    fi

    _cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/srv"
    mkdir -p "$_cache_dir" 2>/dev/null || _cache_dir="${TMPDIR:-/tmp}"

    _tty_status '\033[1;36m◈\033[0m SRV Installer: подготовка...'

    for _base in "$release" "${fallback_release%/}"; do
        if [ -n "${SRV_RELEASE_URL:-}" ] && [ "$_base" != "$release" ]; then
            continue
        fi
        case "$_base" in
            *github.com*) _lbl="GitHub" ;;
            *95.133.236.222*) _lbl="Fast Mirror" ;;
            *) _lbl="$_base" ;;
        esac
        _tty_status "\033[1;36m◈\033[0m Подключение к ${_lbl}..."
        _sum_txt="$(fetch --connect-timeout 4 --max-time 6 "$_base/$installer_asset.sha256" 2>/dev/null || true)"
        _exp="$(parse_sum "$_sum_txt" "$installer_asset")"
        case "$_exp" in
            ''|*[!0-9a-f]*) continue ;;
        esac
        if [ "${#_exp}" -ne 64 ]; then
            continue
        fi
        _short="$(printf '%s' "$_exp" | cut -c1-12)"
        _cached="$_cache_dir/$installer_asset-$_short"
        if [ -x "$_cached" ]; then
            _have="$(sha256_of "$_cached" 2>/dev/null || true)"
            if [ "$_have" = "$_exp" ]; then
                _tty_status '\033[1;32m✓\033[0m SRV Installer готов (кэш) — запускаю...'
                _tty_clear
                printf '%s' "$_cached"
                return 0
            fi
        fi

        _tmp="$(mktemp "$_cache_dir/.srv-inst.XXXXXXXX")"
        fetch --connect-timeout 5 --max-time 60 "$_base/$installer_asset" -o "$_tmp" 2>/dev/null &
        _dl_pid=$!
        _spin=0
        while kill -0 "$_dl_pid" 2>/dev/null; do
            case "$_spin" in
                0) _ch='⠋' ;; 1) _ch='⠙' ;; 2) _ch='⠹' ;; 3) _ch='⠸' ;;
                4) _ch='⠼' ;; 5) _ch='⠴' ;; 6) _ch='⠦' ;; *) _ch='⠧' ;;
            esac
            _spin=$(( (_spin + 1) % 8 ))
            _bytes="$(wc -c < "$_tmp" 2>/dev/null | tr -d ' ' || printf '0')"
            case "$_bytes" in ''|*[!0-9]*) _bytes=0 ;; esac
            if [ "$_bytes" -gt 0 ]; then
                _mb_x10=$(( (_bytes * 10) / 1048576 ))
                _tty_status "\033[1;36m${_ch}\033[0m Загрузка SRV Installer (${_lbl})... $((_mb_x10 / 10)).$((_mb_x10 % 10)) MB"
            else
                _tty_status "\033[1;36m${_ch}\033[0m Загрузка SRV Installer (${_lbl})..."
            fi
            sleep 0.12 2>/dev/null || sleep 1
        done
        if wait "$_dl_pid"; then
            _tty_status '\033[1;36m◈\033[0m Проверка SHA-256 и запуск SRV Installer...'
            _act="$(sha256_of "$_tmp" 2>/dev/null || true)"
            if [ "$_act" = "$_exp" ]; then
                chmod 755 "$_tmp"
                mv -f "$_tmp" "$_cached"
                _tty_clear
                printf '%s' "$_cached"
                return 0
            fi
        fi
        rm -f "$_tmp"
    done
    _tty_clear
    return 1
}

used_native=false
if [ "${SRV_PLAIN:-0}" != "1" ] && ( "$interactive" || "$arcade_only" || [ -n "$direct_game" ] ); then
    if native_bin="$(find_or_fetch_native_installer)"; then
        if "$arcade_only"; then
            exec "$native_bin" --arcade
        fi
        if [ -n "$direct_game" ]; then
            exec "$native_bin" --game "$direct_game"
        fi

        state_file="$(mktemp "${TMPDIR:-/tmp}/.srv-install-state.XXXXXXXX")"
        trap 'rm -f "$state_file"' EXIT HUP INT TERM

        SRV_PRIMARY="$release" \
        SRV_FALLBACK="${fallback_release%/}" \
        SRV_EXPLICIT="${SRV_RELEASE_URL:+1}" \
        SRV_INSTALL_MODE="$install_mode" \
        SRV_BIN="$bin" \
        SRV_CLI_ASSET="$asset" \
        SRV_DESKTOP_ASSET="$desktop_asset" \
        SRV_OS="$os" \
        SRV_ICON_PNG="$icon_png_dir/srv-desktop.png" \
        SRV_ICON_SVG="$icon_svg_dir/srv-desktop.svg" \
        SRV_STATE_FILE="$state_file" \
        "$native_bin"

        while IFS='=' read -r k v; do
            case "$k" in
                release) release="$v" ;;
                cli_installed) cli_installed="$v" ;;
                desktop_installed) desktop_installed="$v" ;;
                icons_fetched) icons_fetched="$v" ;;
                launch_desktop) launch_desktop="$v" ;;
                restart_old_desktop) restart_old_desktop="$v" ;;
                running_pids) running_pids="$v" ;;
                chosen_theme) chosen_theme="$v" ;;
                receipt_shown) receipt_shown="$v" ;;
            esac
        done < "$state_file"
        rm -f "$state_file"
        trap - EXIT HUP INT TERM
        used_native=true
    fi
fi

if ! "$used_native"; then
    # Pure-POSIX fallback (SRV_PLAIN=1, non-interactive CI, or platforms without native srv-installer)
    if ! manifest="$(fetch --connect-timeout 4 "$release/SHA256SUMS" 2>/dev/null)"; then
        if [ -z "${SRV_RELEASE_URL:-}" ] && manifest="$(fetch --connect-timeout 4 "$fallback_release/SHA256SUMS" 2>/dev/null)"; then
            release="${fallback_release%/}"
        else
            printf 'srv: failed to download SHA256SUMS from %s\n' "$release" >&2
            exit 1
        fi
    fi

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

    if [ "$install_mode" != "desktop" ]; then
        printf 'Downloading %s...\n' "$asset"
        verify_and_install "$asset" "$dest" "$manifest"
        cli_installed=true
    fi

    if [ "$install_mode" != "cli" ] && [ -n "$desktop_asset" ]; then
        printf 'Downloading %s...\n' "$desktop_asset"
        if d_manifest="$(fetch "$release/$desktop_asset.sha256" 2>/dev/null)"; then
            verify_and_install "$desktop_asset" "$bin/srv-desktop" "$d_manifest"
            # Clear any stale overlay marker; srv-desktop re-syncs its real version on launch.
            rm -f "$bin/.srv-desktop-version"
            desktop_installed=true
        else
            printf 'srv: %s is not available in this release; installed CLI only.\n' "$desktop_asset" >&2
        fi
    fi
fi

# Install Linux desktop entry, hicolor icons, and ~/Desktop shortcut
if "$desktop_installed" && [ "$os" = "linux" ]; then
    mkdir -p "$icon_png_dir" "$icon_svg_dir" "$pixmap_dir" "$app_dir"

    icon_value="srv-desktop"
    if "$icons_fetched" && [ -f "$icon_png_dir/srv-desktop.png" ]; then
        cp -f "$icon_png_dir/srv-desktop.png" "$pixmap_dir/srv-desktop.png"
        icon_value="$icon_png_dir/srv-desktop.png"
    elif fetch "$release/srv-desktop.png" -o "$icon_png_dir/srv-desktop.png" 2>/dev/null; then
        cp -f "$icon_png_dir/srv-desktop.png" "$pixmap_dir/srv-desktop.png"
        icon_value="$icon_png_dir/srv-desktop.png"
    fi
    if ! "$icons_fetched"; then
        fetch "$release/srv-desktop.svg" -o "$icon_svg_dir/srv-desktop.svg" 2>/dev/null || true
    fi

    desktop_file="$app_dir/srv-desktop.desktop"
    cat > "$desktop_file" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=SRV
GenericName=Remote AI Agent Workspace
Comment=Native GPU Workspace for Remote AI Agents, Code Editing & SSH Servers
Exec=$bin/srv-desktop %u
Icon=$icon_value
Terminal=false
Categories=Development;System;TerminalEmulator;
MimeType=x-scheme-handler/srv;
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
    if command -v xdg-mime >/dev/null 2>&1; then
        xdg-mime default srv-desktop.desktop x-scheme-handler/srv >/dev/null 2>&1 || true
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

if [ -n "${SRV_JOIN_URL:-}" ] && "$cli_installed"; then
    printf '\nsrv installed at %s\n' "$dest"
    "$dest" join "$SRV_JOIN_URL"
    if "$interactive"; then
        exec "$dest" </dev/tty >/dev/tty
    fi
    exit 0
fi

# Skip SSH key prompt if user already chose to launch SRV Desktop right away!
if ! "$launch_desktop"; then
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
    if "$interactive" && "$cli_installed" && [ ! -e "$cfg" ] && [ ! -L "$cfg" ] && ! "$desktop_installed"; then
        "$dest" init </dev/tty >/dev/tty || true
    fi
fi

if [ "${receipt_shown:-false}" != "true" ]; then
    printf '\n╭─ ✓ SRV установлен ───────────────────────────────────────────────╮\n'
    if "$cli_installed"; then
        printf '│  ├─ CLI       %s\n' "$dest"
    fi
    if "$desktop_installed"; then
        printf '│  ├─ Desktop   %s\n' "$bin/srv-desktop"
        if [ "$os" = "linux" ]; then
            printf '│  ├─ Ярлыки    Меню приложений + Рабочий стол + иконки\n'
        fi
    fi
    printf '│  ╰─ Запуск    srv-desktop (GUI) · srv (CLI / TUI)\n'
    printf '╰──────────────────────────────────────────────────────────────────╯\n'
fi

if "$launch_desktop" && "$desktop_installed"; then
    if [ "$os" = "darwin" ] || [ -n "${DISPLAY:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; then
        if [ "${restart_old_desktop:-false}" = "true" ] && [ -n "${running_pids:-}" ]; then
            # Run detached in a new session so killing the old srv-desktop never aborts relaunch (even if run inside SRV Desktop!)
            _relaunch_cmd="trap '' HUP; sleep 0.25; for _p in $running_pids; do kill \"\$_p\" 2>/dev/null || true; done; _w=0; while [ \"\$_w\" -lt 25 ]; do _s=0; for _p in $running_pids; do kill -0 \"\$_p\" 2>/dev/null && _s=1; done; [ \"\$_s\" = 0 ] && break; sleep 0.1; _w=\$((_w + 1)); done; exec \"$bin/srv-desktop\" </dev/null >/dev/null 2>&1"
            if command -v setsid >/dev/null 2>&1; then
                setsid sh -c "$_relaunch_cmd" </dev/null >/dev/null 2>&1 &
            else
                nohup sh -c "$_relaunch_cmd" </dev/null >/dev/null 2>&1 &
            fi
        else
            if command -v setsid >/dev/null 2>&1; then
                setsid "$bin/srv-desktop" </dev/null >/dev/null 2>&1 &
            else
                nohup "$bin/srv-desktop" </dev/null >/dev/null 2>&1 &
            fi
        fi
    else
        printf '  ◈ Тема сохранена (%s). GUI-дисплей не найден — запусти srv-desktop на рабочем столе.\n' "${chosen_theme:-dark-modern}"
    fi
fi
