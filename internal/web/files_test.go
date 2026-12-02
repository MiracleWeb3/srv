//go:build !windows

package web

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"github.com/quic-go/quic-go"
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

func TestFilesChunkedUploadAndQuicP2P(t *testing.T) {
	t.Setenv("SRV_P2P_UDP", "127.0.0.1:0")
	allowed := t.TempDir()
	cfg := settings{Domain: "example.test", Path: "panel", Key: "owner-secret-key-12345", Signing: "signing-secret-files-test-123456"}
	h := newHub(config.Config{})
	s := &server{cfg: cfg, h: h, failures: map[string]attempt{}, worker: true}
	ts := httptest.NewServer(s.handler(false))
	defer ts.Close()
	s.cfg.Domain = strings.TrimPrefix(ts.URL, "http://")

	// Prepare 512 KiB test payload across 8 parallel chunks.
	payload := make([]byte, 512*1024)
	for i := range payload {
		payload[i] = byte((i*31 + 7) % 251)
	}
	wantSum := sha256.Sum256(payload)
	wantHex := hex.EncodeToString(wantSum[:])

	doJSON := func(method, route string, body any) *http.Response {
		t.Helper()
		b, _ := json.Marshal(body)
		r, err := http.NewRequest(method, ts.URL+"/"+route, bytes.NewReader(b))
		if err != nil {
			t.Fatal(err)
		}
		r.Header.Set("Authorization", "Bearer "+cfg.Key)
		r.Header.Set("Content-Type", "application/json")
		resp, err := http.DefaultClient.Do(r)
		if err != nil {
			t.Fatal(err)
		}
		return resp
	}

	// 1. Init chunked upload.
	resp := doJSON(http.MethodPost, "api/files/upload-init", map[string]any{
		"dir":  allowed,
		"name": "parallel.bin",
		"size": len(payload),
	})
	if resp.StatusCode != http.StatusOK {
		b, _ := io.ReadAll(resp.Body)
		t.Fatalf("upload-init = %d: %s", resp.StatusCode, string(b))
	}
	var initResp struct {
		UploadID string `json:"upload_id"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&initResp); err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()

	// 2. Upload 8 chunks concurrently out of order.
	const chunkSz = 64 * 1024
	var wg sync.WaitGroup
	errCh := make(chan error, 8)
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func(idx int) {
			defer wg.Done()
			off := idx * chunkSz
			r, err := http.NewRequest(http.MethodPut, fmt.Sprintf("%s/api/files/upload-chunk?id=%s&offset=%d", ts.URL, initResp.UploadID, off), bytes.NewReader(payload[off:off+chunkSz]))
			if err != nil {
				errCh <- err
				return
			}
			r.Header.Set("Authorization", "Bearer "+cfg.Key)
		r.Header.Set("Content-Type", "application/json")
			res, err := http.DefaultClient.Do(r)
			if err != nil {
				errCh <- err
				return
			}
			res.Body.Close()
			if res.StatusCode != http.StatusNoContent {
				errCh <- fmt.Errorf("chunk %d status %d", idx, res.StatusCode)
			}
		}(7 - i)
	}
	wg.Wait()
	close(errCh)
	for err := range errCh {
		t.Fatal(err)
	}

	// 3. Commit with SHA-256 verification.
	resp = doJSON(http.MethodPost, "api/files/upload-commit", map[string]any{
		"id":     initResp.UploadID,
		"sha256": wantHex,
	})
	if resp.StatusCode != http.StatusOK {
		b, _ := io.ReadAll(resp.Body)
		t.Fatalf("upload-commit = %d: %s", resp.StatusCode, string(b))
	}
	resp.Body.Close()

	target := filepath.Join(allowed, "parallel.bin")
	gotBytes, err := os.ReadFile(target)
	if err != nil || !bytes.Equal(gotBytes, payload) {
		t.Fatalf("uploaded file mismatch err=%v len=%d", err, len(gotBytes))
	}

	// 4. HEAD download returns X-Srv-File-Size & Accept-Ranges.
	headReq, _ := http.NewRequest(http.MethodHead, ts.URL+"/api/files/download?path="+url.QueryEscape(target), nil)
	headReq.Header.Set("Authorization", "Bearer "+cfg.Key)
	headResp, err := http.DefaultClient.Do(headReq)
	if err != nil {
		t.Fatal(err)
	}
	headResp.Body.Close()
	if headResp.StatusCode != http.StatusOK || headResp.Header.Get("X-Srv-File-Size") != fmt.Sprintf("%d", len(payload)) {
		t.Fatalf("HEAD download = %d size=%q", headResp.StatusCode, headResp.Header.Get("X-Srv-File-Size"))
	}

	// 5. Direct QUIC/UDP P2P download with pinned certificate verification.
	resp = doJSON(http.MethodPost, "api/files/p2p-ticket", map[string]any{
		"direction": "download",
		"path":      target,
	})
	if resp.StatusCode != http.StatusOK {
		b, _ := io.ReadAll(resp.Body)
		t.Fatalf("p2p-ticket = %d: %s", resp.StatusCode, string(b))
	}
	var ticketResp struct {
		UDPPort    int    `json:"udp_port"`
		CertSHA256 string `json:"cert_sha256"`
		Ticket     string `json:"ticket"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&ticketResp); err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()

	tokBytes, err := hex.DecodeString(ticketResp.Ticket)
	if err != nil || len(tokBytes) != 32 {
		t.Fatalf("bad ticket: %v", err)
	}
	tlsConf := &tls.Config{
		InsecureSkipVerify: true,
		NextProtos:         []string{"srv-p2p-v1"},
		VerifyConnection: func(cs tls.ConnectionState) error {
			sum := sha256.Sum256(cs.PeerCertificates[0].Raw)
			if hex.EncodeToString(sum[:]) != ticketResp.CertSHA256 {
				return fmt.Errorf("cert pin mismatch")
			}
			return nil
		},
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	conn, err := quic.DialAddr(ctx, fmt.Sprintf("127.0.0.1:%d", ticketResp.UDPPort), tlsConf, nil)
	if err != nil {
		t.Fatalf("quic dial: %v", err)
	}
	defer conn.CloseWithError(0, "done")

	stream, err := conn.OpenStreamSync(ctx)
	if err != nil {
		t.Fatalf("open stream: %v", err)
	}
	var hdr [p2pHeaderSize]byte
	copy(hdr[0:4], p2pMagic)
	hdr[4] = p2pOpRead
	copy(hdr[5:37], tokBytes)
	binary.LittleEndian.PutUint64(hdr[37:45], 64*1024)
	binary.LittleEndian.PutUint32(hdr[45:49], 64*1024)
	if _, err := stream.Write(hdr[:]); err != nil {
		t.Fatal(err)
	}
	_ = stream.Close()
	var status [1]byte
	if _, err := io.ReadFull(stream, status[:]); err != nil || status[0] != 0 {
		t.Fatalf("p2p status = %v err=%v", status, err)
	}
	gotChunk := make([]byte, 64*1024)
	if _, err := io.ReadFull(stream, gotChunk); err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(gotChunk, payload[64*1024:128*1024]) {
		t.Fatalf("p2p chunk bytes mismatch")
	}
}

func TestFilesMkdirAndRecursiveDelete(t *testing.T) {
	allowed := t.TempDir()
	outside := t.TempDir()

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

	call := func(method, route string, body any, token string) *httptest.ResponseRecorder {
		t.Helper()
		var reader io.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			reader = bytes.NewReader(b)
		}
		r := httptest.NewRequest(method, "https://"+cfg.Domain+"/"+route, reader)
		r.Header.Set("Authorization", "Bearer "+token)
		if body != nil {
			r.Header.Set("Content-Type", "application/json")
		}
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, r)
		return w
	}

	nested := filepath.Join(allowed, "sub", "deep")

	// Read-only viewer cannot mkdir.
	if w := call(http.MethodPost, "api/files/mkdir", map[string]string{"path": nested}, "ro1-token-1234567890abcdef"); w.Code != http.StatusForbidden {
		t.Fatalf("read-only mkdir = %d, want 403", w.Code)
	}
	// Worker cannot mkdir outside AllowedDirs or in protected system paths.
	if w := call(http.MethodPost, "api/files/mkdir", map[string]string{"path": filepath.Join(outside, "nope")}, "worker1-token-1234567890ab"); w.Code != http.StatusForbidden {
		t.Fatalf("outside mkdir = %d, want 403", w.Code)
	}
	if w := call(http.MethodPost, "api/files/mkdir", map[string]string{"path": "/etc/srv-forbidden"}, cfg.Key); w.Code != http.StatusForbidden {
		t.Fatalf("protected mkdir = %d, want 403", w.Code)
	}

	// Worker can mkdir nested directories inside allowed dir.
	w := call(http.MethodPost, "api/files/mkdir", map[string]string{"path": nested}, "worker1-token-1234567890ab")
	if w.Code != http.StatusOK {
		t.Fatalf("mkdir = %d: %s", w.Code, w.Body.String())
	}
	var mkResp struct {
		Path string `json:"path"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &mkResp); err != nil || mkResp.Path != nested {
		t.Fatalf("mkdir response = %+v err=%v", mkResp, err)
	}
	if st, err := os.Stat(nested); err != nil || !st.IsDir() {
		t.Fatalf("expected created directory %q: err=%v", nested, err)
	}

	// Put a file inside the directory so non-recursive DELETE fails and recursive=1 succeeds.
	parentDir := filepath.Join(allowed, "sub")
	if err := os.WriteFile(filepath.Join(nested, "child.txt"), []byte("data"), 0o644); err != nil {
		t.Fatal(err)
	}
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape(parentDir), nil, "worker1-token-1234567890ab"); w.Code == http.StatusNoContent {
		t.Fatalf("non-recursive delete of non-empty dir unexpectedly succeeded")
	}
	// Read-only viewer cannot recursive delete; root/home/protected paths remain blocked.
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape(parentDir)+"&recursive=1", nil, "ro1-token-1234567890abcdef"); w.Code != http.StatusForbidden {
		t.Fatalf("read-only recursive delete = %d, want 403", w.Code)
	}
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape("/")+"&recursive=1", nil, cfg.Key); w.Code != http.StatusForbidden {
		t.Fatalf("root recursive delete = %d, want 403", w.Code)
	}
	if home, err := os.UserHomeDir(); err == nil {
		if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape(home)+"&recursive=1", nil, cfg.Key); w.Code != http.StatusForbidden {
			t.Fatalf("home recursive delete = %d, want 403", w.Code)
		}
	}
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape("/etc")+"&recursive=1", nil, cfg.Key); w.Code != http.StatusForbidden {
		t.Fatalf("protected recursive delete = %d, want 403", w.Code)
	}

	// Recursive delete removes non-empty directory cleanly.
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape(parentDir)+"&recursive=1", nil, "worker1-token-1234567890ab"); w.Code != http.StatusNoContent {
		t.Fatalf("recursive delete = %d: %s", w.Code, w.Body.String())
	}
	if _, err := os.Stat(parentDir); !os.IsNotExist(err) {
		t.Fatalf("expected %q to be removed, stat err=%v", parentDir, err)
	}
	// Deleting a non-existent path with recursive=1 returns 404.
	if w := call(http.MethodDelete, "api/files?path="+url.QueryEscape(parentDir)+"&recursive=1", nil, "worker1-token-1234567890ab"); w.Code != http.StatusNotFound {
		t.Fatalf("recursive delete missing = %d, want 404", w.Code)
	}

	// Owner can edit files inside /root/... and /opt/... while /root, /opt, /etc, and worker policies remain blocked.
	owner := viewer{role: "owner"}
	worker := viewer{role: "team", policy: &GrantPolicy{AllowedDirs: []string{allowed}}}
	if isProtectedFileMutationPath("/root/parserx-work/PLAN.md", "/root", owner) {
		t.Fatalf("owner must be allowed to edit files inside /root/...")
	}
	if isProtectedFileMutationPath("/opt/app/config.yaml", "/root", owner) {
		t.Fatalf("owner must be allowed to edit files inside /opt/...")
	}
	if !isProtectedFileMutationPath("/root", "/root", owner) || !isProtectedFileMutationPath("/opt", "/root", owner) {
		t.Fatalf("exact /root and /opt directories must stay protected")
	}
	if !isProtectedFileMutationPath("/etc/passwd", "/root", owner) {
		t.Fatalf("/etc must remain protected even for owner")
	}
	if !isProtectedFileMutationPath("/root/parserx-work/PLAN.md", "/home/srv-u-w", worker) {
		t.Fatalf("worker must remain blocked from /root/...")
	}
}

func TestWatchDirActivityStreamsExternalEdits(t *testing.T) {
	dir := t.TempDir()
	existing := filepath.Join(dir, "main.go")
	if err := os.WriteFile(existing, []byte("package main\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HOME", dir)

	cfg := settings{
		Domain:  "example.test",
		Path:    "ownerpath123456",
		Key:     "owner-secret-key-123456",
		Signing: "signing-secret-at-least-32-chars!!",
	}
	s := &server{cfg: cfg, h: newHub(config.Config{}), failures: map[string]attempt{}, retire: make(chan struct{})}
	ts := httptest.NewServer(s.handler(false))
	defer ts.Close()

	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/files/activity?dir=" + url.QueryEscape(dir)
	hdr := http.Header{
		"Host":          []string{cfg.Domain},
		"Authorization": []string{"Bearer " + cfg.Key},
	}
	conn, _, err := websocket.DefaultDialer.Dial(wsURL, hdr)
	if err != nil {
		t.Fatalf("dial activity WS: %v", err)
	}
	defer conn.Close()

	readEv := func() map[string]any {
		t.Helper()
		_ = conn.SetReadDeadline(time.Now().Add(3 * time.Second))
		_, raw, err := conn.ReadMessage()
		if err != nil {
			t.Fatalf("read activity event: %v", err)
		}
		var ev map[string]any
		if err := json.Unmarshal(raw, &ev); err != nil {
			t.Fatalf("unmarshal activity event: %v", err)
		}
		return ev
	}

	ready := readEv()
	if ready["type"] != "ready" {
		t.Fatalf("first event = %+v, want type=ready", ready)
	}

	edited := filepath.Join(dir, "agent_edit.rs")
	if err := os.WriteFile(edited, []byte("fn main() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	touch := readEv()
	if touch["type"] != "touch" || touch["path"] != edited {
		t.Fatalf("touch event = %+v, want path=%s", touch, edited)
	}
}
