//go:build linux

package web

import (
	"golang.org/x/sys/unix"
	"os"
	"strconv"
	"strings"
	"syscall"
)

type procStat struct {
	pid   int
	ppid  int
	pgrp  int
	sid   int
	start string
}

func readProcStat(pid int) (procStat, bool) {
	data, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	if err != nil {
		return procStat{}, false
	}
	end := strings.LastIndexByte(string(data), ')')
	if end < 0 {
		return procStat{}, false
	}
	f := strings.Fields(string(data[end+1:]))
	if len(f) <= 19 {
		return procStat{}, false
	}
	ppid, err1 := strconv.Atoi(f[1])
	pgrp, err2 := strconv.Atoi(f[2])
	sid, err3 := strconv.Atoi(f[3])
	if err1 != nil || err2 != nil || err3 != nil {
		return procStat{}, false
	}
	return procStat{pid: pid, ppid: ppid, pgrp: pgrp, sid: sid, start: f[19]}, true
}

// Snapshot the full descendant tree (including agents in separate PGIDs or setsid children)
// plus every process in the PTY session/pgrp before signalling, then kill every PID and PGID.
func killPTYJobs(rootPid int) {
	if rootPid <= 1 {
		return
	}
	selfPid := os.Getpid()
	selfPgrp := syscall.Getpgrp()

	entries, err := os.ReadDir("/proc")
	if err != nil {
		return
	}
	stats := make(map[int]procStat, len(entries))
	children := make(map[int][]int)
	for _, e := range entries {
		pid, err := strconv.Atoi(e.Name())
		if err != nil || pid <= 1 || pid == selfPid {
			continue
		}
		st, ok := readProcStat(pid)
		if !ok {
			continue
		}
		stats[pid] = st
		children[st.ppid] = append(children[st.ppid], pid)
	}

	targets := make(map[int]procStat)
	queue := []int{rootPid}
	visited := map[int]bool{rootPid: true}
	for len(queue) > 0 {
		cur := queue[0]
		queue = queue[1:]
		for _, ch := range children[cur] {
			if visited[ch] {
				continue
			}
			visited[ch] = true
			if st, ok := stats[ch]; ok {
				targets[ch] = st
			}
			queue = append(queue, ch)
		}
	}
	for pid, st := range stats {
		if pid == rootPid {
			continue
		}
		if st.sid == rootPid || st.pgrp == rootPid {
			targets[pid] = st
		}
	}

	pgrps := make(map[int]struct{})
	for _, st := range targets {
		if st.pgrp > 1 && st.pgrp != selfPgrp && st.pgrp != rootPid {
			pgrps[st.pgrp] = struct{}{}
		}
	}

	for pid, st := range targets {
		fd, err := unix.PidfdOpen(pid, 0)
		if err == nil {
			if cur, ok := readProcStat(pid); ok && cur.start == st.start {
				_ = unix.PidfdSendSignal(fd, unix.SIGKILL, nil, 0)
			}
			unix.Close(fd)
		} else if err == unix.ENOSYS {
			if cur, ok := readProcStat(pid); ok && cur.start == st.start {
				_ = syscall.Kill(pid, syscall.SIGKILL)
			}
		}
	}
	for pg := range pgrps {
		_ = syscall.Kill(-pg, syscall.SIGKILL)
	}
}
