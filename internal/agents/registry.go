package agents

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

type Agent struct {
	ID         string   `json:"id"`
	Name       string   `json:"name"`
	Command    []string `json:"-"`
	NewlineSeq string   `json:"-" yaml:"newline_seq,omitempty"`
	Installed  *bool    `json:"installed,omitempty"`
}

func BinaryInstalled(cmd string) bool {
	cmd = strings.TrimSpace(cmd)
	if cmd == "" {
		return false
	}
	isExec := func(p string) bool {
		st, err := os.Stat(p)
		if err != nil || st.IsDir() {
			return false
		}
		if runtime.GOOS == "windows" {
			return true
		}
		return st.Mode()&0o111 != 0
	}
	if strings.ContainsRune(cmd, '/') || filepath.IsAbs(cmd) {
		return isExec(cmd)
	}
	if _, err := exec.LookPath(cmd); err == nil {
		return true
	}
	var dirs []string
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		dirs = append(dirs,
			filepath.Join(home, ".local/bin"),
			filepath.Join(home, ".cargo/bin"),
			filepath.Join(home, ".grok/bin"),
			filepath.Join(home, ".opencode/bin"),
			filepath.Join(home, ".npm-global/bin"),
		)
	}
	dirs = append(dirs, "/usr/local/lib/srv-web/agents", "/usr/local/bin", "/usr/bin")
	for _, dir := range dirs {
		if isExec(filepath.Join(dir, cmd)) {
			return true
		}
	}
	return false
}

func Defaults() []Agent {
	var result []Agent
	for _, item := range [][3]string{
		{"claude", "Claude Code", "claude"}, {"opencode", "OpenCode", "opencode"}, {"jcode", "JCode", "jcode"}, {"agy", "Agy", "agy"},
		{"codex", "Codex", "codex"}, {"gemini", "Gemini", "gemini"}, {"cursor", "Cursor", "agent"}, {"aider", "Aider", "aider"},
		{"copilot", "Copilot", "copilot"}, {"cline", "Cline", "cline"}, {"kiro", "Kiro", "kiro"}, {"pi", "Pi", "pi"}, {"vibe", "Vibe", "vibe"}, {"junie", "Junie", "junie"},
	} {
		result = append(result, Agent{ID: item[0], Name: item[1], Command: []string{item[2]}, NewlineSeq: "\x1b\r"})
	}
	return result
}
func Lookup(name string) (Agent, bool) {
	for _, a := range Defaults() {
		if strings.EqualFold(a.ID, name) || strings.EqualFold(a.Name, name) {
			return a, true
		}
	}
	return Agent{}, false
}
