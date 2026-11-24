//go:build !windows

package web

import (
	"errors"
	"os"
	"os/exec"
	"sort"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"strings"
	"sync"
	"time"

	"golang.org/x/sys/unix"
)

type Launch struct {
	Host      string   `json:"host"`
	Dir       string   `json:"dir"`
	Agent     string   `json:"agent"`
	Cols      int      `json:"cols,omitempty"`
	Rows      int      `json:"rows,omitempty"`
	Args      []string `json:"args,omitempty"`
	CreateDir bool     `json:"create_dir,omitempty"`
}

type desktopLaunch struct {
	Launch
	Args      []string `json:"args,omitempty"`
	CreateDir bool     `json:"create_dir"`
}
type Info struct {
	Launch
	ID            string   `json:"id"`
	Worker        string   `json:"worker,omitempty"`
	Started       int64    `json:"started"`
	Updated       int64    `json:"updated"`
	Exited        bool     `json:"exited"`
	Shell         bool     `json:"shell"`
	Shared        bool     `json:"shared"`
	ReadOnly      bool     `json:"read_only,omitempty"`
	CanShare      bool     `json:"can_share,omitempty"`
	ShareReadOnly bool     `json:"share_read_only,omitempty"`
	Preview       []string `json:"preview,omitempty"`
	Waiting       bool     `json:"waiting,omitempty"`
	Revision      string   `json:"revision"`
}

var errSessionLimit = errors.New("достигнут лимит сессий для этого пользователя")
type hub struct {
	mu       sync.Mutex
	sessions map[string]*session
	agents   []agents.Agent
	hosts    map[string][]string
}

