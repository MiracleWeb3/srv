//go:build !windows

package web

import (
	"bytes"
	"os"
	"runtime"
	"strconv"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
)

type systemStats struct {
	Load1       float64 `json:"load1"`
	CPUCores    int     `json:"cpu_cores"`
	MemUsedMB   uint64  `json:"mem_used_mb"`
	MemTotalMB  uint64  `json:"mem_total_mb"`
	DiskUsedGB  float64 `json:"disk_used_gb"`
	DiskTotalGB float64 `json:"disk_total_gb"`
	UptimeSec   int64   `json:"uptime_sec"`
}

type cachedSystemStats struct {
	expiresAt int64
	stats     systemStats
}

var (
	sysStatsCache atomic.Pointer[cachedSystemStats]
	sysStatsMu    sync.Mutex
)

func readProcFileBuf(path string, buf []byte) int {
	f, err := os.Open(path)
	if err != nil {
		return 0
	}
	n, _ := f.Read(buf)
	_ = f.Close()
	return n
}

func parseLeadingFloat(b []byte) (float64, bool) {
	i := 0
	for i < len(b) && (b[i] == ' ' || b[i] == '\t' || b[i] == '\n') {
		i++
	}
	start := i
	for i < len(b) && b[i] > ' ' {
		i++
	}
	if i == start {
		return 0, false
	}
	v, err := strconv.ParseFloat(string(b[start:i]), 64)
	return v, err == nil
}

func parseLeadingUint(b []byte) (uint64, bool) {
	i := 0
	for i < len(b) && (b[i] < '0' || b[i] > '9') {
		if b[i] == '\n' {
			return 0, false
		}
		i++
	}
	if i >= len(b) {
		return 0, false
	}
	var val uint64
	for i < len(b) && b[i] >= '0' && b[i] <= '9' {
		val = val*10 + uint64(b[i]-'0')
		i++
	}
	return val, true
}

func sampleSystemStatsUncached() systemStats {
	st := systemStats{CPUCores: runtime.NumCPU()}
	var buf [4096]byte

	if n := readProcFileBuf("/proc/loadavg", buf[:256]); n > 0 {
		if v, ok := parseLeadingFloat(buf[:n]); ok {
			st.Load1 = v
		}
	}
	if n := readProcFileBuf("/proc/uptime", buf[:256]); n > 0 {
		if v, ok := parseLeadingFloat(buf[:n]); ok {
			st.UptimeSec = int64(v)
		}
	}
	if n := readProcFileBuf("/proc/meminfo", buf[:]); n > 0 {
		data := buf[:n]
		var totalKB, availKB uint64
		var gotTotal, gotAvail bool
		for len(data) > 0 && (!gotTotal || !gotAvail) {
			nl := bytes.IndexByte(data, '\n')
			var line []byte
			if nl >= 0 {
				line = data[:nl]
				data = data[nl+1:]
			} else {
				line = data
				data = nil
			}
			if !gotTotal && bytes.HasPrefix(line, []byte("MemTotal:")) {
				if v, ok := parseLeadingUint(line[len("MemTotal:"):]); ok {
					totalKB = v
					gotTotal = true
				}
			} else if !gotAvail && bytes.HasPrefix(line, []byte("MemAvailable:")) {
				if v, ok := parseLeadingUint(line[len("MemAvailable:"):]); ok {
					availKB = v
					gotAvail = true
				}
			}
		}
		if totalKB > 0 {
			st.MemTotalMB = totalKB / 1024
			if availKB <= totalKB {
				st.MemUsedMB = (totalKB - availKB) / 1024
			}
		}
	}
	var fs syscall.Statfs_t
	if err := syscall.Statfs("/", &fs); err == nil && fs.Blocks > 0 {
		total := float64(fs.Blocks) * float64(fs.Bsize) / (1024 * 1024 * 1024)
		avail := float64(fs.Bavail) * float64(fs.Bsize) / (1024 * 1024 * 1024)
		st.DiskTotalGB = float64(int(total*10)) / 10
		st.DiskUsedGB = float64(int((total-avail)*10)) / 10
	}
	return st
}

func readSystemStats() systemStats {
	now := time.Now().UnixNano()
	if cur := sysStatsCache.Load(); cur != nil && now < cur.expiresAt {
		return cur.stats
	}
	sysStatsMu.Lock()
	defer sysStatsMu.Unlock()
	now = time.Now().UnixNano()
	if cur := sysStatsCache.Load(); cur != nil && now < cur.expiresAt {
		return cur.stats
	}
	st := sampleSystemStatsUncached()
	sysStatsCache.Store(&cachedSystemStats{
		expiresAt: now + int64(250*time.Millisecond),
		stats:     st,
	})
	return st
}
