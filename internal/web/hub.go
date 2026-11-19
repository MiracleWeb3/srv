package web

import (
	"errors"
	"os"
	"os/exec"
	"sort"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"sync"
)

type Launch struct {
	Host  string `json:"host"`
	Dir   string `json:"dir"`
	Agent string `json:"agent"`
	Cols  int    `json:"cols,omitempty"`
	Rows  int    `json:"rows,omitempty"`
}
type Info struct {
	Launch
	ID      string `json:"id"`
	Started int64  `json:"started"`
	Updated int64  `json:"updated"`
	Exited  bool   `json:"exited"`
}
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
func (h *hub) command(l Launch) (*exec.Cmd, error) {
	if _, ok := h.hosts[l.Host]; !ok {
		return nil, errors.New("неизвестный сервер")
	}
	if l.Dir == "" || len(l.Dir) > 4096 || !config.Valid(l.Dir) {
		return nil, errors.New("неверный путь проекта")
	}
	var argv []string
	for _, a := range h.agents {
		if a.ID == l.Agent || a.Name == l.Agent {
			argv = a.Command
			break
		}
	}
	if len(argv) == 0 {
		return nil, errors.New("неизвестный агент")
	}
	// Paths and arguments are data, including for the remote login shell.
	program := `case "$1" in '~') dir=$HOME;; '~/'*) dir=$HOME/${1#??};; /*) dir=$1;; *) dir=$HOME/$1;; esac
shift
mkdir -p -- "$dir" && cd -- "$dir" || exit 1
if ! command -v "$1" >/dev/null 2>&1; then printf 'Команда %s не найдена в PATH\n' "$1" >&2; exit 127; fi
if [ -n "${SRV_JCODE_SOCKET:-}" ] && [ "$#" = 1 ] && [ "$1" = jcode ]; then
  jcode --socket "$SRV_JCODE_SOCKET" serve </dev/null >/dev/null 2>&1 &
  server_pid=$!
  i=0
  while [ ! -S "$SRV_JCODE_SOCKET" ]; do
    if ! kill -0 "$server_pid" 2>/dev/null || [ "$i" -ge 160 ]; then
      printf 'Сервер jcode не открыл сокет своей сессии\n' >&2; exit 1
    fi
    i=$((i+1)); sleep .05
  done
  exec jcode --socket "$SRV_JCODE_SOCKET" --remote-working-dir "$PWD"
fi
exec "$@"`
	args := append([]string{"-lic", program, "srv", l.Dir}, argv...)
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
	cmd.Env = append(os.Environ(), "TERM=xterm-256color", "COLORTERM=truecolor", "SSH_AUTH_SOCK="+agentSocket())
	return cmd, nil
}
func (h *hub) start(l Launch) (*session, error) {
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
	cmd, e := h.command(l)
	if e != nil {
		return nil, e
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.sessions) >= 24 {
		return nil, errors.New("достигнут лимит сессий, закройте завершённую")
	}
	s, e := spawn(l, cmd)
	if e == nil {
		h.sessions[s.info.ID] = s
	}
	return s, e
}
func (h *hub) list() []Info {
	h.mu.Lock()
	defer h.mu.Unlock()
	out := []Info{}
	for _, s := range h.sessions {
		out = append(out, s.status())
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