func newHub(c config.Config) *hub {
	h := &hub{sessions: map[string]*session{}, hosts: map[string][]string{"local": {"~"}}, agents: agents.Defaults()}
	for _, srv := range c.Servers {
		paths := []string{"~"}
		seen := map[string]bool{"~": true}
		for _, dir := range srv.Hidden {
			seen[dir] = true
		}
		all := append([]string{}, srv.Pinned...)
		for _, p := range srv.Repos() {
			all = append(all, p.Dir)
		}
		for _, p := range all {
			if !seen[p] {
				paths = append(paths, p)
				seen[p] = true
			}
		}
		h.hosts[srv.Host] = paths
	}
	for _, p := range c.Presets {
		if len(p.Command) == 0 {
			continue
		}
		a := agents.Agent{ID: p.Name, Name: p.Name, Command: p.Command}
		if base, ok := agents.Lookup(p.Name); ok {
			for i := range h.agents {
				if h.agents[i].ID == base.ID {
					a.ID = base.ID
					h.agents[i] = a
					break
				}
			}
		} else {
			h.agents = append(h.agents, a)
		}
	}
	return h
}
func (h *hub) command(l Launch, desktop *desktopLaunch) (*exec.Cmd, error) {
	return h.commandWithPolicy(l, desktop, false, false)
}
func (h *hub) commandWithPolicy(l Launch, desktop *desktopLaunch, noShell, strictDir bool) (*exec.Cmd, error) {
	if _, ok := h.hosts[l.Host]; !ok {
		return nil, errors.New("неизвестный сервер")
	}
	if l.Dir == "" || len(l.Dir) > 4096 || !config.Valid(l.Dir) {
		return nil, errors.New("неверный путь проекта")
	}
	var argv []string
	createDir := "yes"
	if desktop != nil {
		if l.Host != "local" || l.Agent == "" || len(l.Agent) > 256 || !config.Valid(l.Agent) {
			return nil, errors.New("неверное имя или хост сессии")
		}
		argv = desktop.Args
		if !desktop.CreateDir {
			createDir = "no"
		}
	} else {
		for _, a := range h.agents {
			if strings.EqualFold(a.ID, l.Agent) || strings.EqualFold(a.Name, l.Agent) {
				argv = a.Command
				break
			}
		}
		if len(argv) == 0 && !strings.EqualFold(l.Agent, "shell") {
			return nil, errors.New("неизвестный агент")
		}
	}
	for _, arg := range argv {
		if strings.ContainsRune(arg, 0) {
			return nil, errors.New("неверный аргумент команды")
		}
	}
	// Paths and arguments are data, including for the remote login shell.
	program := `case "$1" in '~') dir=$HOME;; '~/'*) dir=$HOME/${1#??};; /*) dir=$1;; *) dir=$HOME/$1;; esac
create_dir=$2
desktop=$3
shift 3
(umask 077; mkdir -p -- "$HOME/.omx/instances")
if [ "$create_dir" = yes ]; then mkdir -p -- "$dir" || exit 1; fi
if ! cd -- "$dir"; then
  if [ "$desktop" != yes ] || [ "${SRV_STRICT_DIR:-}" = 1 ]; then exit 1; fi
  printf '%s\n' 'Папка недоступна. Открываю терминал в домашней папке.' >&2
  cd -- "$HOME" || exit 1
fi
dir=$PWD
finish_shell() {
  cd -- "$dir" || exit 1
  # A crashed full-screen agent can leave the tty raw, cursor hidden, or
  # output parked in an open synchronized-update transaction.
  stty sane 2>/dev/null || :
  printf '\033[?2026l\033[?1049l\033[?1047l\033[?47l\033[?1000l\033[?1002l\033[?1003l\033[?1006l\033[?2004l\033[=0u\033[0m\033[?7h\033[?25h'
  printf '\033]777;srv-shell\007'
  exec "$SHELL" -il
}
run_agent() {
if ! command -v "$1" >/dev/null 2>&1; then
  printf 'Команда %s не найдена в PATH\n' "$1" >&2
  return 127
fi
if [ -n "${SRV_JCODE_SOCKET:-}" ] && [ "$#" = 1 ] && [ "$1" = jcode ]; then
  jcode --socket "$SRV_JCODE_SOCKET" serve </dev/null >/dev/null 2>&1 &
  server_pid=$!
  i=0
  while [ ! -S "$SRV_JCODE_SOCKET" ]; do
    if ! kill -0 "$server_pid" 2>/dev/null || [ "$i" -ge 160 ]; then
      printf 'Сервер jcode не открыл сокет своей сессии\n' >&2; return 1
    fi
    i=$((i+1)); sleep .05
  done
  jcode --socket "$SRV_JCODE_SOCKET" --remote-working-dir "$PWD"
  result=$?
  kill "$server_pid" 2>/dev/null || :
  return "$result"
fi
"$@"
}
if [ "$#" -gt 0 ]; then
  # Keep the launcher alive when the foreground agent receives Ctrl+C.
  trap ':' INT
  if run_agent "$@"; then result=0; else result=$?; fi
  trap - INT
  if [ "$desktop" = yes ] || [ "${SRV_NO_FALLBACK_SHELL:-}" = 1 ]; then exit "$result"; fi
fi
if [ "${SRV_NO_FALLBACK_SHELL:-}" = 1 ]; then exit 1; fi
finish_shell`
	desktopMode := "no"
	if desktop != nil {
		desktopMode = "yes"
	}
	args := append([]string{"-lic", program, "srv", l.Dir, createDir, desktopMode}, argv...)
	var cmd *exec.Cmd
	if l.Host == "local" {
		cmd = exec.Command(loginShell(), args...)
	} else {
		cmd = exec.Command("ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oConnectTimeout=8", "-tt", l.Host, `exec "$SHELL" `+command.Line(args...))
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return nil, err
	}
	cmd.Dir = home
	cmd.Env = append(os.Environ(), "SHELL="+loginShell(), "TERM=xterm-256color", "COLORTERM=truecolor", "SSH_AUTH_SOCK="+agentSocket())
	if noShell {
		cmd.Env = append(cmd.Env, "SRV_NO_FALLBACK_SHELL=1")
	}
	if strictDir {
		cmd.Env = append(cmd.Env, "SRV_STRICT_DIR=1")
	}
	return cmd, nil
}
func (h *hub) start(l Launch) (*session, error) {
	return h.startSession(l, nil)
}
func (h *hub) startSession(l Launch, desktop *desktopLaunch) (*session, error) {
	return h.startOwned(l, desktop, "")
}
func (h *hub) startOwned(l Launch, desktop *desktopLaunch, owner string) (*session, error) {
	return h.startPolicy(l, desktop, owner, false, false, 0)
}
func (h *hub) startPolicy(l Launch, desktop *desktopLaunch, owner string, noShell, strictDir bool, maxSessions int) (*session, error) {
	if l.Dir == "" {
		l.Dir = "~"
	}
	if l.Cols == 0 {
		l.Cols = 90
	}
	if l.Rows == 0 {
		l.Rows = 26
	}
	if l.Cols < 20 || l.Cols > 240 || l.Rows < 6 || l.Rows > 240 {
		return nil, errors.New("неверный размер PTY")
	}
	cmd, e := h.commandWithPolicy(l, desktop, noShell, strictDir)
	if e != nil {
		return nil, e
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.sessions) >= 24 {
		return nil, errors.New("достигнут лимит сессий, закройте завершённую")
	}
	if maxSessions > 0 {
		owned := 0
		for _, existing := range h.sessions {
			if existing.owner == owner && !existing.status().Exited {
				owned++
			}
		}
		if owned >= maxSessions {
			return nil, errSessionLimit
		}
	}
	infoLaunch := l
	infoLaunch.Args = nil
	infoLaunch.CreateDir = false
	s, e := spawn(infoLaunch, cmd)
	if e == nil {
		s.desktop = desktop
		s.owner = owner
		s.noShell = noShell
		s.strictDir = strictDir
		h.sessions[s.info.ID] = s
		go h.forgetFinished(s.info.ID, s)
	}
	return s, e
}

