//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"srv.local/launcher/deploy"
	"srv.local/launcher/internal/config"
)

type fakeProvisionBackend struct {
	ensureCalls   []ProvisionRequest
	updateCalls   []UpdateLimitsRequest
	freezeCalls   []string
	unfreezeCalls []string
	kickCalls     []string
	deleteCalls       []DeleteWorkerRequest
	statsCalls        int
	prepareToolsCalls int

	ensureResp ProvisionResponse
	statsResp  map[string]WorkerStats
	err        error
}

func (f *fakeProvisionBackend) EnsureWorker(_ context.Context, req ProvisionRequest) (ProvisionResponse, error) {
	f.ensureCalls = append(f.ensureCalls, req)
	if f.err != nil {
		return ProvisionResponse{}, f.err
	}
	if f.ensureResp.Socket != "" {
		return f.ensureResp, nil
	}
	return ProvisionResponse{
		Socket: "/run/srv-workers/" + req.ID + "/pty.sock",
		UID:    1050,
		Home:   "/home/srv-u-" + req.ID,
	}, nil
}

func (f *fakeProvisionBackend) UpdateWorker(_ context.Context, req UpdateLimitsRequest) error {
	f.updateCalls = append(f.updateCalls, req)
	return f.err
}

func (f *fakeProvisionBackend) FreezeWorker(_ context.Context, id string) error {
	f.freezeCalls = append(f.freezeCalls, id)
	return f.err
}

func (f *fakeProvisionBackend) UnfreezeWorker(_ context.Context, id string) error {
	f.unfreezeCalls = append(f.unfreezeCalls, id)
	return f.err
}

func (f *fakeProvisionBackend) KickWorker(_ context.Context, id string) error {
	f.kickCalls = append(f.kickCalls, id)
	return f.err
}

func (f *fakeProvisionBackend) DeleteWorker(_ context.Context, req DeleteWorkerRequest) error {
	f.deleteCalls = append(f.deleteCalls, req)
	return f.err
}

func (f *fakeProvisionBackend) WorkerStats(_ context.Context) (map[string]WorkerStats, error) {
	f.statsCalls++
	if f.err != nil {
		return nil, f.err
	}
	return f.statsResp, nil
}

func (f *fakeProvisionBackend) PrepareTools(_ context.Context) error {
	f.prepareToolsCalls++
	return f.err
}

func adminReq(t *testing.T, h http.Handler, method, path string, body any) *httptest.ResponseRecorder {
	t.Helper()
	var r io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			t.Fatal(err)
		}
		r = bytes.NewReader(b)
	}
	req := httptest.NewRequest(method, "http://admin"+path, r)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

