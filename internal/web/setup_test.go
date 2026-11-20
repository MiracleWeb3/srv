//go:build !windows

package web

import (
	"bytes"
	"context"
	"net"
	"os"
	"path/filepath"
	"runtime"
	"srv.local/launcher/internal/config"
	"strings"
	"testing"
	"time"
)

func TestPrivateSetupAndLiveReload(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "config"))
	l, e := net.Listen("tcp", "127.0.0.1:0")
	if e != nil {
		t.Fatal(e)
	}
	addr := l.Addr().String()
	l.Close()
	if e = setup([]string{"--config-only", "--domain", "srv.example.net", "--listen", addr}); e != nil {
		t.Fatal(e)
	}
	cfg, e := loadSettings()
	if e != nil {
		t.Fatal(e)
	}
	if e = setup([]string{"--config-only"}); e != nil {
		t.Fatal(e)
	}
	again, _ := loadSettings()
	if cfg != again {
		t.Fatal("setup rotated credentials on repeat")
	}
	st, _ := os.Stat(settingsPath())
	if st.Mode().Perm() != 0600 {
		t.Fatal("settings permissions")
	}
	ctx, stop := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() { done <- serve(ctx, cfg, newHub(config.Config{})) }()
	defer func() {
		stop()
		select {
		case e := <-done:
			if e != nil {
				t.Error(e)
			}
		case <-time.After(3 * time.Second):
			t.Error("service did not exit")
		}
	}()
	until := time.Now().Add(3 * time.Second)
	for {
		var rows []Info
		if localCall("GET", "sessions", nil, &rows) == nil {
			break
		}
		if time.Now().After(until) {
			t.Fatal("socket unavailable")
		}
		time.Sleep(10 * time.Millisecond)
	}
	st, e = os.Stat(socketPath())
	if e != nil || st.Mode().Perm() != 0700 {
		t.Fatalf("socket: %v", e)
	}
	if runtime.GOOS != "linux" || os.Geteuid() == 0 {
		return
	}
	bin := filepath.Join(home, "tools")
	os.MkdirAll(bin, 0700)
	for _, name := range []string{"systemctl", "loginctl"} {
		if e = os.WriteFile(filepath.Join(bin, name), []byte("#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$HOME/units\"\n"), 0700); e != nil {
			t.Fatal(e)
		}
	}
	t.Setenv("PATH", bin+":"+os.Getenv("PATH"))
	if e = setup([]string{"--key", secret(24)}); e != nil {
		t.Fatal(e)
	}
	changed, e := loadSettings()
	if e != nil || changed.Signing == cfg.Signing || changed.Path != cfg.Path {
		t.Fatal("key rotation")
	}
	file := filepath.Join(home, "config", "systemd", "user", "srv-web.service")
	unit, e := os.ReadFile(file)
	if e != nil || !bytes.Contains(unit, []byte("Restart=always")) {
		t.Fatal(file, e)
	}
	called, _ := os.ReadFile(filepath.Join(home, "units"))
	for _, substr := range []string{"enable-linger", "--user daemon-reload", "--user enable --now srv-web.service"} {
		if !bytes.Contains(called, []byte(substr)) {
			t.Fatal("missing", substr)
		}
	}
}
func TestProxyFileRollback(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("PATH", dir+":"+os.Getenv("PATH"))
	file := filepath.Join(dir, "Caddyfile")
	before := []byte("a.example.net {\n respond ok\n}\n")
	if e := os.WriteFile(file, before, 0644); e != nil {
		t.Fatal(e)
	}
	fake := filepath.Join(dir, "caddy")
	if e := os.WriteFile(fake, []byte("#!/bin/sh\ntest \"$1\" != \"$FAIL_CADDY\"\n"), 0700); e != nil {
		t.Fatal(e)
	}
	const domain = "srv.example.net"
	const addr = "127.0.0.1:8787"
	for _, fail := range []string{"validate", "reload"} {
		t.Setenv("FAIL_CADDY", fail)
		if applyProxyFile(file, domain, addr) == nil {
			t.Fatal(fail)
		}
		data, _ := os.ReadFile(file)
		if !bytes.Equal(data, before) {
			t.Fatal("rollback", fail)
		}
	}
	t.Setenv("FAIL_CADDY", "")
	for i := 0; i < 2; i++ {
		if err := applyProxyFile(file, domain, addr); err != nil {
			t.Fatal(err)
		}
	}
	data, _ := os.ReadFile(file)
	if !bytes.HasPrefix(data, before) || strings.Count(string(data), domain) != 1 {
		t.Fatal("duplicate or damaged site")
	}
	backups, _ := filepath.Glob(file + ".srv-*.bak")
	if len(backups) != 1 {
		t.Fatal("backup")
	}
	saved, _ := os.ReadFile(backups[0])
	if !bytes.Equal(before, saved) {
		t.Fatal("backup contents")
	}
}
