#!/usr/bin/env bash
# Run in a private X server, e.g. xvfb-run -a tests/workspace-x11.sh kitty.
set -euo pipefail
host=${1:?kitty or alacritty}; srv=${SRV_BIN:-$HOME/.local/bin/srv}
root=$(mktemp -d); pid=
cleanup() { if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; fi; rm -rf "$root"; }
trap cleanup EXIT
trap 'echo "GUI check failed at line $LINENO in $host" >&2; cat "$root/log" >&2; if [[ -f $root/doctor ]]; then cat "$root/doctor" >&2; fi' ERR
export QA_DIR=$root SRV_BIN=$srv
export XDG_RUNTIME_DIR=$root/runtime
mkdir -m700 "$XDG_RUNTIME_DIR"
unset KITTY_LISTEN_ON SRV_WORKSPACE_SOCKET WAYLAND_DISPLAY
cat > "$root/probe" <<'PROBE'
#!/bin/sh
printf '%s' "$SRV_WORKSPACE_SOCKET" > "$QA_DIR/socket"
stty raw -echo
printf '\033[>1u\033[?1000h\033[?1006h\033[38;2;203;166;247mPTY %s\033[0m' "$$"
cat >> "$QA_DIR/input-$SRV_PANE_ID"
PROBE
cat > "$root/start" <<'START'
#!/bin/sh
stty size > "$QA_DIR/size"
if [ -n "${KITTY_LISTEN_ON:-}" ]; then "$SRV_BIN" doctor > "$QA_DIR/doctor"; fi
exec "$SRV_BIN" --mux -- "$QA_DIR/probe"
START
chmod +x "$root/probe" "$root/start"
title="srv-x11-$host-$$"
if [[ $host == kitty ]]; then
  kitty --config "$(dirname "$0")/../srv-ux.conf" --title "$title" -o remember_window_size=no -o initial_window_width=100c -o initial_window_height=36c -o window_padding_width=0 -o tab_bar_min_tabs=2 "$root/start" >"$root/log" 2>&1 &
else
  alacritty --config-file "${XDG_CONFIG_HOME:-$HOME/.config}/alacritty/alacritty.toml" --title "$title" -o window.dimensions.columns=100 -o window.dimensions.lines=36 -o window.padding.x=0 -o window.padding.y=0 -e "$root/start" >"$root/log" 2>&1 &
fi
pid=$!
for ((i=0;i<150;i++)); do [[ -s $root/socket ]] && break; sleep .08; done
if [[ ! -s $root/socket ]]; then cat "$root/log"; exit 1; fi
export SRV_WORKSPACE_SOCKET=$(cat "$root/socket")
wid=$(xdotool search --pid "$pid" --onlyvisible | head -1)
xdotool windowfocus --sync "$wid"
eval "$(xdotool getwindowgeometry --shell "$wid")"
read -r rows cols <"$root/size"
mouse() { xdotool mousemove --window "$wid" "$((($1*2+1)*WIDTH/(2*cols)))" "$((($2*2+1)*HEIGHT/(2*rows)))"; sleep .08; }
state() { "$srv" ls; }
check() { for ((i=0;i<35;i++)); do if state | jq -e "$1" >/dev/null; then return; fi; sleep .04; done; echo "Failed: $1" >&2; state; exit 1; }
for n in 2 3 4; do "$srv" split -- "$root/probe"; done
check 'length==1 and (.[0].Panes|length)==4'
before=$(state); ids=$(jq -c '[.[].Panes[].PID]|sort' <<<"$before")
w=$(jq '.[0].Panes[0].Width' <<<"$before")
h=$(jq '.[0].Panes[0].Height' <<<"$before")
mouse "$w" 5; xdotool mousedown 1; mouse "$((w+9))" 5; xdotool mouseup 1
check ".[0].Panes[0].Width >= $((w+5))"
mouse 6 "$((h+1))"; xdotool mousedown 1; mouse 6 "$((h+4))"; xdotool mouseup 1
check ".[0].Panes[0].Height >= $((h+2))"
mouse 6 4; xdotool click 1
xdotool key alt+z; check '.[0].Zoom'; xdotool key alt+z; check '.[0].Zoom==false'
xdotool key shift+Return
first=$(jq '.[0].Panes[0].ID' <<<"$before")
sleep .2
LC_ALL=C grep -aFq $'\033[13;2u' "$root/input-$first"
LC_ALL=C grep -aFq $'\033[<0;7;4M' "$root/input-$first"
mouse 6 4; xdotool click 3; mouse 10 9; xdotool click 1
check 'length==2 and (.[1].Panes|length)==1'
mouse 6 4; xdotool click 3; mouse 10 9; xdotool click 1
mouse 10 5; check '.[0].Highlight==true'
xdotool click 1; check 'length==1 and (.[0].Panes|length)==4 and .[0].Highlight==false'
test "$ids" = "$(state | jq -c '[.[].Panes[].PID]|sort')"
for n in 5 6; do "$srv" split -- "$root/probe"; done
check 'length==1 and (.[0].Panes | length)==6 and ([.[0].Panes[].X]|unique|length)==3 and ([.[0].Panes[].Y]|unique|length)==2'
if [[ $host == kitty ]]; then grep -F '[✓] Kitty socket / JSON' "$root/doctor"; fi
echo "$host · 2×2 · drag X/Y · Alt+Z · CSI 13;2u · SGR mouse · detach/hover/merge · 3×2 · child PIDs $ids"