func (h *hub) changeAgent(old *session, shell bool) (*session, error) {
	return h.changeAgentWithPolicy(old, shell, old.noShell && !shell)
}
func (h *hub) changeAgentWithPolicy(old *session, shell, noShell bool) (*session, error) {
	h.mu.Lock()
	defer h.mu.Unlock()
	info := old.status()
	if h.sessions[info.ID] != old {
		return nil, errors.New("сессия уже изменилась")
	}
	launch, desktop := info.Launch, old.desktop
	if shell {
		launch.Agent, desktop = "shell", nil
	}
	noShell = noShell && !shell
	cmd, err := h.commandWithPolicy(launch, desktop, noShell, old.strictDir)
	if err != nil {
		return nil, err
	}
	next, err := spawnWithID(launch, cmd, info.ID)
	if err != nil {
		return nil, err
	}
	next.desktop, next.owner = old.desktop, old.owner
	next.noShell, next.strictDir = noShell, old.strictDir
	next.mu.Lock()
	next.info.Agent, next.info.Shared, next.info.Started = info.Agent, info.Shared, info.Started
	next.mu.Unlock()
	h.sessions[info.ID] = next
	go h.forgetFinished(info.ID, next)
	if !info.Shell && !info.Exited {
		old.interruptForeground()
	}
	old.terminate()
	return next, nil
}

func (h *hub) forgetFinished(id string, s *session) {
	<-s.done
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.sessions[id] == s {
		delete(h.sessions, id)
	}
}
func (s *session) interruptForeground() {
	s.procMu.Lock()
	interrupted := false
	if !s.finished {
		if group, err := unix.IoctlGetInt(int(s.file.Fd()), unix.TIOCGPGRP); err == nil && group > 0 {
			if sid, err := unix.Getsid(group); err == nil && sid == s.cmd.Process.Pid {
				interrupted = unix.Kill(-group, unix.SIGINT) == nil
			}
		}
	}
	s.procMu.Unlock()
	if interrupted {
		time.Sleep(120 * time.Millisecond)
	}
}

func (h *hub) setVisibility(p *session, shared bool) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	p.mu.Lock()
	defer p.mu.Unlock()
	if h.sessions[p.info.ID] != p {
		return false
	}
	p.info.Shared = shared
	p.signal()
	return true
}
func (h *hub) list() []Info {
	h.mu.Lock()
	defer h.mu.Unlock()
	out := []Info{}
	for _, s := range h.sessions {
		if info := s.status(); !info.Exited {
			out = append(out, info)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Started < out[j].Started })
	return out
}
func (h *hub) get(id string) *session { h.mu.Lock(); defer h.mu.Unlock(); return h.sessions[id] }
func (h *hub) remove(id string) *session {
	h.mu.Lock()
	s := h.sessions[id]
	delete(h.sessions, id)
	h.mu.Unlock()
	if s != nil {
		s.terminate()
	}
	return s
}
