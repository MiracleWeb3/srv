package workspace

import (
	"context"
	"fmt"
	"sort"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ssh"
	"strings"
	"time"
)

func lookupNodeServer(host string) (config.Server, bool) {
	if host == "" {
		return config.Server{}, false
	}
	cfg, err := config.Load(config.DefaultPath())
	if err != nil {
		return config.Server{}, false
	}
	h, ok := cfg.Host(host)
	if !ok || !h.IsNode() {
		return config.Server{}, false
	}
	return h, true
}

func networkStatus(host string) string {
	if h, ok := lookupNodeServer(host); ok {
		start := time.Now()
		ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
		defer cancel()
		if _, err := nodeclient.For(h).Catalog(ctx); err != nil {
			return "○ " + host
		}
		return fmt.Sprintf("%dms · HTTPS", max(time.Millisecond, time.Since(start)).Milliseconds())
	}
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
