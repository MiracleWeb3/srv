#!/usr/bin/env bash
# Run in a private X server, e.g. xvfb-run -a tests/workspace-x11.sh alacritty.
set -euo pipefail
host=${1:-alacritty}; srv=${SRV_BIN:-$HOME/.local/bin/srv}
root=$(mktemp -d); pid=
cleanup() { if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; fi; rm -rf "$root"; }
trap cleanup EXIT
trap 'echo "GUI check failed at line $LINENO in $host" >&2; cat "$root/log" >&2; if [[ -f $root/doctor ]]; then cat "$root/doctor" >&2; fi' ERR
export QA_DIR=$root SRV_BIN=$srv
export XDG_RUNTIME_DIR=$root/runtime
mkdir -m700 "$XDG_RUNTIME_DIR"
unset SRV_WORKSPACE_SOCKET WAYLAND_DISPLAY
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
exec "$SRV_BIN" start -- "$QA_DIR/probe"
START
chmod +x "$root/probe" "$root/start"
title="srv-x11-$host-$$"
case $host in
  alacritty) alacritty --config-file "${XDG_CONFIG_HOME:-$HOME/.config}/alacritty/alacritty.toml" --title "$title" -o window.dimensions.columns=100 -o window.dimensions.lines=36 -o window.padding.x=0 -o window.padding.y=0 -e "$root/start" >"$root/log" 2>&1 &;;
  wezterm) wezterm --config-file "$SRV_WEZTERM_PROFILE" --config initial_cols=100 --config initial_rows=36 --config "window_padding={left=0,right=0,top=0,bottom=0}" start --always-new-process -- "$root/start" >"$root/log" 2>&1 &;;
  *) exit 2;;
esac
pid=$!
for ((i=0;i<150;i++)); do [[ -s $root/socket ]] && break; sleep .08; done
if [[ ! -s $root/socket ]]; then cat "$root/log"; exit 1; fi
export SRV_WORKSPACE_SOCKET=$(cat "$root/socket")
if [[ $host == wezterm ]]; then
  wid=$(xdotool search --sync --onlyvisible --class wezterm | head -1)
else
  wid=$(xdotool search --pid "$pid" --onlyvisible | head -1)
fi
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
by=$(jq '.[0].Panes[0].Y + .[0].Panes[0].Height' <<<"$before")
mouse "$w" 5; xdotool mousedown 1; mouse "$((w+9))" 5; xdotool mouseup 1
check ".[0].Panes[0].Width >= $((w+5))"
mouse 6 "$by"; xdotool mousedown 1; mouse 6 "$((by+3))"; xdotool mouseup 1
check ".[0].Panes[0].Height >= $((h+2))"
mouse 6 5; xdotool click 1
xdotool key alt+z; check '.[0].Zoom'; xdotool key alt+z; check '.[0].Zoom==false'
xdotool key shift+Return ctrl+Return ctrl+c
first=$(jq '.[0].Panes[0].ID' <<<"$before")
sleep .2
python3 - "$root/input-$first" <<'PY_CHECK'
import pathlib,sys
data=pathlib.Path(sys.argv[1]).read_bytes()
assert b'\x1b\r\x1b\r\x03' in data, repr(data)
PY_CHECK
LC_ALL=C grep -aFq $'\033[<0;7;3M' "$root/input-$first"
mouse 6 5; xdotool click 3; xdotool key j j j j Return
check 'length==2 and (.[1].Panes|length)==1'
mouse 6 5; xdotool click 3; xdotool key j j j j Return
check '.[0].Highlight==true'
xdotool key Return; check 'length==1 and (.[0].Panes|length)==4 and .[0].Highlight==false'
test "$ids" = "$(state | jq -c '[.[].Panes[].PID]|sort')"
for n in 5 6; do "$srv" split -- "$root/probe"; done
check 'length==1 and (.[0].Panes | length)==6 and ([.[0].Panes[].X]|unique|length)==3 and ([.[0].Panes[].Y]|unique|length)==2'
cat > "$root/selection" <<'PROBE'
#!/bin/sh
trap 'printf interrupted > "$QA_DIR/interrupt"' INT
printf 'SelectThis\r\n'
printf 'DoNotCopyThisLine\r\n'
while :; do IFS= read -r line || :; done
PROBE
chmod +x "$root/selection"
"$srv" tab -- "$root/selection"
check 'length==2'
sleep .25
mouse 0 3; xdotool mousedown 1; mouse 9 3; xdotool mouseup 1
if [[ ${SRV_COPY_MODE:-auto} == key ]]; then xdotool key ctrl+shift+c; fi
for ((i=0;i<30;i++)); do
  if [[ $(timeout 0.3 xclip -selection clipboard -o 2>/dev/null || :) == SelectThis ]]; then break; fi
  sleep .06
done
test "$(timeout 1 xclip -selection clipboard -o)" = SelectThis
printf sentinel | xclip -selection clipboard -i
sleep 2.2
mouse "$((cols-8))" 0; xdotool click 1
for ((i=0;i<30;i++)); do
  if [[ $(timeout 0.3 xclip -selection clipboard -o 2>/dev/null || :) == SelectThis ]]; then break; fi
  sleep .06
