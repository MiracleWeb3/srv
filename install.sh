#!/bin/sh
set -eu

install_desktop=false
for arg in "$@"; do
    case "$arg" in
        --desktop) install_desktop=true ;;
    esac
done

release=https://get.95.133.236.222.sslip.io
case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    *) printf 'srv: поддерживаются Linux и macOS.\n' >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=amd64 ;;
    arm64|aarch64) arch=arm64 ;;
    *) printf 'srv: поддерживаются x86-64 и ARM64.\n' >&2; exit 1 ;;
esac
asset=srv-$os-$arch

fetch() {
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 "$@"
}

umask 077
bin=$HOME/.local/bin
dest=$bin/srv
mkdir -p "$bin"
download=$(mktemp "$bin/.srv-install.XXXXXXXX")
trap 'rm -f "$download"' EXIT
trap 'exit 1' HUP INT TERM

printf 'Загрузка %s…\n' "$asset"
manifest=$(fetch "$release/SHA256SUMS")
expected=$(printf '%s\n' "$manifest" | awk -v asset="$asset" '$2 == asset {print $1}')
case "$expected" in
    ''|*[!0-9a-f]*) printf 'srv: для пакета нет корректной контрольной суммы.\n' >&2; exit 1 ;;
esac
if [ "${#expected}" -ne 64 ]; then
    printf 'srv: неверная длина SHA-256.\n' >&2
    exit 1
fi
fetch "$release/$asset" -o "$download"
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$download")
else
    actual=$(shasum -a 256 "$download")
fi
if [ "${actual%% *}" != "$expected" ]; then
    printf 'srv: контрольная сумма скачанного файла не совпала.\n' >&2
    exit 1
fi
chmod 755 "$download"
mv -f "$download" "$dest"
trap - EXIT

# shellcheck disable=SC2016
path_line='export PATH="$HOME/.local/bin:$PATH"'
for rc in "$HOME/.zshrc" "$HOME/.bashrc"; do
    if ! grep -Fqx "$path_line" "$rc" 2>/dev/null; then
        printf '\n%s\n' "$path_line" >> "$rc"
    fi
done

interactive=false
if ( : </dev/tty ) 2>/dev/null; then
    interactive=true
fi

if [ -n "${SRV_JOIN_URL:-}" ]; then
    printf '\n◆ srv установлен в %s\n' "$dest"
    "$dest" join "$SRV_JOIN_URL"
    if "$interactive"; then
        exec "$dest" </dev/tty >/dev/tty
    fi
    printf 'Запуск: %s или команда srv в новом терминале.\n' "$dest"
    exit 0
fi

key=$HOME/.ssh/id_ed25519
if [ ! -e "$key" ] && [ ! -L "$key" ]; then
    if "$interactive" && command -v ssh-keygen >/dev/null 2>&1 && [ ! -e "$key.pub" ] && [ ! -L "$key.pub" ]; then
        printf 'Создать SSH-ключ Ed25519? [y/N] ' >/dev/tty
        if IFS= read -r answer </dev/tty; then
            case "$answer" in
                [Yy]|[Yy][Ee][Ss]|[Дд]|[Дд][Аа])
                    mkdir -p "$HOME/.ssh"
                    if ssh-keygen -t ed25519 -f "$key" </dev/tty >/dev/tty 2>&1; then
                        printf 'Публичный ключ: %s.pub\n' "$key"
                    else
                        printf 'SSH-ключ не создан. Можно продолжить с уже настроенным доступом.\n' >&2
                    fi
                    ;;
            esac
        fi
    else
        printf 'Ключ %s отсутствует. При необходимости создайте его командой ssh-keygen -t ed25519.\n' "$key"
    fi
fi

cfg=${XDG_CONFIG_HOME:-$HOME/.config}/srv/config.yaml
first=false
if "$interactive" && [ ! -e "$cfg" ] && [ ! -L "$cfg" ]; then
    "$dest" init </dev/tty >/dev/tty
    first=true
fi

printf '\n◆ srv установлен в %s\n' "$dest"
if "$install_desktop"; then
    printf 'Запуск десктоп-панели доступен командой: srv panel\n'
    if [ "$os" = "linux" ] && [ "$arch" = "amd64" ]; then
        desktop_asset="SRV_0.1.0_amd64.AppImage"
        desktop_dest="$bin/srv-desktop.AppImage"
        if fetch "$release/$desktop_asset" -o "$desktop_dest" 2>/dev/null; then
            chmod 755 "$desktop_dest"
            printf '◆ SRV Desktop установлен: %s\n' "$desktop_dest"
        else
            printf 'Десктоп-пакет %s пока не опубликован — используйте srv panel для запуска локального пульта.\n' "$desktop_asset"
        fi
    elif [ "$os" = "darwin" ]; then
        printf 'Для macOS скачайте SRV.dmg из релиза или запускайте локальную панель командой: srv panel\n'
    fi
fi
if ! "$dest" doctor; then
    printf 'srv doctor сообщил о проблеме в настройках.\n' >&2
fi
if "$first"; then
    exec "$dest" </dev/tty >/dev/tty
fi
printf 'Запуск: %s или команда srv в новом терминале.\n' "$dest"
