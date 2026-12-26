//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestSuperrootPathGuardAndLiveApprovalLifecycle(t *testing.T) {
	tmp := t.TempDir()
	protectedDir := filepath.Join(tmp, "superroot-srv")
	publicDir := filepath.Join(tmp, "shared-sandbox")
	if err := os.MkdirAll(protectedDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(publicDir, 0o755); err != nil {
		t.Fatal(err)
	}
	secretFile := filepath.Join(protectedDir, "secret.txt")
	if err := os.WriteFile(secretFile, []byte("top-secret-code\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	store, err := NewGrantStore(filepath.Join(tmp, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	ownerSock := filepath.Join(tmp, "owner.sock")
	ownerSrv := &server{
		personal: true,
		worker:   true,
		h:        newHub(config.Config{}),
	}
	ownerListener, err := openUnixEndpoint(ownerSock, 0o600)
	if err != nil {
		t.Fatal(err)
	}
	ownerHTTP := &http.Server{Handler: ownerSrv.handler(true)}
	go ownerHTTP.Serve(ownerListener)
	t.Cleanup(func() {
		ownerHTTP.Close()
		ownerListener.Close()
	})

	gw := &server{
		cfg: settings{
			Domain:      "srv.test",
			DomainEntry: true,
			Path:        "abcdef123456",
			Key:         "owner-superroot-secret-key",
			Signing:     "signing-secret-123456789012345678901234567890",
			Listen:      "127.0.0.1:0",
		},
		grants:     store,
		ownerProxy: workerProxy(ownerSock),
		failures:   map[string]attempt{},
		retire:     make(chan struct{}),
	}
	gw.pathGuard().SetProtectedPaths([]string{protectedDir})
	h := gw.handler(false)

	doJSON := func(method, target, token string, body any) *httptest.ResponseRecorder {
		var rdr *bytes.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			rdr = bytes.NewReader(b)
		} else {
			rdr = bytes.NewReader(nil)
		}
		req := httptest.NewRequest(method, "https://srv.test"+target, rdr)
		req.Host = "srv.test"
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		rec := httptest.NewRecorder()
		h.ServeHTTP(rec, req)
		return rec
	}

	// 1. Super Root creates a Full Server grant ("hydro")
	rec := doJSON(http.MethodPost, "/api/admin/grants", gw.cfg.Key, map[string]any{
		"id":          "hydro",
		"label":       "Hydro",
		"full_access": true,
	})
	if rec.Code != http.StatusCreated {
		t.Fatalf("create grant status %d: %s", rec.Code, rec.Body.String())
	}
	var gv GrantView
	if err := json.Unmarshal(rec.Body.Bytes(), &gv); err != nil {
		t.Fatal(err)
	}
	hydroTok := gv.Token

	// 2. Hydro CAN freely access non-protected folder
	if rec := doJSON(http.MethodGet, "/api/files?path="+publicDir, hydroTok, nil); rec.Code != http.StatusOK {
		t.Fatalf("expected 200 on non-protected dir, got %d: %s", rec.Code, rec.Body.String())
	}

	// 3. Hydro tries to open a session in Super Root's protected folder -> 403 superroot_approval_required!
	rec = doJSON(http.MethodPost, "/api/sessions", hydroTok, map[string]any{
		"host":  "local",
		"dir":   protectedDir,
		"agent": "shell",
	})
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for protected dir session, got %d: %s", rec.Code, rec.Body.String())
	}
	var blockResp struct {
		Code          string `json:"code"`
		RequestID     string `json:"request_id"`
		ProtectedRoot string `json:"protected_root"`
		Status        string `json:"status"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &blockResp); err != nil {
		t.Fatal(err)
	}
	if blockResp.Code != "superroot_approval_required" || blockResp.RequestID == "" {
		t.Fatalf("unexpected block payload: %+v", blockResp)
	}

	// 4. Hydro tries to bypass from another directory via `POST /api/exec` referencing protectedDir -> STILL BLOCKED!
	rec = doJSON(http.MethodPost, "/api/exec", hydroTok, map[string]any{
		"dir": publicDir,
		"cmd": "cat " + secretFile,
	})
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 on cross-dir exec referencing protectedDir, got %d: %s", rec.Code, rec.Body.String())
	}

	// 5. Super Root sees pending request in GET /api/admin/access-requests (hydro gets 404 on admin route!)
	if rec := doJSON(http.MethodGet, "/api/admin/access-requests", hydroTok, nil); rec.Code != http.StatusNotFound {
		t.Fatalf("hydro must not access admin requests, got %d", rec.Code)
	}
	rec = doJSON(http.MethodGet, "/api/admin/access-requests", gw.cfg.Key, nil)
	if rec.Code != http.StatusOK {
		t.Fatalf("admin list requests failed: %d %s", rec.Code, rec.Body.String())
	}
	var listResp struct {
		Requests []AccessRequest `json:"requests"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &listResp)
	if len(listResp.Requests) != 1 || listResp.Requests[0].Status != "pending" {
		t.Fatalf("expected 1 deduplicated pending request, got %+v", listResp.Requests)
	}

	// 6. Super Root approves VIEW ONLY (`read_only`): Hydro can read/list files, CANNOT write or spawn root shell!
	rec = doJSON(http.MethodPost, "/api/admin/access-requests/"+blockResp.RequestID+"/decide", gw.cfg.Key, map[string]any{
		"decision": "read_only",
	})
	if rec.Code != http.StatusOK {
		t.Fatalf("decide read_only failed: %d %s", rec.Code, rec.Body.String())
	}
	if rec := doJSON(http.MethodGet, "/api/files?path="+protectedDir, hydroTok, nil); rec.Code != http.StatusOK {
		t.Fatalf("expected read_only list 200, got %d: %s", rec.Code, rec.Body.String())
	}
	rec = doJSON(http.MethodPost, "/api/files/write?path="+secretFile, hydroTok, map[string]any{
		"content": "hacked",
	})
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected write 403 under read_only, got %d: %s", rec.Code, rec.Body.String())
	}
	var writeReq struct {
		RequestID string `json:"request_id"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &writeReq)

	// 7. Super Root upgrades to FULL ACCESS (`full`): Hydro can now write!
	rec = doJSON(http.MethodPost, "/api/admin/access-requests/"+writeReq.RequestID+"/decide", gw.cfg.Key, map[string]any{
		"decision": "full",
	})
	if rec.Code != http.StatusOK {
		t.Fatalf("decide full failed: %d %s", rec.Code, rec.Body.String())
	}
	if rec := doJSON(http.MethodPost, "/api/files/write?path="+secretFile, hydroTok, map[string]any{
		"content": "approved-edit\n",
	}); rec.Code != http.StatusOK {
		t.Fatalf("expected write 200 after full approval, got %d: %s", rec.Code, rec.Body.String())
	}

	// 8. Super Root revokes path grant -> Hydro is blocked again immediately!
	rec = doJSON(http.MethodDelete, "/api/admin/grants/hydro/paths?path="+protectedDir, gw.cfg.Key, nil)
	if rec.Code != http.StatusOK {
		t.Fatalf("revoke path failed: %d %s", rec.Code, rec.Body.String())
	}
	if rec := doJSON(http.MethodGet, "/api/files?path="+protectedDir, hydroTok, nil); rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 after revoke, got %d: %s", rec.Code, rec.Body.String())
	}
}