func TestAdminHandlerValidation(t *testing.T) {
	fb := &fakeProvisionBackend{}
	h := adminHandler(fb)

	badIDs := []string{"", "../root", "UPPER", "a;rm", "1abc", "a", "this-worker-id-is-way-too-long"}
	for _, id := range badIDs {
		for _, path := range []string{
			"/admin/workers/ensure",
			"/admin/workers/update",
			"/admin/workers/freeze",
			"/admin/workers/unfreeze",
			"/admin/workers/kick",
			"/admin/workers/delete",
		} {
			rec := adminReq(t, h, http.MethodPost, path, map[string]any{"id": id})
			if rec.Code != http.StatusBadRequest {
				t.Fatalf("%s with id=%q: got %d, want 400 (body=%q)", path, id, rec.Code, rec.Body.String())
			}
		}
	}

	badPaths := []string{
		"relative/path",
		"~other",
		"~other/work",
		"~/../etc",
		"~/work/../etc",
		"/tmp/has\x00nul",
		"/tmp/has\nnewline",
		"/tmp/../etc/passwd",
		"/",
		"/root",
		"/root/secrets",
		"/etc",
		"/etc/shadow",
		"/var/lib/srv-gate",
		"/var/lib/srv-gate/grants.json",
		"/var/lib/srv-owner-gate",
		"/var/lib/srv-personal-settings",
		"/var/lib/srv-personal-settings/srv/web.yaml",
		"/opt",
		"/opt/app",
		"/srv/project-archives",
		"/srv/project-archives/repo",
		"/proc",
		"/proc/1/environ",
		"/sys",
		"/sys/fs/cgroup",
		"/dev",
		"/dev/sda",
		"/boot",
		"/usr",
		"/usr/local/bin",
		"/bin",
		"/sbin",
		"/lib",
	}
	for _, dir := range badPaths {
		rec := adminReq(t, h, http.MethodPost, "/admin/workers/ensure", ProvisionRequest{
			ID:          "vasya",
			AllowedDirs: []string{dir},
		})
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("ensure with allowed_dir=%q: got %d, want 400 (body=%q)", dir, rec.Code, rec.Body.String())
		}
	}

	// Symlink escaping to a protected directory must also be rejected.
	tmp := t.TempDir()
	escapeLink := filepath.Join(tmp, "escape")
	if err := os.Symlink("/etc", escapeLink); err != nil {
		t.Fatal(err)
	}
	rec := adminReq(t, h, http.MethodPost, "/admin/workers/ensure", ProvisionRequest{
		ID:          "vasya",
		AllowedDirs: []string{escapeLink},
	})
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("ensure with symlink to /etc: got %d, want 400", rec.Code)
	}

	// Negative or absurd memory/CPU limits must be rejected with 400.
	badLimits := []ProvisionRequest{
		{ID: "vasya", MemoryMB: -1},
		{ID: "vasya", MemoryMB: 9999999},
		{ID: "vasya", CPUPercent: -5},
		{ID: "vasya", CPUPercent: 99999},
	}
	for _, req := range badLimits {
		rec := adminReq(t, h, http.MethodPost, "/admin/workers/ensure", req)
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("ensure with %+v: got %d, want 400", req, rec.Code)
		}
	}

	// Unknown route -> 404, wrong method -> 405.
	if rec := adminReq(t, h, http.MethodGet, "/admin/workers/nope", nil); rec.Code != http.StatusNotFound {
		t.Fatalf("unknown route: got %d, want 404", rec.Code)
	}
	if rec := adminReq(t, h, http.MethodGet, "/admin/workers/ensure", nil); rec.Code != http.StatusMethodNotAllowed {
		t.Fatalf("GET ensure: got %d, want 405", rec.Code)
	}
	if rec := adminReq(t, h, http.MethodPost, "/admin/workers/stats", map[string]any{}); rec.Code != http.StatusMethodNotAllowed {
		t.Fatalf("POST stats: got %d, want 405", rec.Code)
	}

	if len(fb.ensureCalls) != 0 || len(fb.updateCalls) != 0 || len(fb.freezeCalls) != 0 || len(fb.deleteCalls) != 0 {
		t.Fatalf("backend should not have been called on invalid inputs")
	}
}

