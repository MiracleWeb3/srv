//go:build !windows

package web

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"sort"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"golang.org/x/sys/unix"
)

// WorktreeSpec requests an atomic `git worktree add` before launching the session.
type WorktreeSpec struct {
	Repo   string `json:"repo"`
	Branch string `json:"branch"`
	Base   string `json:"base,omitempty"`
	Path   string `json:"path,omitempty"`
}

type Launch struct {
	Host      string        `json:"host"`
	Dir       string        `json:"dir"`
	Agent     string        `json:"agent"`
	Name      string        `json:"name,omitempty"`
	Cols      int           `json:"cols,omitempty"`
	Rows      int           `json:"rows,omitempty"`
	Args      []string      `json:"args,omitempty"`
	CreateDir bool          `json:"create_dir,omitempty"`
	Model     string        `json:"model,omitempty"`
	Effort    string        `json:"effort,omitempty"`
	AutoTrust bool          `json:"auto_trust,omitempty"`
	Prompt    string        `json:"prompt,omitempty"`
	Worktree  *WorktreeSpec `json:"worktree,omitempty"`
}

func validateSessionName(raw string) (string, error) {
	name := strings.TrimSpace(raw)
	if utf8.RuneCountInString(name) > 80 || !config.Valid(name) {
		return "", errors.New("session name: up to 80 characters without control characters")
	}
	return name, nil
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

var errSessionLimit = errors.New("session limit reached for this user")
type hub struct {
	mu       sync.Mutex
	sessions map[string]*session
	agents   []agents.Agent
	hosts    map[string][]string
	uploads  map[string]*chunkedUpload
	p2p      *quicDataPlane
	onChange func()
}

func newHub(c config.Config) *hub {
	h := &hub{
		sessions: map[string]*session{},
		hosts:    map[string][]string{"local": {"~"}},
		agents:   agents.Defaults(),
		uploads:  map[string]*chunkedUpload{},
	}
	h.p2p = newQuicDataPlane(h)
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
	return h.commandWithPolicy(l, desktop, false, false, false, nil)
}
func (h *hub) commandWithPolicy(l Launch, desktop *desktopLaunch, noShell, exitOnAgent, strictDir bool, isolatedAgents []string) (*exec.Cmd, error) {
	if _, ok := h.hosts[l.Host]; !ok {
		return nil, errors.New("unknown server")
	}
	if l.Dir == "" || len(l.Dir) > 4096 || !config.Valid(l.Dir) {
		return nil, errors.New("invalid project path")
	}
	var argv []string
	createDir := "yes"
	if desktop != nil {
		if l.Host != "local" || l.Agent == "" || len(l.Agent) > 256 || !config.Valid(l.Agent) {
			return nil, errors.New("invalid session name or host")
		}
		argv = desktop.Args
		if !desktop.CreateDir {
			createDir = "no"
		}
	} else {
		for _, a := range h.agents {
			if strings.EqualFold(a.ID, l.Agent) || strings.EqualFold(a.Name, l.Agent) {
				argv = slices.Clone(a.Command)
				break
			}
		}
		if len(argv) == 0 && !strings.EqualFold(l.Agent, "shell") {
			return nil, errors.New("unknown agent")
		}
		argv, _ = applyAgentLaunchOptions(l.Agent, argv, l.Model, l.Effort, l.Prompt)
	}
	for _, arg := range argv {
		if strings.ContainsRune(arg, 0) {
			return nil, errors.New("invalid command argument")
		}
	}
	// Paths and arguments are data, including for the remote login shell.
	program := `case "$1" in '~') dir=$HOME;; '~/'*) dir=$HOME/${1#??};; /*) dir=$1;; *) dir=$HOME/$1;; esac
create_dir=$2
desktop=$3
shift 3
if [ -n "${SRV_TOOLS_BIN:-}" ] && [ -d "$SRV_TOOLS_BIN" ]; then
  case ":$PATH:" in *":$SRV_TOOLS_BIN:"*) ;; *) PATH="$SRV_TOOLS_BIN:$PATH"; export PATH;; esac
fi
(umask 077; mkdir -p -- "$HOME/.omx/instances")
if [ "$create_dir" = yes ]; then mkdir -p -- "$dir" || exit 1; fi
if ! cd -- "$dir"; then
  if [ "$desktop" != yes ] || [ "${SRV_STRICT_DIR:-}" = 1 ]; then exit 1; fi
  printf '%s\n' 'Directory unavailable. Opening terminal in home directory.' >&2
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
  printf 'Command %s not found in PATH\n' "$1" >&2
  return 127
fi
if [ -n "${SRV_JCODE_SOCKET:-}" ] && [ "$#" = 1 ] && [ "$1" = jcode ]; then
  jcode --socket "$SRV_JCODE_SOCKET" serve </dev/null >/dev/null 2>&1 &
  server_pid=$!
  i=0
  while [ ! -S "$SRV_JCODE_SOCKET" ]; do
    if ! kill -0 "$server_pid" 2>/dev/null || [ "$i" -ge 160 ]; then
      printf 'jcode server did not open its session socket\n' >&2; return 1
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
	if l.Host == "local" && os.Geteuid() == 0 {
		// srv-personal.service runs with UMask=0077 for daemon sockets; restore 022 so global npm/claude updates stay readable by workers.
		program = "case \"$(umask)\" in 077|0077) umask 022;; esac\n" + program
	}
	desktopMode := "no"
	if desktop != nil || exitOnAgent {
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
	if os.Getenv("SRV_PTY_CGROUP") == "1" && os.Geteuid() != 0 {
		cmd.Env = applySharedToolEnv(cmd.Env, isolatedAgents, ownerToolsHome)
	}
	if noShell {
		cmd.Env = append(cmd.Env, "SRV_NO_FALLBACK_SHELL=1")
	}
	if strictDir {
		cmd.Env = append(cmd.Env, "SRV_STRICT_DIR=1")
	}
	return cmd, nil
}

func isAgentIsolated(isolated []string, names ...string) bool {
	for _, iso := range isolated {
		for _, name := range names {
			if strings.EqualFold(iso, name) {
				return true
			}
		}
	}
	return false
}

func applySharedToolEnv(env, isolatedAgents []string, ownerHome string) []string {
	filtered := make([]string, 0, len(env)+6)
	for _, kv := range env {
		k, _, _ := strings.Cut(kv, "=")
		switch k {
		case "JCODE_HOME", "CODEX_HOME", "CLAUDE_CODE_OAUTH_TOKEN", "ANTIGRAVITY_APP_DATA_DIR", "SRV_TOOLS_BIN":
			continue
		}
		filtered = append(filtered, kv)
	}
	toolsBin := filepath.Join(ownerHome, ".local/bin")
	if st, err := os.Stat(toolsBin); err == nil && st.IsDir() {
		filtered = append(filtered, "SRV_TOOLS_BIN="+toolsBin)
	}
	if !isAgentIsolated(isolatedAgents, "jcode") {
		p := filepath.Join(ownerHome, ".jcode")
		if st, err := os.Stat(p); err == nil && st.IsDir() {
			filtered = append(filtered, "JCODE_HOME="+p)
		}
	}
	if !isAgentIsolated(isolatedAgents, "codex") {
		p := filepath.Join(ownerHome, ".codex")
		if st, err := os.Stat(p); err == nil && st.IsDir() {
			filtered = append(filtered, "CODEX_HOME="+p)
		}
	}
	if !isAgentIsolated(isolatedAgents, "agy", "gemini") {
		p := filepath.Join(ownerHome, ".gemini/antigravity-cli")
		if st, err := os.Stat(p); err == nil && st.IsDir() {
			filtered = append(filtered, "ANTIGRAVITY_APP_DATA_DIR="+p)
		}
	}
	if !isAgentIsolated(isolatedAgents, "claude") {
		if b, err := os.ReadFile(filepath.Join(ownerHome, ".secrets/claude_code.oauth_token")); err == nil {
			if tok := strings.TrimSpace(string(b)); tok != "" {
				filtered = append(filtered, "CLAUDE_CODE_OAUTH_TOKEN="+tok)
			}
		}
	}
	return filtered
}
func (h *hub) start(l Launch) (*session, error) {
	return h.startSession(l, nil)
}
func (h *hub) startSession(l Launch, desktop *desktopLaunch) (*session, error) {
	return h.startOwned(l, desktop, "")
}
func (h *hub) startOwned(l Launch, desktop *desktopLaunch, owner string) (*session, error) {
	return h.startPolicy(l, desktop, owner, false, false, 0, nil)
}
func (h *hub) startPolicy(l Launch, desktop *desktopLaunch, owner string, noShell, strictDir bool, maxSessions int, isolatedAgents []string) (*session, error) {
	return h.startPolicyOpts(l, desktop, owner, noShell, false, strictDir, maxSessions, isolatedAgents)
}
func (h *hub) startPolicyOpts(l Launch, desktop *desktopLaunch, owner string, noShell, exitOnAgent, strictDir bool, maxSessions int, isolatedAgents []string) (*session, error) {
	if l.Dir == "" {
		l.Dir = "~"
	}
	var err error
	if l.Name, err = validateSessionName(l.Name); err != nil {
		return nil, err
	}
	if l.Cols == 0 {
		l.Cols = 90
	}
	if l.Rows == 0 {
		l.Rows = 26
	}
	if l.Cols < 20 || l.Cols > 240 || l.Rows < 6 || l.Rows > 240 {
		return nil, errors.New("invalid PTY size")
	}
	if l.Worktree != nil && l.Host == "local" {
		wtDir, wtErr := prepareWorktree(l.Worktree, l.Dir)
		if wtErr != nil {
			return nil, wtErr
		}
		l.Dir = wtDir
	}
	if l.AutoTrust && l.Host == "local" {
		_ = ensureWorkspaceTrusted(l.Agent, l.Dir)
	}
	_, nativePrompt := applyAgentLaunchOptions(l.Agent, []string{l.Agent}, l.Model, l.Effort, l.Prompt)
	cmd, e := h.commandWithPolicy(l, desktop, noShell, exitOnAgent, strictDir, isolatedAgents)
	if e != nil {
		return nil, e
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.sessions) >= 64 {
		return nil, errors.New("session limit reached, close an exited session")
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
	infoLaunch.Prompt = ""
	infoLaunch.Worktree = nil
	s, e := spawn(infoLaunch, cmd)
	if e == nil {
		s.desktop = desktop
		s.owner = owner
		s.noShell = noShell
		s.exitOnAgent = exitOnAgent
		s.strictDir = strictDir
		s.isolatedAgents = slices.Clone(isolatedAgents)
		h.sessions[s.info.ID] = s
		go h.forgetFinished(s.info.ID, s)
		if (l.AutoTrust || (l.Prompt != "" && !nativePrompt)) && l.Host == "local" {
			pendingPrompt := ""
			if !nativePrompt {
				pendingPrompt = l.Prompt
			}
			go s.attachAutoBootWatcher(l.AutoTrust, pendingPrompt)
		}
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
		return nil, errors.New("session has already changed")
	}
	launch, desktop := info.Launch, old.desktop
	if shell {
		launch.Agent, desktop = "shell", nil
	}
	noShell = noShell && !shell
	exitOnAgent := old.exitOnAgent && !shell
	cmd, err := h.commandWithPolicy(launch, desktop, noShell, exitOnAgent, old.strictDir, old.isolatedAgents)
	if err != nil {
		return nil, err
	}
	next, err := spawnWithID(launch, cmd, info.ID)
	if err != nil {
		return nil, err
	}
	next.desktop, next.owner = old.desktop, old.owner
	next.noShell, next.exitOnAgent, next.strictDir, next.isolatedAgents = noShell, exitOnAgent, old.strictDir, slices.Clone(old.isolatedAgents)
	next.mu.Lock()
	next.info.Agent, next.info.Name, next.info.Shared, next.info.Started = info.Agent, info.Name, info.Shared, info.Started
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
	removed := false
	if h.sessions[id] == s {
		delete(h.sessions, id)
		removed = true
	}
	cb := h.onChange
	h.mu.Unlock()
	if removed && cb != nil {
		cb()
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
func (h *hub) setName(p *session, name string) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	p.mu.Lock()
	defer p.mu.Unlock()
	if h.sessions[p.info.ID] != p {
		return false
	}
	p.info.Name = name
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
