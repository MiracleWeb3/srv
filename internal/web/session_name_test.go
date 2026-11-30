//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestSessionNamingCreateRenameRestartAndReadOnly(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("SHELL", "/bin/bash")
	probe := filepath.Join(dir, "probe")
	if err := os.WriteFile(probe, []byte("#!/bin/sh\nsleep 30\n"), 0700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "Probe", Command: []string{probe}}}})
	store, err := NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:           "rouser",
		Status:       "active",
		Token:        "ro-token-1234567890abcdef",
		ReadOnly:     true,
		AllowWeb:     true,
		AllowDesktop: true,
	}); err != nil {
		t.Fatal(err)
	}
	cfg := settings{Domain: "example.test", Path: "panel", Key: "owner-secret-key-12345", Signing: "signing-secret-for-name-test-1234"}
	s := &server{cfg: cfg, h: h, grants: store, failures: map[string]attempt{}, worker: true}
	handler := s.handler(false)

	call := func(method, route string, body any, token string) *httptest.ResponseRecorder {
		t.Helper()
		var buf bytes.Buffer
		if body != nil {
			_ = json.NewEncoder(&buf).Encode(body)
		}
		req := httptest.NewRequest(method, "https://"+cfg.Domain+"/"+route, &buf)
		req.Header.Set("Authorization", "Bearer "+token)
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		return w
	}

	// 1. Create session with initial name.
	w := call(http.MethodPost, "api/sessions", Launch{Host: "local", Dir: dir, Agent: "Probe", Name: "  фикс авторизации  "}, cfg.Key)
	if w.Code != http.StatusOK {
		t.Fatalf("create named session = %d: %s", w.Code, w.Body.String())
	}
	var created Info
	if err := json.Unmarshal(w.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { h.remove(created.ID) })
	if created.Name != "фикс авторизации" {
		t.Fatalf("created.Name = %q, want trimmed name", created.Name)
	}

	// 2. Reject invalid control chars & overly long name.
	if w := call(http.MethodPost, "api/sessions/"+created.ID+"/name", map[string]string{"name": "bad\x1bname"}, cfg.Key); w.Code != http.StatusBadRequest {
		t.Fatalf("control char rename = %d, want 400", w.Code)
	}
	if w := call(http.MethodPost, "api/sessions/"+created.ID+"/name", map[string]string{"name": strings.Repeat("а", 81)}, cfg.Key); w.Code != http.StatusBadRequest {
		t.Fatalf("81-rune rename = %d, want 400", w.Code)
	}

	// 3. Rename succeeds and appears in session list.
	w = call(http.MethodPost, "api/sessions/"+created.ID+"/name", map[string]string{"name": "релиз v2"}, cfg.Key)
	if w.Code != http.StatusOK {
		t.Fatalf("rename = %d: %s", w.Code, w.Body.String())
	}
	var renamed Info
	if err := json.Unmarshal(w.Body.Bytes(), &renamed); err != nil {
		t.Fatal(err)
	}
	if renamed.Name != "релиз v2" {
		t.Fatalf("renamed.Name = %q, want релиз v2", renamed.Name)
	}

	// 4. Share session, verify read-only worker cannot rename it.
	if w := call(http.MethodPost, "api/sessions/"+created.ID+"/visibility", map[string]bool{"shared": true}, cfg.Key); w.Code != http.StatusOK {
		t.Fatalf("share = %d: %s", w.Code, w.Body.String())
	}
	if w := call(http.MethodPost, "api/sessions/"+created.ID+"/name", map[string]string{"name": "hijack"}, "ro-token-1234567890abcdef"); w.Code != http.StatusNotFound && w.Code != http.StatusForbidden {
		t.Fatalf("read-only rename = %d, want 404/403", w.Code)
	}

	// 5. Restart preserves custom session name.
	w = call(http.MethodPost, "api/sessions/"+created.ID+"/restart", map[string]any{}, cfg.Key)
	if w.Code != http.StatusOK {
		t.Fatalf("restart = %d: %s", w.Code, w.Body.String())
	}
	var restarted Info
	if err := json.Unmarshal(w.Body.Bytes(), &restarted); err != nil {
		t.Fatal(err)
	}
	if restarted.Name != "релиз v2" {
		t.Fatalf("restarted.Name = %q, want preserved name релиз v2", restarted.Name)
	}

	// 6. Empty string clears custom name.
	w = call(http.MethodPost, "api/sessions/"+created.ID+"/name", map[string]string{"name": "   "}, cfg.Key)
	if w.Code != http.StatusOK {
		t.Fatalf("clear name = %d: %s", w.Code, w.Body.String())
	}
	var cleared Info
	if err := json.Unmarshal(w.Body.Bytes(), &cleared); err != nil {
		t.Fatal(err)
	}
	if cleared.Name != "" {
		t.Fatalf("cleared.Name = %q, want empty", cleared.Name)
	}
}
