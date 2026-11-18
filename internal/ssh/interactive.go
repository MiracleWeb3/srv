package ssh

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"strings"
)

type Job struct {
	Host, Dir, Name, Attach string
	Persistent              bool
	CreateDir               bool
	Args                    []string
}

func (j Job) Socket() string {
	if j.Attach != "" {
		return j.Attach
	}
	sum := sha256.Sum256([]byte(strings.Join([]string{j.Host, j.Name, j.Dir, strings.Join(j.Args, "\x00")}, "\x00")))
	return fmt.Sprintf("s-%x", sum[:10])
}
func (j Job) Local(bin string) []string {
	args := []string{bin, "run", "-host", j.Host, "-dir", j.Dir, "-name", j.Name}
	if j.CreateDir {
		args = append(args, "-mkdir")
	}
	if j.Persistent {
		args = append(args, "-persistent")
	}
	if j.Attach != "" {
		args = append(args, "-attach", j.Attach)
	}
	return append(append(args, "--"), j.Args...)
}

// The child runs inside the user's interactive login shell. Its first argument
// is the private dtach socket, or an empty string for a direct launch.
func (j Job) child() string {
	dir := command.Quote(j.Dir)
	switch {
	case j.Dir == "~" || j.Dir == "":
		dir = `"$HOME"`
	case strings.HasPrefix(j.Dir, "~/"):
		dir = `"$HOME"/` + command.Quote(j.Dir[2:])
	case !strings.HasPrefix(j.Dir, "/"):
		dir = `"$HOME"/` + dir
	}
	enter := "cd -- " + dir
	if j.CreateDir {
		enter = "mkdir -p -- " + dir + " && " + enter
	}
	script := `srv_socket=$1
if ! { ` + enter + `; }; then
  printf '%s\n' 'Папка недоступна. Открываю терминал в домашней папке.' >&2
  cd -- "$HOME"
  exec "$SHELL" -l
fi
if [ -n "$srv_socket" ]; then
  info=$(mktemp "${srv_socket}.info.XXXXXXXX") &&
    printf '%s\n' ` + command.Line(j.Name, j.Dir) + ` > "$info" &&
    mv -- "$info" "$srv_socket.info"
  trap 'rm -f -- "$srv_socket.info"' EXIT
fi
terminal() {
  if [ -z "$srv_socket" ]; then exec "$SHELL" -l; fi
  "$SHELL" -l
  exit $?
}
`
	if len(j.Args) == 0 {
		return script + "terminal"
	}
	return script + "set -- " + command.Line(j.Args...) + `
if ! command -v "$1" >/dev/null 2>&1; then
  printf 'Команда %s не найдена в PATH на %s. Открываю обычный терминал в выбранной папке...\n' "$1" ` + command.Quote(j.Host) + ` >&2
  terminal
fi
"$@"
result=$?
title=` + command.Quote(j.Host+" · "+j.Name) + `
if [ -z "$srv_socket" ] || [ -x "$srv_socket" ]; then
  printf '\033]99;f=c3J2;%s · exit %s\033\\' "$title" "$result"
else
  d=$HOME/.srv-dtach
  f=$(mktemp "$d/.event.XXXXXXXX") && { printf '%s · exit %s\n' "$title" "$result" > "$f"; mv -- "$f" "$d/done-${f##*.}"; }
fi
exit "$result"`
}

const prepareDtach = `install_dtach() (
  command -v apt-get >/dev/null 2>&1 || return 1
  if [ "$(id -u)" = 0 ]; then set -- apt-get
  elif command -v sudo >/dev/null 2>&1; then set -- sudo -n apt-get
  else return 1
  fi
  printf '%s\n' 'Загрузка dtach на сервер...' >&2
  export DEBIAN_FRONTEND=noninteractive
  "$@" update -qq </dev/null && "$@" install -y -qq dtach </dev/null
)
private_dir() {
  mkdir -p -m700 -- "$1" && [ ! -L "$1" ] && [ "$(stat -c %u:%a -- "$1")" = "$(id -u):700" ]
}
`

func (j Job) SSH() ([]string, error) { return j.transport("", "") }

