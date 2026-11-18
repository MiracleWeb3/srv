#!/usr/bin/env bash
# Run under an isolated X server: xvfb-run -a tests/overlay-x11.sh kitty|alacritty.
set -euo pipefail
host=${1:?specify kitty or alacritty}
repo=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d)
pid=; clip=
cleanup(){
  if [[ -n $clip ]]; then kill "$clip" 2>/dev/null || :; fi
  if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; fi
  rm -rf "$root"
}
trap cleanup EXIT
trap 'echo "overlay check failed at line $LINENO ($host)" >&2; cat "$root/log" >&2 || :' ERR
export QA_DIR=$root SRV_BIN=${SRV_BIN:-$HOME/.local/bin/srv}
alacritty_conf=${XDG_CONFIG_HOME:-$HOME/.config}/alacritty/alacritty.toml
export XDG_CONFIG_HOME=$root/config XDG_RUNTIME_DIR=$root/runtime
mkdir -p -m700 "$XDG_CONFIG_HOME/srv" "$XDG_RUNTIME_DIR"
unset SRV_WORKSPACE_SOCKET KITTY_LISTEN_ON WAYLAND_DISPLAY
cat > "$XDG_CONFIG_HOME/srv/config.yaml" <<'CONF'
servers:
  - {host: 127.0.0.99, color: "#cba6f7"}
presets:
  - {name: Shell}
CONF
(cd "$repo" && go build -o "$root/editor" ./tests/testdata/editor)
cat > "$root/start" <<'START'
#!/bin/sh
unset KITTY_LISTEN_ON
stty size > "$QA_DIR/size"
exec "$SRV_BIN" start -- "$QA_DIR/editor" Alpha
START
chmod +x "$root/start"
case $host in
 kitty) kitty --config "$repo/srv-ux.conf" -o remember_window_size=no -o initial_window_width=120c -o initial_window_height=42c -o window_padding_width=0 -o tab_bar_min_tabs=2 "$root/start" >"$root/log" 2>&1 &;;
 alacritty) alacritty --config-file "$alacritty_conf" -o window.dimensions.columns=120 -o window.dimensions.lines=42 -o window.padding.x=0 -o window.padding.y=0 -o window.opacity=1.0 -e "$root/start" >"$root/log" 2>&1 &;;
 *) exit 2;;
esac
pid=$!
for ((i=0;i<120;i++)); do [[ -s $root/socket ]] && break; sleep .08; done
export SRV_WORKSPACE_SOCKET=$(cat "$root/socket")
wid=$(xdotool search --onlyvisible --pid "$pid" | head -1)
xdotool windowfocus --sync "$wid"
eval "$(xdotool getwindowgeometry --shell "$wid")"
read -r rows cols < "$root/size"
for name in Beta Gamma Delta; do "$SRV_BIN" split -- "$root/editor" "$name"; done
state=$("$SRV_BIN" ls); jq -e 'length==1 and (.[0].Panes|length)==4' <<<"$state" >/dev/null
# Sample the colored header of both top panes and footer of both bottom panes.
points=()
while read -r x y; do
  points+=("$(($(($x*2+1))*WIDTH/(2*cols))),$(($(($y*2+1))*HEIGHT/(2*rows)))")
done < <(jq -r '.[0].Panes[]|[.X+1,(if .Y==1 then .Y else .Y+.Height-1 end)]|@tsv' <<<"$state")
capture(){ import -silent -window "$wid" "PNG24:$root/view.png"; }
verify_strips(){
 local expected=$1 format='' observed
 for point in "${points[@]}"; do format+="%[hex:p{$point}] "; done
 for ((i=0;i<30;i++)); do
   capture; observed=$(convert "$root/view.png" -format "$format" info:)
   if [[ ${observed^^} == "$expected $expected $expected $expected " ]]; then return; fi
   sleep .08
 done
 echo "expected four $expected strips; observed $observed" >&2
 return 1
}
verify_strips 5484AC
xdotool key alt+s
verify_strips 39516D
# A running editor in the bottom left continues ticking behind the modal.
footer_hash(){ convert "$root/view.png" -crop "$((25*WIDTH/cols))x$((HEIGHT/rows))+$((5*WIDTH/cols))+$(((rows-1)*HEIGHT/rows))" +repage -format '%#' info:; }
before=$(footer_hash); sleep .55; capture; test "$before" != "$(footer_hash)"
if [[ -n ${SRV_OVERLAY_PNG:-} ]]; then cp "$root/view.png" "$SRV_OVERLAY_PNG"; fi
# Both the keyboard and the SRV button toggle the same modal.
xdotool key alt+s; verify_strips 5484AC
xdotool mousemove --window "$wid" "$((3*WIDTH/cols))" "$((HEIGHT/(2*rows)))" click 1
verify_strips 39516D
xdotool key Escape; verify_strips 5484AC
test "$state" = "$("$SRV_BIN" ls)"
printf 'line one\nline two' >"$root/expected"
xclip -selection clipboard -t UTF8_STRING -i -quiet <"$root/expected" >/dev/null 2>&1 & clip=$!
sleep .15; xdotool key ctrl+shift+v
for ((i=0;i<35;i++)); do [[ -f $root/Delta.paste ]] && break; sleep .08; done
cmp "$root/expected" "$root/Delta.paste"
echo "$host · 4 live Bubble Tea editors · modal by keyboard and mouse · dim/live/restore pixels · same PIDs and sizes · multiline bracketed paste"
