package ssh

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestCachedFolderVisibility(t *testing.T) {
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	path := filepath.Join(t.TempDir(), "config.yaml")
	template, err := os.ReadFile("../../config.yaml")
	if err != nil {
		t.Fatal(err)
	}
	if err = os.WriteFile(path, template, 0600); err != nil {
		t.Fatal(err)
	}
	const host = "srv1"
	const home = "/home/worker"
	dirs := []string{"~/work"}
	for _, name := range ignoredDirs {
		dirs = append(dirs, "~/"+name, "~/"+name+"/nested")
	}
	legacy, err := json.Marshal(dirs)
	if err != nil {
		t.Fatal(err)
	}
	if err = config.Atomic(cachePath(host), legacy); err != nil {
		t.Fatal(err)
	}
	cfg, err := config.Load(path)
	if err != nil {
		t.Fatal(err)
	}
	h, _ := cfg.Host(host)
	p := Projects(h)
	if len(p) != 2 || p[1].Dir != "~/work" {
		t.Fatal("old cache leaked unwanted paths", p)
	}
	cfg, err = config.SetFolder(path, host, home+"/work", home, true)
	if err != nil {
		t.Fatal(err)
	}
	if err = saveCache(path, host, &projectCache{Home: home, Dirs: dirs}); err != nil {
		t.Fatal(err)
	}
	cache, err := readCache(host)
	if err != nil || cache.Home != home || len(cache.Dirs) != 0 {
		t.Fatal(cache, err)
	}
	cfg, err = config.SetFolder(path, host, "~/work", home, false)
	if err != nil {
		t.Fatal(err)
	}
	h, _ = cfg.Host(host)
	if len(h.Hidden) != 0 || !slices.Equal(h.Pinned, []string{"~/work"}) {
		t.Fatal(h)
	}
	cfg, err = config.SetFolder(path, host, "~/Music", home, false)
	if err != nil {
		t.Fatal(err)
	}
	h, _ = cfg.Host(host)
	if p = Projects(h); len(p) != 3 || p[1].Dir != "~/Music" {
		t.Fatal("explicit pins must take priority", p)
	}
}
