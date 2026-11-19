//go:build linux

package web

import (
	"golang.org/x/sys/unix"
	"os"
	"strconv"
	"strings"
	"syscall"
)

// A job-control shell can put background jobs in additional process groups.
// Match the kernel session ID, then signal a pidfd to avoid PID-reuse races.
func killPTYJobs(sid int) {
	entries, _ := os.ReadDir("/proc")
	for _, e := range entries {
		pid, err := strconv.Atoi(e.Name())
		if err != nil || pid == sid {
			continue
		}
		path := "/proc/" + e.Name() + "/stat"
		belongs := func() bool {
			data, err := os.ReadFile(path)
			if err != nil {
				return false
			}
			end := strings.LastIndexByte(string(data), ')')
			if end < 0 {
				return false
			}
			f := strings.Fields(string(data[end+1:]))
			return len(f) > 3 && f[3] == strconv.Itoa(sid)
		}
		if !belongs() {
			continue
		}
		fd, err := unix.PidfdOpen(pid, 0)
		if err == nil {
			if belongs() {
				_ = unix.PidfdSendSignal(fd, unix.SIGKILL, nil, 0)
			}
			unix.Close(fd)
		} else if err == unix.ENOSYS && belongs() {
			_ = syscall.Kill(pid, syscall.SIGKILL)
		}
	}
}
