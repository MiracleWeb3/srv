package workspace

import (
	"fmt"
	"sort"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ssh"
	"strings"
	"time"
)

func networkStatus(host string) string {
	m := ssh.Probe(config.Server{Host: host})
	var parts []string
	if m.Latency > 0 {
		parts = append(parts, fmt.Sprintf("%dms · LowDelay", max(time.Millisecond, m.Latency).Milliseconds()))
	} else {
		parts = append(parts, m.Mark+" "+host)
	}
	var ports []int
	for port, on := range m.Ports {
		if on {
			ports = append(ports, port)
		}
	}
	sort.Ints(ports)
	for _, port := range ports {
		parts = append(parts, fmt.Sprintf(":%d", port))
	}
	return strings.Join(parts, " ")
}
