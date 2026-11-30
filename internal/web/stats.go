//go:build !windows

package web

import (
	"os"
	"runtime"
	"strconv"
	"strings"
	"syscall"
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

func readSystemStats() systemStats {
	st := systemStats{CPUCores: runtime.NumCPU()}
	if b, err := os.ReadFile("/proc/loadavg"); err == nil {
		if fields := strings.Fields(string(b)); len(fields) > 0 {
			st.Load1, _ = strconv.ParseFloat(fields[0], 64)
		}
	}
	if b, err := os.ReadFile("/proc/uptime"); err == nil {
		if fields := strings.Fields(string(b)); len(fields) > 0 {
			if sec, err := strconv.ParseFloat(fields[0], 64); err == nil {
				st.UptimeSec = int64(sec)
			}
		}
	}
	if b, err := os.ReadFile("/proc/meminfo"); err == nil {
		var totalKB, availKB uint64
		for _, line := range strings.Split(string(b), "\n") {
			fields := strings.Fields(line)
			if len(fields) < 2 {
				continue
			}
			val, _ := strconv.ParseUint(fields[1], 10, 64)
			switch fields[0] {
			case "MemTotal:":
				totalKB = val
			case "MemAvailable:":
				availKB = val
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
