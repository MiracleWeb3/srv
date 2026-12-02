//go:build linux

package web

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// A separate session/PGID does not contain programs that daemonize with setsid.
// systemd delegates the worker's own cgroup; no other service is touched.
func prepareSessionGroup(cmd *exec.Cmd) (func(), func(), error) {
	if os.Getenv("SRV_PTY_CGROUP") != "1" {
		return func() {}, func() {}, nil
	}
	b, err := os.ReadFile("/proc/self/cgroup")
	if err != nil {
		return nil, nil, err
	}
	var base string
	for _, line := range strings.Split(string(b), "\n") {
		if path, ok := strings.CutPrefix(line, "0::"); ok {
			base = filepath.Join("/sys/fs/cgroup", filepath.Clean(path))
			break
		}
	}
	if base == "" {
		return nil, nil, errors.New("delegated cgroup v2 required")
	}
	dir, err := os.MkdirTemp(base, "srv-pty-")
	if err != nil {
		return nil, nil, fmt.Errorf("cgroup PTY: %w", err)
	}
	killFile, err := os.OpenFile(filepath.Join(dir, "cgroup.kill"), os.O_WRONLY, 0)
	if err != nil {
		os.Remove(dir)
		return nil, nil, err
	}
	// Join before any login RC file or agent code can fork. This also works
	// on kernels/container policies that do not support CLONE_INTO_CGROUP.
	original := append([]string{cmd.Path}, cmd.Args[1:]...)
	cmd.Path = "/bin/sh"
	cmd.Args = append([]string{"sh", "-c", `printf '%s\n' "$$" > "$1/cgroup.procs" || exit 125; shift; exec "$@"`, "srv", dir}, original...)
	var mu sync.Mutex
	closed := false
	kill := func() {
		mu.Lock()
		if !closed {
			_, _ = killFile.WriteString("1")
		}
		mu.Unlock()
	}
	cleanup := func() {
		mu.Lock()
		if !closed {
			_, _ = killFile.WriteString("1")
			killFile.Close()
			closed = true
		}
		mu.Unlock()
		deadline := time.Now().Add(2 * time.Second)
		for os.Remove(dir) != nil && time.Now().Before(deadline) {
			time.Sleep(15 * time.Millisecond)
		}
	}
	return kill, cleanup, nil
}
