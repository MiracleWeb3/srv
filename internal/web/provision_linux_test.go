//go:build linux

package web

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestLinuxProvisionerCommands(t *testing.T) {
	type cmdCall struct {
		name string
		args []string
	}
	var calls []cmdCall
	userExists := false
	removedPaths := []string{}

	p := &linuxProvisioner{
		runFn: func(_ context.Context, name string, args ...string) ([]byte, error) {
			if name == "sh" || name == "/bin/sh" || name == "bash" || name == "/bin/bash" {
				t.Fatalf("shell invocation forbidden: %s %v", name, args)
			}
			calls = append(calls, cmdCall{name: name, args: append([]string{}, args...)})
			if name == "useradd" {
				userExists = true
			}
			return nil, nil
		},
		lookupUIDFn: func(_ context.Context, username string) (int, error) {
			if !userExists {
				return 0, errors.New("no such user")
			}
			if username == "srv-u-vasya" {
				return 1051, nil
			}
			if username == "srv-u-petya" {
				return 1052, nil
			}
			return 0, errors.New("unknown user")
		},
		waitSocketFn: func(_ context.Context, _ string) error { return nil },
		removeAllFn: func(path string) error {
			removedPaths = append(removedPaths, path)
			return nil
		},
	}

	hasCall := func(name string, contains ...string) bool {
		for _, c := range calls {
			if c.name != name {
				continue
			}
			joined := strings.Join(c.args, " ")
			ok := true
			for _, sub := range contains {
				if !strings.Contains(joined, sub) {
					ok = false
					break
				}
			}
			if ok {
				return true
			}
		}
		return false
	}

	ctx := context.Background()

	// Protected paths must be rejected directly by linuxProvisioner too.
	for _, bad := range []string{"/root", "/etc", "/var/lib/srv-gate", "/var/lib/srv-owner-gate", "/var/lib/srv-personal-settings", "/opt", "/srv/project-archives", "/proc", "/sys", "/dev", "/boot", "/usr", "/bin", "/sbin", "/lib"} {
		if _, err := p.EnsureWorker(ctx, ProvisionRequest{ID: "vasya", AllowedDirs: []string{bad}}); err == nil {
			t.Fatalf("EnsureWorker accepted protected path %q", bad)
		}
	}
	if len(calls) != 0 {
		t.Fatalf("no commands should run on rejected paths, got %+v", calls)
	}

	// EnsureWorker
	resp, err := p.EnsureWorker(ctx, ProvisionRequest{
		ID:          "vasya",
		MemoryMB:    2048,
		CPUPercent:  200,
		AllowedDirs: []string{"/srv/projects/demo"},
	})
	if err != nil {
		t.Fatalf("EnsureWorker: %v", err)
	}
	if resp.UID != 1051 || resp.Home != "/home/srv-u-vasya" || resp.Socket != "/run/srv-workers/vasya/pty.sock" {
		t.Fatalf("unexpected resp: %+v", resp)
	}
	if !hasCall("useradd", "--create-home", "--home-dir /home/srv-u-vasya", "srv-u-vasya") {
		t.Fatalf("missing useradd call: %+v", calls)
	}
	if !hasCall("install", "-d", "-o srv-u-vasya", "-g srv-u-vasya", "-m 0700", "/home/srv-u-vasya") {
		t.Fatalf("missing home install -d call: %+v", calls)
	}
	if !hasCall("install", "-d", "-o srv-u-vasya", "-g srv-gate", "-m 2750", "/run/srv-workers/vasya") {
		t.Fatalf("missing socket dir install -d call: %+v", calls)
	}
	if !hasCall("nft", "add element inet srv_team_local blocked_uids { 1051 }") {
		t.Fatalf("missing nft add element call: %+v", calls)
	}
	if !hasCall("setfacl", "-R", "-m u:srv-u-vasya:rwX", "-m d:u:srv-u-vasya:rwX", "/srv/projects/demo") {
		t.Fatalf("missing setfacl grant call: %+v", calls)
	}
	if !hasCall("systemctl", "enable --now srv-worker@vasya.service") {
		t.Fatalf("missing systemctl enable call: %+v", calls)
	}
	if !hasCall("systemctl", "set-property srv-worker@vasya.service", "MemoryMax=2048M", "CPUQuota=200%") {
		t.Fatalf("missing systemctl set-property call: %+v", calls)
	}

	// UpdateWorker: removes old ACL, adds new ACL, updates limits
	calls = nil
	if err := p.UpdateWorker(ctx, UpdateLimitsRequest{
		ID:           "vasya",
		MemoryMB:     1024,
		CPUPercent:   100,
		AllowedDirs:  []string{"/srv/projects/newdir"},
		PreviousDirs: []string{"/srv/projects/demo"},
	}); err != nil {
		t.Fatalf("UpdateWorker: %v", err)
	}
	if !hasCall("systemctl", "set-property srv-worker@vasya.service", "MemoryMax=1024M", "CPUQuota=100%") {
		t.Fatalf("missing update set-property: %+v", calls)
	}
	if !hasCall("setfacl", "-R", "-x u:srv-u-vasya", "-x d:u:srv-u-vasya", "/srv/projects/demo") {
		t.Fatalf("missing setfacl revoke: %+v", calls)
	}
	if !hasCall("setfacl", "-R", "-m u:srv-u-vasya:rwX", "-m d:u:srv-u-vasya:rwX", "/srv/projects/newdir") {
		t.Fatalf("missing setfacl grant: %+v", calls)
	}

	// Freeze / Unfreeze / Kick (Kick waits for worker socket readiness)
	calls = nil
	var waitedSock string
	p.waitSocketFn = func(_ context.Context, sock string) error {
		waitedSock = sock
		return nil
	}
	if err := p.FreezeWorker(ctx, "vasya"); err != nil {
		t.Fatal(err)
	}
	if err := p.UnfreezeWorker(ctx, "vasya"); err != nil {
		t.Fatal(err)
	}
	if err := p.KickWorker(ctx, "vasya"); err != nil {
		t.Fatal(err)
	}
	if waitedSock != "/run/srv-workers/vasya/pty.sock" {
		t.Fatalf("KickWorker waited on %q, want /run/srv-workers/vasya/pty.sock", waitedSock)
	}
	if !hasCall("systemctl", "freeze srv-worker@vasya.service") ||
		!hasCall("systemctl", "thaw srv-worker@vasya.service") ||
		!hasCall("systemctl", "restart srv-worker@vasya.service") {
		t.Fatalf("missing lifecycle systemctl calls: %+v", calls)
	}

	// DeleteWorker with PurgeFiles=false locks account instead of userdel -r.
	calls = nil
	removedPaths = nil
	if err := p.DeleteWorker(ctx, DeleteWorkerRequest{
		ID:           "vasya",
		PurgeFiles:   false,
		PreviousDirs: []string{"/srv/projects/newdir"},
	}); err != nil {
		t.Fatal(err)
	}
	if !hasCall("usermod", "-L -s /usr/sbin/nologin srv-u-vasya") || hasCall("userdel") {
		t.Fatalf("expected usermod lock without userdel, got %+v", calls)
	}

	// DeleteWorker with PurgeFiles=true
	calls = nil
	removedPaths = nil
	if err := p.DeleteWorker(ctx, DeleteWorkerRequest{
		ID:           "vasya",
		PurgeFiles:   true,
		PreviousDirs: []string{"/srv/projects/newdir"},
	}); err != nil {
		t.Fatal(err)
	}
	if !hasCall("systemctl", "stop srv-worker@vasya.service") ||
		!hasCall("systemctl", "disable srv-worker@vasya.service") {
		t.Fatalf("missing stop/disable calls: %+v", calls)
	}
	if !hasCall("nft", "delete element inet srv_team_local blocked_uids { 1051 }") {
		t.Fatalf("missing nft delete element call: %+v", calls)
	}
	if !hasCall("setfacl", "-R", "-x u:srv-u-vasya", "/srv/projects/newdir") {
		t.Fatalf("missing setfacl cleanup on delete: %+v", calls)
	}
	if !hasCall("userdel", "-r srv-u-vasya") {
		t.Fatalf("missing userdel -r call: %+v", calls)
	}
	if len(removedPaths) != 1 || removedPaths[0] != "/run/srv-workers/vasya" {
		t.Fatalf("expected socket dir cleanup, got %+v", removedPaths)
	}

	// WorkerStats reads cgroup v2 files cleanly (active + frozen).
	cgRoot := t.TempDir()
	runRoot := t.TempDir()
	unitDir := filepath.Join(cgRoot, "srv-worker@vasya.service")
	if err := os.MkdirAll(unitDir, 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(unitDir, "memory.current"), []byte("52428800\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(unitDir, "cpu.stat"), []byte("usage_usec 987654\nuser_usec 500000\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(unitDir, "cgroup.procs"), []byte("12345\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(unitDir, "cgroup.freeze"), []byte("0\n"), 0644); err != nil {
		t.Fatal(err)
	}

	frozenDir := filepath.Join(cgRoot, "srv-worker@petya.service")
	if err := os.MkdirAll(frozenDir, 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(frozenDir, "memory.current"), []byte("1048576\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(frozenDir, "cgroup.procs"), []byte("22222\n"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(frozenDir, "cgroup.freeze"), []byte("1\n"), 0644); err != nil {
		t.Fatal(err)
	}

	p.cgroupBase = cgRoot
	p.workersRunDir = runRoot
	stats, err := p.WorkerStats(ctx)
	if err != nil {
		t.Fatal(err)
	}
	got, ok := stats["vasya"]
	if !ok {
		t.Fatalf("missing vasya in stats: %+v", stats)
	}
	if got.MemoryBytes != 52428800 || got.CPUUsec != 987654 || !got.Active || got.UID != 1051 {
		t.Fatalf("unexpected stats for vasya: %+v", got)
	}
	gotFrozen, ok := stats["petya"]
	if !ok {
		t.Fatalf("missing petya in stats: %+v", stats)
	}
	if gotFrozen.Active || gotFrozen.MemoryBytes != 1048576 || gotFrozen.UID != 1052 {
		t.Fatalf("unexpected stats for frozen petya: %+v", gotFrozen)
	}
}

func TestSharedToolsSyncLinkingAndEnv(t *testing.T) {
	ownerHome := t.TempDir()
	workerHome := t.TempDir()

	for _, dir := range []string{
		".local/bin",
		".jcode",
		".config/jcode",
		".claude",
		".codex",
		".gemini/antigravity-cli",
		".config/antigravity",
		".omx",
		".secrets",
	} {
		if err := os.MkdirAll(filepath.Join(ownerHome, dir), 0700); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(ownerHome, ".jcode/openai-auth.json"), []byte(`{"ok":true}`), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(ownerHome, ".claude.json"), []byte(`{}`), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(ownerHome, ".secrets/claude_code.oauth_token"), []byte("tok-secret\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(ownerHome, ".local/bin/jcode"), []byte("#!/bin/sh\n"), 0700); err != nil {
		t.Fatal(err)
	}

	// Pre-existing bloated worker .jcode directory should be replaced by symlink when shared.
	bloated := filepath.Join(workerHome, ".jcode")
	if err := os.MkdirAll(bloated, 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(bloated, "old"), []byte("bloat"), 0600); err != nil {
		t.Fatal(err)
	}

	// 1. Default (no isolated agents): all tools point to ownerHome.
	if err := reconcileWorkerToolLinks(workerHome, ownerHome, os.Getuid(), os.Getgid(), nil); err != nil {
		t.Fatalf("reconcileWorkerToolLinks shared: %v", err)
	}
	for rel, want := range map[string]string{
		".jcode":              filepath.Join(ownerHome, ".jcode"),
		".config/jcode":       filepath.Join(ownerHome, ".config/jcode"),
		".claude":             filepath.Join(ownerHome, ".claude"),
		".claude.json":        filepath.Join(ownerHome, ".claude.json"),
		".codex":              filepath.Join(ownerHome, ".codex"),
		".gemini":             filepath.Join(ownerHome, ".gemini"),
		".config/antigravity": filepath.Join(ownerHome, ".config/antigravity"),
		".omx":                filepath.Join(ownerHome, ".omx"),
	} {
		got, err := os.Readlink(filepath.Join(workerHome, rel))
		if err != nil || got != want {
			t.Fatalf("symlink %s = %q (err=%v), want %q", rel, got, err, want)
		}
	}

	// 2. Isolate only "agy": .gemini and .config/antigravity become real dirs; others stay linked.
	if err := reconcileWorkerToolLinks(workerHome, ownerHome, os.Getuid(), os.Getgid(), []string{"agy"}); err != nil {
		t.Fatalf("reconcileWorkerToolLinks isolated agy: %v", err)
	}
	for _, rel := range []string{".gemini", ".config/antigravity"} {
		fi, err := os.Lstat(filepath.Join(workerHome, rel))
		if err != nil || fi.Mode()&os.ModeSymlink != 0 || !fi.IsDir() {
			t.Fatalf("expected isolated real dir for %s, got fi=%v err=%v", rel, fi, err)
		}
	}
	if got, err := os.Readlink(filepath.Join(workerHome, ".jcode")); err != nil || got != filepath.Join(ownerHome, ".jcode") {
		t.Fatalf(".jcode should remain shared, got %q err=%v", got, err)
	}

	// 3. Remove "agy" isolation: symlinks are restored cleanly.
	if err := reconcileWorkerToolLinks(workerHome, ownerHome, os.Getuid(), os.Getgid(), nil); err != nil {
		t.Fatalf("reconcileWorkerToolLinks restore: %v", err)
	}
	if got, err := os.Readlink(filepath.Join(workerHome, ".gemini")); err != nil || got != filepath.Join(ownerHome, ".gemini") {
		t.Fatalf(".gemini should be restored to symlink, got %q err=%v", got, err)
	}

	// 4. Permission sync adds group rx/rw without opening 'other' bits.
	if err := syncSharedToolsWithGID(ownerHome, os.Getgid(), true); err != nil {
		t.Fatalf("syncSharedToolsWithGID: %v", err)
	}
	if st, err := os.Stat(filepath.Join(ownerHome, ".jcode/openai-auth.json")); err != nil || st.Mode().Perm() != 0660 {
		t.Fatalf("openai-auth.json perm = %v err=%v, want 0660", st.Mode().Perm(), err)
	}
	if st, err := os.Stat(filepath.Join(ownerHome, ".secrets/claude_code.oauth_token")); err != nil || st.Mode().Perm() != 0640 {
		t.Fatalf("oauth_token perm = %v err=%v, want 0640", st.Mode().Perm(), err)
	}
	if st, err := os.Stat(filepath.Join(ownerHome, ".local/bin/jcode")); err != nil || st.Mode().Perm() != 0750 {
		t.Fatalf("bin/jcode perm = %v err=%v, want 0750", st.Mode().Perm(), err)
	}

	// 5. Env selection respects isolated_agents.
	envDefault := applySharedToolEnv([]string{"PATH=/usr/bin", "JCODE_HOME=/stale"}, nil, ownerHome)
	envMap := func(kv []string) map[string]string {
		m := map[string]string{}
		for _, item := range kv {
			if k, v, ok := strings.Cut(item, "="); ok {
				m[k] = v
			}
		}
		return m
	}
	m1 := envMap(envDefault)
	if m1["JCODE_HOME"] != filepath.Join(ownerHome, ".jcode") ||
		m1["CODEX_HOME"] != filepath.Join(ownerHome, ".codex") ||
		m1["ANTIGRAVITY_APP_DATA_DIR"] != filepath.Join(ownerHome, ".gemini/antigravity-cli") ||
		m1["CLAUDE_CODE_OAUTH_TOKEN"] != "tok-secret" ||
		m1["SRV_TOOLS_BIN"] != filepath.Join(ownerHome, ".local/bin") {
		t.Fatalf("unexpected default shared env: %+v", m1)
	}
	m2 := envMap(applySharedToolEnv([]string{"PATH=/usr/bin", "ANTIGRAVITY_APP_DATA_DIR=/stale"}, []string{"agy"}, ownerHome))
	if _, ok := m2["ANTIGRAVITY_APP_DATA_DIR"]; ok {
		t.Fatalf("isolated agy should not get ANTIGRAVITY_APP_DATA_DIR: %+v", m2)
	}
	if m2["JCODE_HOME"] != filepath.Join(ownerHome, ".jcode") || m2["CLAUDE_CODE_OAUTH_TOKEN"] != "tok-secret" {
		t.Fatalf("non-isolated tools should stay shared when only agy is isolated: %+v", m2)
	}
}
