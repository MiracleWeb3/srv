package agents

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

type Agent struct {
	ID         string   `json:"id"`
	Name       string   `json:"name"`
	Command    []string `json:"-"`
	NewlineSeq string   `json:"-" yaml:"newline_seq,omitempty"`
	Installed  *bool    `json:"installed,omitempty"`
}

type binaryInstallSnapshot struct {
	envKey    string
	expiresAt int64
	entries   map[string]bool
}

var (
	binCachePtr atomic.Pointer[binaryInstallSnapshot]
	binCacheMu  sync.Mutex
)

func probeBinaryInstalledUncached(cmd, home string) bool {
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
	if home != "" {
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

func BinaryInstalled(cmd string) bool {
	cmd = strings.TrimSpace(cmd)
	if cmd == "" {
		return false
	}
	pathEnv := os.Getenv("PATH")
	home, _ := os.UserHomeDir()
	envKey := pathEnv + "\x00" + home
	now := time.Now().UnixNano()

	if snap := binCachePtr.Load(); snap != nil && snap.envKey == envKey && now < snap.expiresAt {
		if v, ok := snap.entries[cmd]; ok {
			return v
		}
	}

	res := probeBinaryInstalledUncached(cmd, home)

	binCacheMu.Lock()
	cur := binCachePtr.Load()
	var nextMap map[string]bool
	var exp int64
	if cur != nil && cur.envKey == envKey && now < cur.expiresAt && len(cur.entries) < 256 {
		nextMap = make(map[string]bool, len(cur.entries)+1)
		for k, v := range cur.entries {
			nextMap[k] = v
		}
		exp = cur.expiresAt
	} else {
		nextMap = make(map[string]bool, 16)
		exp = now + int64(5*time.Second)
	}
	nextMap[cmd] = res
	binCachePtr.Store(&binaryInstallSnapshot{
		envKey:    envKey,
		expiresAt: exp,
		entries:   nextMap,
	})
	binCacheMu.Unlock()
	return res
}

var defaultAgentSpecs = [14][3]string{
	{"claude", "Claude Code", "claude"},
	{"opencode", "OpenCode", "opencode"},
	{"jcode", "JCode", "jcode"},
	{"agy", "Agy", "agy"},
	{"codex", "Codex", "codex"},
	{"gemini", "Gemini", "gemini"},
	{"cursor", "Cursor", "agent"},
	{"aider", "Aider", "aider"},
	{"copilot", "Copilot", "copilot"},
	{"cline", "Cline", "cline"},
	{"kiro", "Kiro", "kiro"},
	{"pi", "Pi", "pi"},
	{"vibe", "Vibe", "vibe"},
	{"junie", "Junie", "junie"},
}

func Defaults() []Agent {
	result := make([]Agent, len(defaultAgentSpecs))
	for i, item := range defaultAgentSpecs {
		result[i] = Agent{ID: item[0], Name: item[1], Command: []string{item[2]}, NewlineSeq: "\x1b\r"}
	}
	return result
}

func Lookup(name string) (Agent, bool) {
	for _, item := range defaultAgentSpecs {
		if strings.EqualFold(item[0], name) || strings.EqualFold(item[1], name) {
			return Agent{ID: item[0], Name: item[1], Command: []string{item[2]}, NewlineSeq: "\x1b\r"}, true
		}
	}
	return Agent{}, false
}
