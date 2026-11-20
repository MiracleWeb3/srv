package setup

import (
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
)

func TestInitKeepsExistingSSHSettings(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "config"))
	dir := filepath.Join(home, ".ssh")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	main := filepath.Join(dir, "existing")
	original := "Host personal\n    HostName old.example\n"
	if err := os.WriteFile(main, []byte(original), 0600); err != nil {
		t.Fatal(err)
	}
	if runtime.GOOS == "windows" {
		main = filepath.Join(dir, "config")
		if err := os.WriteFile(main, []byte(original), 0600); err != nil {
			t.Fatal(err)
		}
	} else if err := os.Symlink("existing", filepath.Join(dir, "config")); err != nil {
		t.Fatal(err)
	}
	input := "work\n[2001:db8::1]:2222\ndeploy\n~/My Projects\n"
	if err := Init(strings.NewReader(input), io.Discard); err != nil {
		t.Fatal(err)
	}
	cfg, err := config.Load(config.DefaultPath())
	if err != nil {
		t.Fatal(err)
	}
	if !cfg.FullAccess || len(cfg.Presets) != len(agents.Defaults())+1 || cfg.Servers[0].Repos()[0].Dir != "~/My Projects" {
		t.Fatalf("unexpected initial config: %+v", cfg)
	}
	read := func(path string) string {
		t.Helper()
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		return string(data)
	}
	if got := read(main); got != sshInclude+"\nHost *\n\n"+original {
		t.Fatalf("unexpected SSH config: %q", got)
	}
	if _, err := os.Readlink(filepath.Join(dir, "config")); runtime.GOOS != "windows" && err != nil {
		t.Fatal("SSH config symlink was lost", err)
	}
	managed := filepath.Join(dir, "srv-hosts.conf")
	host := read(managed)
	options := []string{"Host work\n", "HostName 2001:db8::1\n", "User deploy\n", "Port 2222\n"}
	if runtime.GOOS == "windows" {
		options = append(options, "ServerAliveInterval 3\n", "ServerAliveCountMax 3\n")
		for _, option := range []string{"ControlMaster", "ControlPersist", "ControlPath"} {
			if strings.Contains(host, option) {
				t.Fatalf("Windows SSH config contains %s", option)
			}
		}
	} else {
		options = append(options, "IPQoS lowdelay\n", "ControlMaster auto\n", "ControlPersist 30m\n", "ControlPath ")
	}
	for _, line := range options {
		if !strings.Contains(host, line) {
			t.Fatalf("missing %q in SSH config", line)
		}
	}
	if err := Init(strings.NewReader(""), io.Discard); err != nil || read(managed) != host {
		t.Fatal("repeat init changed SSH settings", err)
	}
}

func TestInitRejectsConflictingSSHAlias(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "config"))
	dir := filepath.Join(home, ".ssh")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir, "config")
	original := "Host=work\n    HostName existing.example\n"
	if err := os.WriteFile(path, []byte(original), 0600); err != nil {
		t.Fatal(err)
	}
	if err := Init(strings.NewReader("work\nnew.example\nalice\n~\n"), io.Discard); err == nil {
		t.Fatal("overlapping SSH alias was accepted")
	}
	if _, err := os.Stat(config.DefaultPath()); !os.IsNotExist(err) {
		t.Fatal("invalid init created an application config", err)
	}
	if data, err := os.ReadFile(path); err != nil || string(data) != original {
		t.Fatal("invalid init changed SSH config", err)
	}
}