done
test "$(timeout 1 xclip -selection clipboard -o)" = SelectThis
if python3 -c 'import tkinter' 2>/dev/null; then
  python3 - "$root/pasted" <<'PY_PASTE' &
import pathlib, sys, tkinter as tk
root = tk.Tk()
root.title("srv-clipboard-paste-target")
target = tk.Entry(root)
target.pack()
target.focus_set()
def report():
    pathlib.Path(sys.argv[1]).write_text(target.get())
    root.destroy()
target.bind("<<Paste>>", lambda event: root.after(80, report))
root.after(2500, root.destroy)
root.mainloop()
PY_PASTE
  paste_pid=$!
  for ((i=0;i<30;i++)); do
    paste_window=$(xdotool search --onlyvisible --name '^srv-clipboard-paste-target$' | head -1 || :)
    [[ -n $paste_window ]] && break
    sleep .05
  done
  xdotool windowfocus --sync "$paste_window"
  xdotool key ctrl+v
  wait "$paste_pid"
  test "$(cat "$root/pasted")" = SelectThis
  xdotool windowfocus --sync "$wid"
fi
xdotool key ctrl+c
for ((i=0;i<30;i++)); do [[ -s $root/interrupt ]] && break; sleep .05; done
test "$(cat "$root/interrupt")" = interrupted
echo "$host · 2×2 · drag X/Y · Alt+Z · Shift/Ctrl+Enter · Ctrl+C · SGR mouse · detach/hover/merge · 3×2 · child PIDs $ids"

cat > "$root/history" <<'PROBE'
#!/bin/sh
awk 'BEGIN { for (i = 1; i <= 5100; i++) printf "│ \033[32mстрока %04d\033[0m │\n", i }'
printf 'READY FOR COPY\n'
touch "$QA_DIR/history-ready"
exec cat
PROBE
chmod +x "$root/history"
"$srv" tab -- "$root/history"
for ((i=0;i<40;i++)); do [[ -f $root/history-ready ]] && break; sleep .05; done
test -f "$root/history-ready"
# The producer can finish before the mux has consumed the last PTY chunks.
python3 - "$(state | jq 'map(select(.Active))[0].Panes[0].ID')" <<'PY_CHECK'
import json, os, socket, sys, time
request = json.dumps({"Op": "screen", "ID": int(sys.argv[1])}).encode() + b"\n"
deadline = time.monotonic() + 6
while time.monotonic() < deadline:
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(2)
        client.connect(os.environ["SRV_WORKSPACE_SOCKET"])
        client.sendall(request)
        screen = json.load(client.makefile()).get("Text", "")
    if "READY FOR COPY" in screen:
        break
    time.sleep(.04)
else:
    raise AssertionError("PTY did not finish ingesting the history fixture")
PY_CHECK
read_clipboard() { timeout 1 xclip -selection clipboard -o > "$root/copied" 2>/dev/null || :; }
full_copy() {
  for ((i=0;i<40;i++)); do
    read_clipboard
    if grep -Fq 'READY FOR COPY' "$root/copied"; then break; fi
    sleep .06
  done
  grep -Fq 'строка 0100' "$root/copied"
  grep -Fq 'строка 5100' "$root/copied"
  test "$(wc -l < "$root/copied")" -ge 5000
  ! grep -q $'\033\|│' "$root/copied"
}
xdotool key alt+c
full_copy
printf sentinel | xclip -selection clipboard -i
sleep 2.2
mouse "$((cols-8))" 0; xdotool click 1
sleep .3
read_clipboard
test "$(cat "$root/copied")" = sentinel
mouse 12 "$((rows-2))"; xdotool mousedown 1; mouse 0 1; sleep .65; xdotool mouseup 1
for ((i=0;i<40;i++)); do
  read_clipboard
  if grep -Fq '│ строка ' "$root/copied" && ! grep -Fq 'READY FOR COPY' "$root/copied"; then break; fi
  sleep .05
done
test "$(wc -l < "$root/copied")" -gt "$rows"
echo "$host · Alt+C copies 5000+ rows · top-bar copy leaves the clipboard alone without a selection · selection autoscroll and auto-copy"

cat > "$root/paste-agent" <<'PROBE'
#!/bin/sh
stty raw -echo
printf '\033[?2004h\033[>1u'
touch "$QA_DIR/paste-agent-ready"
exec cat > "$QA_DIR/paste-agent-input"
PROBE
chmod +x "$root/paste-agent"
"$srv" tab -- "$root/paste-agent"
for ((i=0;i<40;i++)); do [[ -f $root/paste-agent-ready ]] && break; sleep .05; done
printf 'Первая строка\nsecond line' | xclip -selection clipboard -t UTF8_STRING -i
printf 'wrong primary' | xclip -selection primary -t UTF8_STRING -i
xdotool key ctrl+v
for ((i=0;i<40;i++)); do [[ -s $root/paste-agent-input ]] && break; sleep .05; done
python3 - "$root/paste-agent-input" <<'PY_CHECK'
import pathlib,sys
data=pathlib.Path(sys.argv[1]).read_bytes()
expected='\x1b[200~Первая строка\nsecond line\x1b[201~'.encode()
assert data==expected,repr(data)
PY_CHECK
echo "$host · selection confirmed and pasted into a separate X11 app · Ctrl+V delivers bracketed clipboard text to the PTY"