func TestAdminHandlerLifecycle(t *testing.T) {
	fb := &fakeProvisionBackend{
		statsResp: map[string]WorkerStats{
			"vasya": {MemoryBytes: 128 << 20, CPUUsec: 42000, Active: true, UID: 1050},
		},
	}
	h := adminHandler(fb)

	// 1. ensure (including ~ and ~/work normalization against /home/srv-u-<id>)
	rec := adminReq(t, h, http.MethodPost, "/admin/workers/ensure", ProvisionRequest{
		ID:          "vasya",
		MemoryMB:    2048,
		CPUPercent:  200,
		AllowedDirs: []string{"~", "~/work/", "/srv/projects/app/"},
	})
	if rec.Code != http.StatusOK {
		t.Fatalf("ensure: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	var ensureResp ProvisionResponse
	if err := json.Unmarshal(rec.Body.Bytes(), &ensureResp); err != nil {
		t.Fatal(err)
	}
	if ensureResp.Socket != "/run/srv-workers/vasya/pty.sock" || ensureResp.UID != 1050 || ensureResp.Home != "/home/srv-u-vasya" {
		t.Fatalf("unexpected ensureResp: %+v", ensureResp)
	}
	wantEnsureDirs := []string{"/home/srv-u-vasya", "/home/srv-u-vasya/work", "/srv/projects/app"}
	if len(fb.ensureCalls) != 1 || !reflect.DeepEqual(fb.ensureCalls[0].AllowedDirs, wantEnsureDirs) {
		t.Fatalf("unexpected ensureCalls: %+v", fb.ensureCalls)
	}

	// 2. update
	rec = adminReq(t, h, http.MethodPost, "/admin/workers/update", UpdateLimitsRequest{
		ID:           "vasya",
		MemoryMB:     4096,
		CPUPercent:   150,
		AllowedDirs:  []string{"/srv/projects/app", "/srv/projects/api"},
		PreviousDirs: []string{"/srv/projects/old"},
	})
	if rec.Code != http.StatusNoContent {
		t.Fatalf("update: got %d, want 204 (%s)", rec.Code, rec.Body.String())
	}
	if len(fb.updateCalls) != 1 || fb.updateCalls[0].MemoryMB != 4096 || fb.updateCalls[0].CPUPercent != 150 {
		t.Fatalf("unexpected updateCalls: %+v", fb.updateCalls)
	}

	// 3. freeze
	rec = adminReq(t, h, http.MethodPost, "/admin/workers/freeze", map[string]string{"id": "vasya"})
	if rec.Code != http.StatusNoContent {
		t.Fatalf("freeze: got %d, want 204", rec.Code)
	}
	if !reflect.DeepEqual(fb.freezeCalls, []string{"vasya"}) {
		t.Fatalf("unexpected freezeCalls: %+v", fb.freezeCalls)
	}

	// 4. unfreeze
	rec = adminReq(t, h, http.MethodPost, "/admin/workers/unfreeze", map[string]string{"id": "vasya"})
	if rec.Code != http.StatusNoContent {
		t.Fatalf("unfreeze: got %d, want 204", rec.Code)
	}
	if !reflect.DeepEqual(fb.unfreezeCalls, []string{"vasya"}) {
		t.Fatalf("unexpected unfreezeCalls: %+v", fb.unfreezeCalls)
	}

	// 5. kick
	rec = adminReq(t, h, http.MethodPost, "/admin/workers/kick", map[string]string{"id": "vasya"})
	if rec.Code != http.StatusNoContent {
		t.Fatalf("kick: got %d, want 204", rec.Code)
	}
	if !reflect.DeepEqual(fb.kickCalls, []string{"vasya"}) {
		t.Fatalf("unexpected kickCalls: %+v", fb.kickCalls)
	}

	// 6. stats
	rec = adminReq(t, h, http.MethodGet, "/admin/workers/stats", nil)
	if rec.Code != http.StatusOK {
		t.Fatalf("stats: got %d, want 200", rec.Code)
	}
	var stats map[string]WorkerStats
	if err := json.Unmarshal(rec.Body.Bytes(), &stats); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(stats, fb.statsResp) {
		t.Fatalf("stats mismatch: got %+v, want %+v", stats, fb.statsResp)
	}

	// 7. delete
	rec = adminReq(t, h, http.MethodPost, "/admin/workers/delete", DeleteWorkerRequest{
		ID:           "vasya",
		PurgeFiles:   true,
		PreviousDirs: []string{"/srv/projects/app"},
	})
	if rec.Code != http.StatusNoContent {
		t.Fatalf("delete: got %d, want 204", rec.Code)
	}
	if len(fb.deleteCalls) != 1 || !fb.deleteCalls[0].PurgeFiles || fb.deleteCalls[0].ID != "vasya" {
		t.Fatalf("unexpected deleteCalls: %+v", fb.deleteCalls)
	}
}

func TestAdminSocketWiringInServeZone(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "config"))

	ipcDir := filepath.Join(home, "ipc")
	if err := os.MkdirAll(ipcDir, 0750); err != nil {
		t.Fatal(err)
	}
	workerSock := filepath.Join(ipcDir, "pty.sock")
	adminSock := filepath.Join(ipcDir, "admin.sock")

	cfg := settings{
		Domain:  "srv.example.net",
		Path:    "abcdefghijkl",
		Key:     strings.Repeat("k", 32),
		Signing: strings.Repeat("s", 32),
		Listen:  "127.0.0.1:18787",
	}
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() {
		done <- serveZone(ctx, cfg, newHub(config.Config{}), zones{
			workerSocket: workerSock,
			adminSocket:  adminSock,
			personal:     true,
		})
	}()
	defer func() {
		cancel()
		select {
		case err := <-done:
			if err != nil {
				t.Errorf("serveZone exited with error: %v", err)
			}
		case <-time.After(3 * time.Second):
			t.Errorf("serveZone did not exit")
		}
	}()

	tr := &http.Transport{
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			return (&net.Dialer{Timeout: time.Second}).DialContext(ctx, "unix", adminSock)
		},
	}
	defer tr.CloseIdleConnections()
	client := &http.Client{Transport: tr, Timeout: 2 * time.Second}

	deadline := time.Now().Add(3 * time.Second)
	for {
		res, err := client.Post("http://admin/admin/workers/freeze", "application/json", strings.NewReader(`{"id":"../bad"}`))
		if err == nil {
			res.Body.Close()
			if res.StatusCode != http.StatusBadRequest {
				t.Fatalf("admin socket validation status: got %d, want 400", res.StatusCode)
			}
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("admin socket did not become ready: %v", err)
		}
		time.Sleep(20 * time.Millisecond)
	}

	st, err := os.Stat(adminSock)
	if err != nil {
		t.Fatal(err)
	}
	if st.Mode().Perm() != 0660 {
		t.Fatalf("admin socket mode: got %04o, want 0660", st.Mode().Perm())
	}
}

