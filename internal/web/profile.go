//go:build !windows

package web

import (
	"bytes"
	"context"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"syscall"
	"time"
)

func loginShell() string {
	if shell := os.Getenv("SHELL"); filepath.IsAbs(shell) {
		return shell
	}
	return "/bin/bash"
}

// The HTTP server only needs lookup paths. Each agent receives the user's
// full exported environment directly from its own interactive login shell.
func loadLoginPaths() {
	home, err := os.UserHomeDir()
	if err != nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
	defer cancel()
	c := exec.CommandContext(ctx, loginShell(), "-lic", `printf '\0srv-paths\0%s\0%s\0' "$PATH" "$XDG_CONFIG_HOME"`)
	c.Dir = home
	c.WaitDelay = 250 * time.Millisecond
	data, err := c.Output()
	if err != nil {
		return
	}
	_, tail, ok := bytes.Cut(data, []byte("\x00srv-paths\x00"))
	if !ok {
		return
	}
	values := bytes.Split(tail, []byte{0})
	if len(values) < 3 {
		return
	}
	if len(values[0]) > 0 {
		os.Setenv("PATH", string(values[0]))
	}
	if os.Getenv("XDG_CONFIG_HOME") == "" && filepath.IsAbs(string(values[1])) {
		os.Setenv("XDG_CONFIG_HOME", string(values[1]))
	}
}

// Use a socket explicitly inherited from this account, or a conventional
// per-user agent endpoint. Never adopt another login's forwarded agent.
func agentSocket() string {
	uid := os.Geteuid()
	runtimeDir := os.Getenv("XDG_RUNTIME_DIR")
	if runtimeDir == "" {
		runtimeDir = filepath.Join("/run/user", strconv.Itoa(uid))
	}
	paths := []string{os.Getenv("SSH_AUTH_SOCK")}
	if uid != 0 {
		for _, rel := range []string{"ssh-agent.socket", "ssh-agent.sock", "keyring/ssh", "gcr/ssh"} {
			paths = append(paths, filepath.Join(runtimeDir, rel))
		}
		paths = append(paths, filepath.Join("/tmp", "ssh-"+strconv.Itoa(uid), "agent.sock"))
	}
	for _, p := range paths {
		if !filepath.IsAbs(p) {
			continue
		}
		st, err := os.Lstat(p)
		if err != nil || st.Mode()&os.ModeSocket == 0 {
			continue
		}
		owner, ok := st.Sys().(*syscall.Stat_t)
		if !ok || int(owner.Uid) != uid {
			continue
		}
		parent, err := os.Lstat(filepath.Dir(p))
		if err != nil || !parent.IsDir() || parent.Mode().Perm()&0022 != 0 {
			continue
		}
		ps, ok := parent.Sys().(*syscall.Stat_t)
		if !ok || int(ps.Uid) != uid {
			continue
		}
		conn, err := net.DialTimeout("unix", p, 100*time.Millisecond)
		if err == nil {
			conn.Close()
			return p
		}
	}
	return ""
}
