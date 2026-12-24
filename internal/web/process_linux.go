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

// collectPTYProcessTree snapshots the descendant tree (including agents in separate
// PGIDs or setsid children) plus every process sharing rootPid's session/pgrp.
func collectPTYProcessTree(rootPid int) map[int]procStat {
	if rootPid <= 1 {
		return nil
	}
	selfPid := os.Getpid()

	entries, err := os.ReadDir("/proc")
	if err != nil {
		return nil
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
	return targets
}

func collectFastDescendantPIDs(rootPid int) ([]int, bool) {
	if rootPid <= 1 {
		return nil, false
	}
	selfPid := os.Getpid()
	pids := make([]int, 0, 8)
	seen := map[int]bool{rootPid: true}
	pids = append(pids, rootPid)
	queue := []int{rootPid}

	for len(queue) > 0 && len(pids) < 256 {
		cur := queue[0]
		queue = queue[1:]
		taskDir := "/proc/" + strconv.Itoa(cur) + "/task"
		tasks, err := os.ReadDir(taskDir)
		if err != nil {
			if cur == rootPid {
				return nil, false
			}
			continue
		}
		for _, t := range tasks {
			raw, err := os.ReadFile(taskDir + "/" + t.Name() + "/children")
			if err != nil || len(raw) == 0 {
				continue
			}
			for _, tok := range strings.Fields(string(raw)) {
				ch, err := strconv.Atoi(tok)
				if err != nil || ch <= 1 || ch == selfPid || seen[ch] {
					continue
				}
				seen[ch] = true
				pids = append(pids, ch)
				queue = append(queue, ch)
			}
		}
	}
	return pids, true
}

func descendantPIDs(rootPid int) []int {
	if rootPid <= 1 {
		return nil
	}
	if pids, ok := collectFastDescendantPIDs(rootPid); ok && len(pids) > 0 {
		return pids
	}
	targets := collectPTYProcessTree(rootPid)
	pids := make([]int, 0, len(targets)+1)
	pids = append(pids, rootPid)
	for pid := range targets {
		pids = append(pids, pid)
	}
	return pids
}

func processFDTargets(pid int) []string {
	if pid <= 1 {
		return nil
	}
	dir := "/proc/" + strconv.Itoa(pid) + "/fd"
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	out := make([]string, 0, len(entries))
	for _, e := range entries {
		if target, err := os.Readlink(dir + "/" + e.Name()); err == nil && target != "" {
			out = append(out, target)
		}
	}
	return out
}

// Snapshot the full descendant tree (including agents in separate PGIDs or setsid children)
// plus every process in the PTY session/pgrp before signalling, then kill every PID and PGID.
func killPTYJobs(rootPid int) {
	targets := collectPTYProcessTree(rootPid)
	if len(targets) == 0 {
		return
	}
	selfPgrp := syscall.Getpgrp()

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