var interactiveOptions = []string{"-oIPQoS=lowdelay", "-oTCPKeepAlive=yes", "-oServerAliveInterval=3", "-oServerAliveCountMax=2", "-oCompression=no", "-oConnectTimeout=6", "-oEscapeChar=none"}

func (j Job) transport(nonce, resume string) ([]string, error) {
	if !config.Alias.MatchString(j.Host) || !config.Valid(j.Name) || !config.Valid(j.Dir) || j.Attach != "" && !SocketID.MatchString(j.Attach) {
		return nil, errors.New("некорректное назначение SSH")
	}
	for _, a := range j.Args {
		if !config.Valid(a) {
			return nil, errors.New("некорректный argv")
		}
	}
	args := []string{"ssh"}
	args = append(args, interactiveOptions...)
	mark := func(value string) string {
		if nonce == "" {
			return ""
		}
		return "printf '\\033]777;srv-" + nonce + ";%s\\007' " + value + "\n"
	}
	socket := `"$HOME/.srv-dtach/` + j.Socket() + `"`
	// dtach switches its controlling tty to raw mode after attaching. Only then
	// may the client write offline input. The observer exists for this handshake.
	watch := ""
	if nonce != "" {
		watch = `sock=` + socket + `
owner=$$
(
  for delay in 0.05 0.1 0.25 0.5 1 2 3; do
    kill -0 "$owner" 2>/dev/null || break
    if [ -S "$sock" ] && [ -x "$sock" ]; then
      case " $(stty -a </dev/tty 2>/dev/null | tr ';' ' ') " in *" -icanon "*)
        identity=$(LC_ALL=C TZ=UTC0 stat -Lc '%d:%i:%w' -- "$sock" | sha256sum)
        ` + mark(`"dtach:${identity%% *}"`) + `
        break;;
      esac
    fi
    sleep "$delay"
  done
) &
`
	}
	if resume != "" {
		// A retry never bootstraps, creates a socket, or falls back to a shell.
		line := `sock=` + socket + `
id=$(LC_ALL=C TZ=UTC0 stat -Lc '%d:%i:%w' -- "$sock" 2>/dev/null | sha256sum)
if [ ! -S "$sock" ] || [ "${id%% *}" != ` + command.Quote(resume) + ` ]; then
  ` + mark("gone") + `exit 42
fi
` + watch + `exec dtach -a "$sock" -E -z -r winch`
		a := append([]string{"ssh"}, interactiveOptions...)
		return append(a, "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-tt", j.Host, "sh -c "+command.Quote(line)), nil
	}
	if nonce == "" && j.Attach == "" && len(j.Args) == 0 && !j.Persistent && !j.CreateDir && (j.Dir == "~" || j.Dir == "") {
		return append(args, j.Host), nil
	}
	// An attach target may disappear between listing it and pressing Enter.
	if j.Attach != "" {
		j.Args = nil
	}
	body := j.child()
	direct := mark("direct") + `exec "$SHELL" -lic ` + command.Quote(body) + ` srv ''`
	line := direct
	if j.Attach != "" {
		setup := mark("setup") + `socket="$HOME/.srv-dtach/` + j.Attach + `"
if [ -S "$socket" ] && command -v dtach >/dev/null; then
` + watch + `exec dtach -a "$socket" -E -z -r winch
fi
printf '%s\n' 'Фоновая сессия недоступна. Открываю обычный терминал.' >&2
` + direct
		line = `exec "$SHELL" -lic ` + command.Quote(setup)
	} else if j.Persistent {
		setup := mark("setup") + prepareDtach + `
if ! command -v dtach >/dev/null; then install_dtach || :; fi
d="$HOME/.srv-dtach"
if ! command -v dtach >/dev/null; then
  printf '%s\n' '[!] dtach не найден на сервере — запускаю сессию напрямую без фона' >&2
elif private_dir "$d"; then
  umask 077
  ` + watch + `exec dtach -A "$d/` + j.Socket() + `" -E -z -r winch "$SHELL" -lic ` + command.Quote(body) + ` srv "$d/` + j.Socket() + `"
else
  printf '%s\n' '[!] Личный каталог dtach недоступен — запускаю сессию напрямую без фона' >&2
fi
sleep 1
` + direct
		line = `exec "$SHELL" -lic ` + command.Quote(setup)
	}
	return append(args, "-t", j.Host, line), nil
}
