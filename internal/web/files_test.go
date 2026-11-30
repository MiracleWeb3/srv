//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

func TestFilesAPIUploadPreviewDownloadDeleteAndPolicySandbox(t *testing.T) {
	allowed := t.TempDir()
	secretDir := t.TempDir()
	if err := os.WriteFile(filepath.Join(secretDir, "topsecret.txt"), []byte("nope"), 0600); err != nil {
		t.Fatal(err)
	}
	store, err := NewGrantStore(filepath.Join(t.TempDir(), "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:           "worker1",
		Status:       "active",
		Token:        "worker1-token-1234567890ab",
		AllowWeb:     true,
		AllowDesktop: true,
		AllowedDirs:  []string{allowed},
	}); err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:           "ro1",
		Status:       "active",
		Token:        "ro1-token-1234567890abcdef",
		ReadOnly:     true,
		AllowWeb:     true,
		AllowDesktop: true,
		AllowedDirs:  []string{allowed},
	}); err != nil {
		t.Fatal(err)
	}

	cfg := settings{Domain: "example.test", Path: "panel", Key: "owner-secret-key-12345", Signing: "signing-secret-files-test-123456"}
	s := &server{cfg: cfg, h: newHub(config.Config{}), grants: store, failures: map[string]attempt{}, worker: true}
	handler := s.handler(false)

	req := func(method, route string, body []byte, token string) *httptest.ResponseRecorder {
		t.Helper()
		r := httptest.NewRequest(method, "https://"+cfg.Domain+"/"+route, bytes.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, r)
		return w
	}

	// Worker uploads inside allowed dir.
	w := req(http.MethodPost, "api/files/upload?dir="+url.QueryEscape(allowed)+"&name=hello.txt", []byte("hello world"), "worker1-token-1234567890ab")
	if w.Code != http.StatusOK {
		t.Fatalf("upload = %d: %s", w.Code, w.Body.String())
	}

	// Read-only worker cannot upload or delete.
	if w := req(http.MethodPost, "api/files/upload?dir="+url.QueryEscape(allowed)+"&name=bad.txt", []byte("x"), "ro1-token-1234567890abcdef"); w.Code != http.StatusForbidden {
		t.Fatalf("read-only upload = %d, want 403", w.Code)
	}
	if w := req(http.MethodDelete, "api/files?path="+url.QueryEscape(filepath.Join(allowed, "hello.txt")), nil, "ro1-token-1234567890abcdef"); w.Code != http.StatusForbidden {
		t.Fatalf("read-only delete = %d, want 403", w.Code)
	}

	// Worker cannot list or preview outside allowed dir (and traversal is blocked).
	if w := req(http.MethodGet, "api/files?path="+url.QueryEscape(secretDir), nil, "worker1-token-1234567890ab"); w.Code != http.StatusForbidden {
		t.Fatalf("outside dir list = %d, want 403", w.Code)
	}
	if w := req(http.MethodGet, "api/files/preview?path="+url.QueryEscape(filepath.Join(secretDir, "topsecret.txt")), nil, "worker1-token-1234567890ab"); w.Code != http.StatusForbidden {
		t.Fatalf("outside preview = %d, want 403", w.Code)
	}
	if w := req(http.MethodPost, "api/files/upload?dir="+url.QueryEscape(allowed)+"&name=../escape.txt", []byte("x"), "worker1-token-1234567890ab"); w.Code != http.StatusBadRequest {
		t.Fatalf("traversal upload = %d, want 400", w.Code)
	}

	// List, preview, download, delete succeed inside allowed dir.
	w = req(http.MethodGet, "api/files?path="+url.QueryEscape(allowed), nil, "worker1-token-1234567890ab")
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), "hello.txt") {
		t.Fatalf("list = %d: %s", w.Code, w.Body.String())
	}
	w = req(http.MethodGet, "api/files/preview?path="+url.QueryEscape(filepath.Join(allowed, "hello.txt")), nil, "worker1-token-1234567890ab")
	if w.Code != http.StatusOK {
		t.Fatalf("preview = %d: %s", w.Code, w.Body.String())
	}
	var prev struct {
		Content string `json:"content"`
		Binary  bool   `json:"binary"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &prev); err != nil || prev.Content != "hello world" || prev.Binary {
		t.Fatalf("unexpected preview: %+v err=%v", prev, err)
	}
	w = req(http.MethodGet, "api/files/download?path="+url.QueryEscape(filepath.Join(allowed, "hello.txt")), nil, "worker1-token-1234567890ab")
	if w.Code != http.StatusOK || w.Body.String() != "hello world" {
		t.Fatalf("download = %d: %q", w.Code, w.Body.String())
	}
	w = req(http.MethodDelete, "api/files?path="+url.QueryEscape(filepath.Join(allowed, "hello.txt")), nil, "worker1-token-1234567890ab")
	if w.Code != http.StatusNoContent {
		t.Fatalf("delete = %d: %s", w.Code, w.Body.String())
	}

	// System stats: owner gets 200, worker gets 404.
	if w := req(http.MethodGet, "api/system/stats", nil, cfg.Key); w.Code != http.StatusOK {
		t.Fatalf("owner stats = %d: %s", w.Code, w.Body.String())
	}
	if w := req(http.MethodGet, "api/system/stats", nil, "worker1-token-1234567890ab"); w.Code != http.StatusNotFound {
		t.Fatalf("worker stats = %d, want 404", w.Code)
	}
}

func TestFilesWriteAndWatch(t *testing.T) {
	allowed := t.TempDir()
	outside := t.TempDir()
	target := filepath.Join(allowed, "live.go")
	if err := os.WriteFile(target, []byte("package main\nfunc main() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	store, err := NewGrantStore(filepath.Join(t.TempDir(), "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:           "worker1",
		Status:       "active",
		Token:        "worker1-token-1234567890ab",
		AllowWeb:     true,
		AllowDesktop: true,
		AllowedDirs:  []string{allowed},
	}); err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:           "ro1",
		Status:       "active",
		Token:        "ro1-token-1234567890abcdef",
		ReadOnly:     true,
		AllowWeb:     true,
		AllowDesktop: true,
		AllowedDirs:  []string{allowed},
	}); err != nil {
		t.Fatal(err)
	}

	cfg := settings{Domain: "example.test", Path: "panel", Key: "owner-secret-key-12345", Signing: "signing-secret-files-test-123456"}
	s := &server{cfg: cfg, h: newHub(config.Config{}), grants: store, failures: map[string]attempt{}, worker: true}
	ts := httptest.NewServer(s.handler(false))
	defer ts.Close()
	s.cfg.Domain = strings.TrimPrefix(ts.URL, "http://")

	// ReadOnly worker cannot write.
	postWrite := func(path, token string, body map[string]any) *http.Response {
		t.Helper()
		b, _ := json.Marshal(body)
		r, err := http.NewRequest(http.MethodPost, ts.URL+"/api/files/write?path="+url.QueryEscape(path), bytes.NewReader(b))
		if err != nil {
			t.Fatal(err)
		}
		r.Header.Set("Authorization", "Bearer "+token)
		resp, err := http.DefaultClient.Do(r)
		if err != nil {
			t.Fatal(err)
		}
		return resp
	}

	resp := postWrite(target, "ro1-token-1234567890abcdef", map[string]any{"content": "nope"})
	resp.Body.Close()
	if resp.StatusCode != http.StatusForbidden {
		t.Fatalf("read-only write = %d, want 403", resp.StatusCode)
	}

	// Worker cannot write outside AllowedDirs.
	resp = postWrite(filepath.Join(outside, "escape.txt"), "worker1-token-1234567890ab", map[string]any{"content": "nope"})
	resp.Body.Close()
	if resp.StatusCode != http.StatusForbidden {
		t.Fatalf("outside write = %d, want 403", resp.StatusCode)
	}

	// Open WebSocket watch on target.
	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/files/watch?path=" + url.QueryEscape(target)
	hdr := http.Header{"Authorization": []string{"Bearer worker1-token-1234567890ab"}}
	conn, _, err := websocket.DefaultDialer.Dial(wsURL, hdr)
	if err != nil {
		t.Fatalf("dial watch: %v", err)
	}
	defer conn.Close()

	readEv := func() fileWatchEvent {
		t.Helper()
		_ = conn.SetReadDeadline(time.Now().Add(3 * time.Second))
		_, raw, err := conn.ReadMessage()
		if err != nil {
			t.Fatalf("read watch event: %v", err)
		}
		var ev fileWatchEvent
		if err := json.Unmarshal(raw, &ev); err != nil {
			t.Fatalf("unmarshal event: %v", err)
		}
		return ev
	}

	ev1 := readEv()
	if ev1.Type != "change" || !strings.Contains(ev1.Content, "func main()") {
		t.Fatalf("initial event = %+v", ev1)
	}

	// Conflict check with stale expected_mod_time.
	resp = postWrite(target, "worker1-token-1234567890ab", map[string]any{
		"content":           "stale",
		"expected_mod_time": ev1.ModTime - 10,
	})
	resp.Body.Close()
	if resp.StatusCode != http.StatusConflict {
		t.Fatalf("conflict write = %d, want 409", resp.StatusCode)
	}

	// Atomic write via API triggers watch event.
	resp = postWrite(target, "worker1-token-1234567890ab", map[string]any{
		"content":           "package main\nfunc main() { println(\"hi\") }\n",
		"expected_mod_time": ev1.ModTime,
	})
	resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("write = %d, want 200", resp.StatusCode)
	}

	ev2 := readEv()
	if ev2.Type != "change" || !strings.Contains(ev2.Content, "println(\"hi\")") {
		t.Fatalf("post-write watch event = %+v", ev2)
	}

	// External atomic rename (like Claude Code / Agy edit) is also detected.
	tmp := filepath.Join(allowed, ".agent-tmp")
	if err := os.WriteFile(tmp, []byte("package main\n// edited by agent\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(tmp, target); err != nil {
		t.Fatal(err)
	}
	ev3 := readEv()
	if ev3.Type != "change" || !strings.Contains(ev3.Content, "edited by agent") {
		t.Fatalf("atomic rename watch event = %+v", ev3)
	}
}
