#!/bin/sh
set -eu
case "$(uname -s)/$(uname -m)" in Linux/*|Darwin/*) ;; *) echo "srv supports Linux, WSL and macOS" >&2; exit 1;; esac
case "$(uname -m)" in x86_64|aarch64|arm64|i?86|armv*|riscv64|ppc64le|s390x) ;; *) echo "Unknown CPU: $(uname -m)" >&2; exit 1;; esac
if [ -f "./cmd/srv/main.go" ]; then src=$(pwd)
elif [ -f "$(dirname "$0")/cmd/srv/main.go" ]; then src=$(CDPATH= cd "$(dirname "$0")" && pwd)
else
 : "${SRV_REPO_URL:?For streamed installation set SRV_REPO_URL to the srv git repository URL}"
 scratch=$(mktemp -d); trap 'rm -rf "$scratch"' EXIT HUP INT TERM
 git clone -q --depth 1 "$SRV_REPO_URL" "$scratch/srv"; src=$scratch/srv
fi
command -v go >/dev/null || { echo "Install Go with toolchain auto-download enabled" >&2; exit 1; }
umask 077
dest=$HOME/.local/bin/srv
"$src/build.sh" "$dest"
case "${SHELL##*/}" in zsh) rc=$HOME/.zshrc;; *) rc=$HOME/.bashrc;; esac
if ! sh -c 'case ":$PATH:" in *":$HOME/.local/bin:"*) exit 0;; *) exit 1;; esac' || ! grep -F '.local/bin' "$rc" >/dev/null 2>&1; then
 line='export PATH="$HOME/.local/bin:$PATH"'
 grep -Fx "$line" "$rc" >/dev/null 2>&1 || printf '\n%s\n' "$line" >>"$rc"
fi
export PATH="$HOME/.local/bin:$PATH"
conf=${XDG_CONFIG_HOME:-$HOME/.config}
mkdir -p "$conf/srv" "$HOME/.ssh" "$HOME/.ssh/srv-control"
chmod 700 "$HOME/.ssh/srv-control"
[ -e "$conf/srv/config.yaml" ] || cp "$src/config.yaml" "$conf/srv/config.yaml"
if [ ! -e "$HOME/.ssh/srv-hosts.conf" ]; then
 hosts=$("$dest" hosts | tr '\n' ' ')
 { printf 'Host %s\n' "$hosts"; cat <<'SSH_OPTIONS'
    ControlMaster auto
    ControlPersist 30m
    ControlPath ~/.ssh/srv-control/%C
    IPQoS lowdelay
    TCPKeepAlive yes
    ServerAliveInterval 3
    ServerAliveCountMax 3
Host *
SSH_OPTIONS
 } > "$HOME/.ssh/srv-hosts.conf"
fi
ssh_conf=$HOME/.ssh/config
if ! grep -Ei '^[[:space:]]*Include[[:space:]].*srv-hosts[.]conf' "$ssh_conf" >/dev/null 2>&1; then
 tmp=$(mktemp "$HOME/.ssh/config.XXXXXX")
 { echo 'Include ~/.ssh/srv-hosts.conf'; echo 'Host *'; [ ! -f "$ssh_conf" ] || cat "$ssh_conf"; } >"$tmp"
 if [ -L "$ssh_conf" ]; then cat "$tmp" >"$ssh_conf"; rm "$tmp"; else mv "$tmp" "$ssh_conf"; fi
fi
if command -v kitty >/dev/null || [ -d "$conf/kitty" ]; then
 mkdir -p "$conf/kitty"
 cp "$src/srv-ux.conf" "$conf/kitty/srv-ux.conf"
 grep -Fx 'include srv-ux.conf' "$conf/kitty/kitty.conf" >/dev/null 2>&1 || printf '\ninclude srv-ux.conf\n' >>"$conf/kitty/kitty.conf"
fi
"$dest" setup alacritty
printf '\n◆ SRV   %s\n\n' "$dest"
"$dest" doctor

