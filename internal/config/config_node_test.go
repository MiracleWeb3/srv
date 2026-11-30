package config

import (
	"os"
	"path/filepath"
	"testing"
)

func TestUpsertNodePreservesExistingAndMode0600(t *testing.T) {
	dir := t.TempDir()
	cfgPath := filepath.Join(dir, "srv", "config.yaml")

	// Start with an existing SSH-only config + custom preset.
	initial := `copy_on_select: true
persistent: auto
theme: tokyo-night
servers:
  - host: legacy-ssh
    color: "#a6e3a1"
    dir: ~/work
presets:
  - name: Claude Code
    command: [claude]
  - name: Custom
    command: [my-agent, --fast]
`
	if err := os.MkdirAll(filepath.Dir(cfgPath), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(cfgPath, []byte(initial), 0644); err != nil {
		t.Fatal(err)
	}

	// Add srv1 (node server).
	err := UpsertNode(cfgPath, Server{
		Host:  "srv1",
		URL:   "https://srv1.example.com/",
		Token: "tok-one",
	})
	if err != nil {
		t.Fatalf("UpsertNode srv1: %v", err)
	}

	// Add srv2 (node server).
	err = UpsertNode(cfgPath, Server{
		Host:  "srv2",
		URL:   "https://srv2.example.com",
		Token: "tok-two",
		Color: "#f38ba8",
	})
	if err != nil {
		t.Fatalf("UpsertNode srv2: %v", err)
	}

	// Verify file mode is 0600.
	st, err := os.Stat(cfgPath)
	if err != nil {
		t.Fatalf("stat config: %v", err)
	}
	if got := st.Mode().Perm(); got != 0600 {
		t.Fatalf("config mode = %04o, want 0600", got)
	}

	cfg, err := Load(cfgPath)
	if err != nil {
		t.Fatalf("Load: %v", err)
	}
	if cfg.Theme != "tokyo-night" {
		t.Fatalf("theme = %q, want tokyo-night", cfg.Theme)
	}
	if len(cfg.Servers) != 3 {
		t.Fatalf("len(servers) = %d, want 3", len(cfg.Servers))
	}

	legacy, ok := cfg.Host("legacy-ssh")
	if !ok || legacy.IsNode() {
		t.Fatalf("legacy-ssh = %+v (ok=%v), want non-node", legacy, ok)
	}
	s1, ok := cfg.Host("srv1")
	if !ok || !s1.IsNode() || s1.URL != "https://srv1.example.com" || s1.Token != "tok-one" {
		t.Fatalf("srv1 = %+v (ok=%v), want node with normalized URL", s1, ok)
	}
	s2, ok := cfg.Host("srv2")
	if !ok || !s2.IsNode() || s2.URL != "https://srv2.example.com" || s2.Token != "tok-two" || s2.Color != "#f38ba8" {
		t.Fatalf("srv2 = %+v (ok=%v)", s2, ok)
	}

	// Presets must remain intact.
	if len(cfg.Presets) != 2 || cfg.Presets[1].Name != "Custom" {
		t.Fatalf("presets = %+v, want 2 presets including Custom", cfg.Presets)
	}

	// Re-joining srv1 updates token & URL in place without duplicating.
	err = UpsertNode(cfgPath, Server{
		Host:  "srv1",
		URL:   "https://srv1-new.example.com",
		Token: "tok-one-rotated",
	})
	if err != nil {
		t.Fatalf("UpsertNode update srv1: %v", err)
	}
	cfg, err = Load(cfgPath)
	if err != nil {
		t.Fatalf("Load after update: %v", err)
	}
	if len(cfg.Servers) != 3 {
		t.Fatalf("len(servers) after update = %d, want 3", len(cfg.Servers))
	}
	s1, _ = cfg.Host("srv1")
	if s1.URL != "https://srv1-new.example.com" || s1.Token != "tok-one-rotated" {
		t.Fatalf("updated srv1 = %+v", s1)
	}
}

func TestRemoveServerPreservesOthersAndRejectsLast(t *testing.T) {
	dir := t.TempDir()
	cfgPath := filepath.Join(dir, "srv", "config.yaml")
	initial := `# user comment
theme: tokyo-night
servers:
  - host: work
    color: "#909090"
  - host: srv
    color: "#89b4fa"
    url: https://srv.example.com
    token: tok-123
presets:
  - name: Shell
`
	if err := os.MkdirAll(filepath.Dir(cfgPath), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(cfgPath, []byte(initial), 0600); err != nil {
		t.Fatal(err)
	}

	cfg, err := RemoveServer(cfgPath, "work")
	if err != nil {
		t.Fatalf("RemoveServer(work): %v", err)
	}
	if len(cfg.Servers) != 1 || cfg.Servers[0].Host != "srv" {
		t.Fatalf("servers after remove = %+v, want [srv]", cfg.Servers)
	}
	raw, err := os.ReadFile(cfgPath)
	if err != nil {
		t.Fatal(err)
	}
	if string(raw[:14]) != "# user comment" {
		t.Fatalf("expected YAML comment preserved, got:\n%s", string(raw))
	}

	// Refuses to remove the last remaining server.
	if _, err := RemoveServer(cfgPath, "srv"); err == nil {
		t.Fatal("expected error removing last remaining server")
	}
	// Missing server returns error.
	if _, err := RemoveServer(cfgPath, "nonexistent"); err == nil {
		t.Fatal("expected error removing unknown server")
	}
}

func TestUpsertNodeCreatesFreshConfig0600(t *testing.T) {
	cfgPath := filepath.Join(t.TempDir(), "nested", "srv", "config.yaml")
	err := UpsertNode(cfgPath, Server{
		Host:  "srv1",
		URL:   "http://127.0.0.1:8443",
		Token: "fresh-tok",
	})
	if err != nil {
		t.Fatalf("UpsertNode fresh: %v", err)
	}
	st, err := os.Stat(cfgPath)
	if err != nil {
		t.Fatalf("stat: %v", err)
	}
	if st.Mode().Perm() != 0600 {
		t.Fatalf("mode = %04o, want 0600", st.Mode().Perm())
	}
	cfg, err := Load(cfgPath)
	if err != nil {
		t.Fatalf("Load: %v", err)
	}
	h, ok := cfg.Host("srv1")
	if !ok || !h.IsNode() || h.URL != "http://127.0.0.1:8443" || h.Token != "fresh-tok" {
		t.Fatalf("srv1 = %+v (ok=%v)", h, ok)
	}
	if len(cfg.Presets) == 0 {
		t.Fatalf("expected default presets on fresh config")
	}
}

func TestDecodeValidatesNodeURLAndToken(t *testing.T) {
	cases := []struct {
		name    string
		yaml    string
		wantErr bool
	}{
		{
			name: "ssh-only remains valid",
			yaml: "servers:\n  - host: box\n    color: \"#89b4fa\"\n",
		},
		{
			name: "valid https node",
			yaml: "servers:\n  - host: box\n    color: \"#89b4fa\"\n    url: https://box.example.com\n    token: secret123\n",
		},
		{
			name: "valid http node",
			yaml: "servers:\n  - host: box\n    color: \"#89b4fa\"\n    url: http://127.0.0.1:8080\n    token: secret123\n",
		},
		{
			name:    "invalid url scheme",
			yaml:    "servers:\n  - host: box\n    color: \"#89b4fa\"\n    url: ftp://box.example.com\n    token: secret123\n",
			wantErr: true,
		},
		{
			name:    "missing url host",
			yaml:    "servers:\n  - host: box\n    color: \"#89b4fa\"\n    url: https://\n    token: secret123\n",
			wantErr: true,
		},
		{
			name:    "control char in token",
			yaml:    "servers:\n  - host: box\n    color: \"#89b4fa\"\n    url: https://box.example.com\n    token: \"bad\\ntoken\"\n",
			wantErr: true,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			_, err := decode([]byte(tc.yaml))
			if (err != nil) != tc.wantErr {
				t.Fatalf("decode() err = %v, wantErr = %v", err, tc.wantErr)
			}
		})
	}
}
