//go:build linux

package web

import (
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

func TestTerminateKillsSubPGIDAndSetsidDescendants(t *testing.T) {
	t.Setenv("SRV_PTY_CGROUP", "0")
	dir := t.TempDir()
	pidFile := filepath.Join(dir, "pids.txt")

	script := `set -m
sleep 60 &
p1=$!
setsid sleep 60 </dev/null >/dev/null 2>&1 &
p2=$!
printf '%s %s\n' "$p1" "$p2" > "$1"
sleep 60
`
	cmd := exec.Command("/bin/bash", "-c", script, "srv-test", pidFile)
	sess, err := spawn(Launch{Host: "local", Dir: dir, Agent: "shell", Cols: 80, Rows: 24}, cmd)
	if err != nil {
		t.Fatalf("spawn: %v", err)
	}

	var pids []int
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		raw, err := os.ReadFile(pidFile)
		if err == nil {
			fields := strings.Fields(string(raw))
			if len(fields) == 2 {
				p1, e1 := strconv.Atoi(fields[0])
				p2, e2 := strconv.Atoi(fields[1])
				if e1 == nil && e2 == nil && p1 > 1 && p2 > 1 {
					pids = []int{p1, p2}
					break
				}
			}
		}
		time.Sleep(25 * time.Millisecond)
	}
	if len(pids) != 2 {
		sess.terminate()
		t.Fatalf("descendant pids not written in time")
	}

	sess.terminate()

	killDeadline := time.Now().Add(2 * time.Second)
	for _, pid := range pids {
		for time.Now().Before(killDeadline) {
			if syscall.Kill(pid, 0) == syscall.ESRCH {
				break
			}
			time.Sleep(20 * time.Millisecond)
		}
		if syscall.Kill(pid, 0) != syscall.ESRCH {
			_ = syscall.Kill(pid, syscall.SIGKILL)
			t.Fatalf("descendant pid %d survived session.terminate()", pid)
		}
	}
}