func TestDeployNodeScriptSyntax(t *testing.T) {
	scriptPath := filepath.Join("..", "..", "deploy", "srv-node.sh")
	b, err := os.ReadFile(scriptPath)
	if err != nil {
		t.Fatalf("read deploy/srv-node.sh: %v", err)
	}
	content := string(b)
	required := []string{
		"ProtectProc=invisible",
		"PrivateTmp=yes",
		"NoNewPrivileges=yes",
		"RestrictSUIDSGID=yes",
		"Delegate=yes",
		"SRV_PTY_CGROUP=1",
		"Requires=srv-team-net.service",
		"After=srv-team-net.service",
		"InaccessiblePaths=-/root -/var/lib/srv-gate -/var/lib/srv-owner-gate -/var/lib/srv-personal-settings -/opt -/srv/project-archives",
		`ExecStartPre=+/bin/sh -c 'uid=\$(id -u srv-u-%i); /usr/sbin/nft add element inet srv_team_local blocked_uids { "\$uid" } 2>/dev/null || true'`,
		"set blocked_uids",
		"type uid",
		"--admin-socket /run/srv-personal-ipc/admin.sock",
		"--admin-upstream /run/srv-personal-ipc/admin.sock",
		"SRV_NODE_JOIN=",
	}
	for _, want := range required {
		if !strings.Contains(content, want) {
			t.Fatalf("deploy/srv-node.sh missing required directive %q", want)
		}
	}

	cmd := exec.Command("sh", "-n", scriptPath)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("sh -n deploy/srv-node.sh failed: %v\n%s", err, out)
	}

	if joinURL, ok := parseNodeJoinLine("ok\nSRV_NODE_JOIN=https://srv.1.2.3.4.sslip.io/?key=secret123\ndone\n"); !ok || joinURL != "https://srv.1.2.3.4.sslip.io/?key=secret123" {
		t.Fatalf("parseNodeJoinLine failed: got (%q, %v)", joinURL, ok)
	}
	if deploy.NodeScript != content {
		t.Fatalf("embedded deploy.NodeScript differs from deploy/srv-node.sh")
	}
	if err := DeployNode(nil); err == nil {
		t.Fatalf("DeployNode(nil) should fail")
	}
	if err := DeployNode([]string{"srv2", "--domain", "bad domain"}); err == nil {
		t.Fatalf("DeployNode with bad domain should fail")
	}
}
