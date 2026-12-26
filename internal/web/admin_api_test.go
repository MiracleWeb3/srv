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
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

func newTestGateway(t *testing.T, adminSock string) (*server, *httptest.Server, *GrantStore) {
	t.Helper()
	dir := t.TempDir()
	store, err := NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	cfg := settings{
		Domain:  "srv.example.test",
		Path:    "ownerpath123456",
		Key:     "owner-secret-key-1234567890",
		TeamKey: "team-secret-key-1234567890",
		Signing: "signing-secret-123456789012345678901234",
		Listen:  "127.0.0.1:8787",
	}
	h := newHub(config.Config{})
	s := &server{
		cfg:      cfg,
		h:        h,
		grants:   store,
		events:   newEventHub(),
		failures: map[string]attempt{},
		retire:   make(chan struct{}),
	}
	if adminSock != "" {
		s.adminClient = newAdminClient(adminSock)
	}
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Host = cfg.Domain
		s.handler(false).ServeHTTP(w, r)
	}))
	t.Cleanup(func() {
		close(s.retire)
		ts.Close()
	})
	return s, ts, store
}

type fakeAdminProvisioner struct {
	mu           sync.Mutex
	calls        atomic.Int64
	workerSocket string
	stats        map[string]adminWorkerStats
	ensureReqs   []adminEnsureReq
	updateReqs   []adminUpdateReq
	frozen       []string
	unfrozen     []string
	kicked       []string
	deleteReqs   []adminDeleteReq
}

func startFakeAdminProvisioner(t *testing.T, workerSocket string) (string, *fakeAdminProvisioner) {
	t.Helper()
	sock := filepath.Join(t.TempDir(), "admin.sock")
	ln, err := net.Listen("unix", sock)
	if err != nil {
		t.Fatal(err)
	}
	p := &fakeAdminProvisioner{
		workerSocket: workerSocket,
		stats:        map[string]adminWorkerStats{},
	}
	mux := http.NewServeMux()
	mux.HandleFunc("POST /admin/workers/ensure", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminEnsureReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.ensureReqs = append(p.ensureReqs, req)
		p.stats[req.ID] = adminWorkerStats{MemoryBytes: 128 << 20, CPUUsec: 42000, Active: true, UID: 2001}
		p.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(adminEnsureResp{
			Socket: p.workerSocket,
			UID:    2001,
			Home:   "/home/srv-u-" + req.ID,
		})
	})
	mux.HandleFunc("POST /admin/workers/update", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminUpdateReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.updateReqs = append(p.updateReqs, req)
		p.mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("POST /admin/workers/freeze", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminIDReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.frozen = append(p.frozen, req.ID)
		st := p.stats[req.ID]
		st.Active = false
		p.stats[req.ID] = st
		p.mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("POST /admin/workers/unfreeze", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminIDReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.unfrozen = append(p.unfrozen, req.ID)
		st := p.stats[req.ID]
		st.Active = true
		p.stats[req.ID] = st
		p.mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("POST /admin/workers/kick", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminIDReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.kicked = append(p.kicked, req.ID)
		p.mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("POST /admin/workers/delete", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		var req adminDeleteReq
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, err.Error(), 400)
			return
		}
		p.mu.Lock()
		p.deleteReqs = append(p.deleteReqs, req)
		delete(p.stats, req.ID)
		p.mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("GET /admin/workers/stats", func(w http.ResponseWriter, r *http.Request) {
		p.calls.Add(1)
		p.mu.Lock()
		cp := make(map[string]adminWorkerStats, len(p.stats))
		for k, v := range p.stats {
			cp[k] = v
		}
		p.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(cp)
	})

	srv := &http.Server{Handler: mux}
	go srv.Serve(ln)
	t.Cleanup(func() {
		srv.Close()
		ln.Close()
		_ = os.Remove(sock)
	})
	return sock, p
}

func startFakeWorkerUnixServer(t *testing.T, workerID string) (string, *hub) {
	t.Helper()
	sock := filepath.Join(t.TempDir(), "pty.sock")
	ln, err := net.Listen("unix", sock)
	if err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{})
	ws := &server{
		h:      h,
		worker: true,
		retire: make(chan struct{}),
	}
	srv := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		v := workerViewer(r)
		ws.handler(true).ServeHTTP(w, withViewer(r, v))
	})}
	go srv.Serve(ln)
	t.Cleanup(func() {
		close(ws.retire)
		srv.Close()
		ln.Close()
		_ = os.Remove(sock)
	})
	return sock, h
}

func addFakeSession(h *hub, id, owner string) *session {
	now := time.Now().UnixMilli()
	s := &session{
		owner: owner,
		info: Info{
			Launch:   Launch{Host: "local", Dir: "~", Agent: "claude"},
			ID:       id,
			Started:  now,
			Updated:  now,
			Revision: "rev-1",
		},
		changed:  make(chan struct{}),
		done:     make(chan struct{}),
		finished: true,
	}
	h.mu.Lock()
	h.sessions[id] = s
	h.mu.Unlock()
	return s
}

func doJSON(t *testing.T, client *http.Client, method, rawURL, bearer string, cookie *http.Cookie, body any, origin string) *http.Response {
	t.Helper()
	var rdr io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			t.Fatal(err)
		}
		rdr = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, rawURL, rdr)
	if err != nil {
		t.Fatal(err)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	if cookie != nil {
		req.AddCookie(cookie)
	}
	if origin != "" {
		req.Header.Set("Origin", origin)
	}
	res, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	return res
}

func TestAdminGrantsAuthBoundary(t *testing.T) {
	adminSock, prov := startFakeAdminProvisioner(t, "")
	s, ts, store := newTestGateway(t, adminSock)

	vasyaToken := "vasya-secret-token-1234567890"
	if err := store.Upsert(Grant{
		ID:           "vasya",
		Label:        "Vasya",
		Token:        vasyaToken,
		TokenVersion: 1,
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
	}); err != nil {
		t.Fatal(err)
	}

	client := &http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	// Obtain worker browser cookie via /?key=<token>
	loginRes, err := client.Get(ts.URL + "/?key=" + url.QueryEscape(vasyaToken))
	if err != nil {
		t.Fatal(err)
	}
	loginRes.Body.Close()
	if loginRes.StatusCode != http.StatusSeeOther {
		t.Fatalf("worker login status = %d, want 303", loginRes.StatusCode)
	}
	var workerCookie *http.Cookie
	for _, c := range loginRes.Cookies() {
		if c.Name == s.cookieName() {
			workerCookie = c
		}
	}
	if workerCookie == nil {
		t.Fatal("missing worker auth cookie")
	}

	origin := "https://" + s.cfg.Domain
	type probe struct {
		name   string
		method string
		path   string
		bearer string
		cookie *http.Cookie
		body   any
	}
	probes := []probe{
		{"worker bearer GET grants", http.MethodGet, "/api/admin/grants", vasyaToken, nil, nil},
		{"worker bearer POST grants", http.MethodPost, "/api/admin/grants", vasyaToken, nil, map[string]any{"id": "evil"}},
		{"worker bearer PATCH grant", http.MethodPatch, "/api/admin/grants/vasya", vasyaToken, nil, map[string]any{"allow_shell": true}},
		{"worker bearer DELETE grant", http.MethodDelete, "/api/admin/grants/vasya", vasyaToken, nil, nil},
		{"worker bearer POST rotate", http.MethodPost, "/api/admin/grants/vasya/rotate", vasyaToken, nil, nil},
		{"worker bearer POST kick", http.MethodPost, "/api/admin/grants/vasya/kick", vasyaToken, nil, nil},
		{"worker bearer GET qr.svg", http.MethodGet, "/api/admin/grants/vasya/qr.svg", vasyaToken, nil, nil},
		{"worker cookie /team/ GET grants", http.MethodGet, "/team/api/admin/grants", "", workerCookie, nil},
		{"worker cookie /team/ POST grants", http.MethodPost, "/team/api/admin/grants", "", workerCookie, map[string]any{"id": "evil"}},
		{"worker cookie /team/ PATCH grant", http.MethodPatch, "/team/api/admin/grants/vasya", "", workerCookie, map[string]any{"status": "active"}},
		{"worker cookie /team/ DELETE grant", http.MethodDelete, "/team/api/admin/grants/vasya", "", workerCookie, nil},
		{"worker cookie /team/ GET qr.svg", http.MethodGet, "/team/api/admin/grants/vasya/qr.svg", "", workerCookie, nil},
		{"worker cookie root GET grants", http.MethodGet, "/api/admin/grants", "", workerCookie, nil},
		{"worker cookie owner-prefix GET grants", http.MethodGet, "/" + s.cfg.Path + "/api/admin/grants", "", workerCookie, nil},
		{"team key bearer GET grants", http.MethodGet, "/api/admin/grants", s.cfg.TeamKey, nil, nil},
		{"invalid bearer GET grants", http.MethodGet, "/api/admin/grants", "wrong-token", nil, nil},
		{"unauth GET grants", http.MethodGet, "/api/admin/grants", "", nil, nil},
	}

	for _, tc := range probes {
		res := doJSON(t, client, tc.method, ts.URL+tc.path, tc.bearer, tc.cookie, tc.body, origin)
		res.Body.Close()
		if res.StatusCode != http.StatusNotFound {
			t.Errorf("%s: got status %d, want 404", tc.name, res.StatusCode)
		}
	}
	if got := prov.calls.Load(); got != 0 {
		t.Fatalf("admin upstream was called %d times by non-owner requests, want 0", got)
	}

	// Verify /api/catalog includes role and isAdmin for owner vs worker.
	ownerCatRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", s.cfg.Key, nil, nil, "")
	defer ownerCatRes.Body.Close()
	if ownerCatRes.StatusCode != 200 {
		t.Fatalf("owner catalog status = %d", ownerCatRes.StatusCode)
	}
	var ownerCat map[string]any
	if err := json.NewDecoder(ownerCatRes.Body).Decode(&ownerCat); err != nil {
		t.Fatal(err)
	}
	if ownerCat["role"] != "owner" || ownerCat["isAdmin"] != true {
		t.Fatalf("owner catalog role/isAdmin mismatch: %+v", ownerCat)
	}

	workerCatRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", vasyaToken, nil, nil, "")
	defer workerCatRes.Body.Close()
	if workerCatRes.StatusCode != 200 {
		t.Fatalf("worker catalog status = %d", workerCatRes.StatusCode)
	}
	var workerCat map[string]any
	if err := json.NewDecoder(workerCatRes.Body).Decode(&workerCat); err != nil {
		t.Fatal(err)
	}
	if workerCat["role"] != "team" || workerCat["isAdmin"] != false {
		t.Fatalf("worker catalog role/isAdmin mismatch: %+v", workerCat)
	}
}

func TestAdminGrantsCRUDWithProvisioner(t *testing.T) {
	workerSock, workerHub := startFakeWorkerUnixServer(t, "vasya")
	adminSock, prov := startFakeAdminProvisioner(t, workerSock)
	ownerSock, _ := startFakeWorkerUnixServer(t, "")

	s, ts, _ := newTestGateway(t, adminSock)
	s.ownerProxy = workerProxy(ownerSock)
	client := &http.Client{}
	ownerKey := s.cfg.Key

	// 1. Create vasya -> 201
	createRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", ownerKey, nil, map[string]any{
		"id":             "vasya",
		"label":          "Vasya Dev",
		"allowed_agents": []string{"claude"},
		"allowed_dirs":   []string{"~/work"},
		"max_sessions":   3,
		"memory_mb":      2048,
		"cpu_percent":    150,
	}, "")
	defer createRes.Body.Close()
	if createRes.StatusCode != http.StatusCreated {
		body, _ := io.ReadAll(createRes.Body)
		t.Fatalf("POST /api/admin/grants status = %d body=%s, want 201", createRes.StatusCode, string(body))
	}
	var created GrantView
	if err := json.NewDecoder(createRes.Body).Decode(&created); err != nil {
		t.Fatal(err)
	}
	if created.ID != "vasya" || created.Label != "Vasya Dev" || created.Status != "active" || created.Token == "" || created.TokenVersion != 1 {
		t.Fatalf("unexpected created GrantView: %+v", created)
	}
	if !created.AllowDesktop || !created.AllowWeb {
		t.Fatalf("expected allow_desktop and allow_web to default true: %+v", created)
	}
	if created.Socket != workerSock {
		t.Fatalf("created.Socket = %q, want %q", created.Socket, workerSock)
	}
	wantWebURL := "https://" + s.cfg.Domain + "/?key=" + url.QueryEscape(created.Token)
	if created.WebURL != wantWebURL {
		t.Fatalf("created.WebURL = %q, want %q", created.WebURL, wantWebURL)
	}
	wantJoinCmd := "srv join '" + wantWebURL + "'"
	if created.JoinCmd != wantJoinCmd {
		t.Fatalf("created.JoinCmd = %q, want %q", created.JoinCmd, wantJoinCmd)
	}

	// Duplicate create -> 409
	dupRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", ownerKey, nil, map[string]any{"id": "vasya"}, "")
	dupRes.Body.Close()
	if dupRes.StatusCode != http.StatusConflict {
		t.Fatalf("duplicate POST status = %d, want 409", dupRes.StatusCode)
	}

	// Add an active session on vasya's worker hub.
	vasyaSessID := strings.Repeat("b", 32)
	addFakeSession(workerHub, vasyaSessID, "vasya")

	// 2. List grants -> sees live stats and session count
	listRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/admin/grants", ownerKey, nil, nil, "")
	defer listRes.Body.Close()
	if listRes.StatusCode != http.StatusOK {
		t.Fatalf("GET /api/admin/grants status = %d", listRes.StatusCode)
	}
	var list []GrantView
	if err := json.NewDecoder(listRes.Body).Decode(&list); err != nil {
		t.Fatal(err)
	}
	if len(list) != 1 || list[0].ID != "vasya" {
		t.Fatalf("unexpected list: %+v", list)
	}
	if list[0].Sessions != 1 {
		t.Fatalf("list[0].Sessions = %d, want 1", list[0].Sessions)
	}
	if list[0].Stats == nil || list[0].Stats.MemoryBytes != 128<<20 || !list[0].Stats.Active || list[0].Stats.UID != 2001 {
		t.Fatalf("unexpected stats: %+v", list[0].Stats)
	}

	// Open active WS for vasya before pausing.
	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/events"
	hdr := http.Header{"Authorization": {"Bearer " + created.Token}}
	vasyaWS, _, err := websocket.DefaultDialer.Dial(wsURL, hdr)
	if err != nil {
		t.Fatalf("vasya ws dial failed: %v", err)
	}
	defer vasyaWS.Close()
	// Drain initial sessions frame.
	vasyaWS.SetReadDeadline(time.Now().Add(2 * time.Second))
	if _, _, err := vasyaWS.ReadMessage(); err != nil {
		t.Fatalf("vasya initial frame read failed: %v", err)
	}

	// 3. PATCH vasya: update memory_mb, allowed_dirs, and pause -> calls update + freeze + retires WS!
	patchRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/vasya", ownerKey, nil, map[string]any{
		"memory_mb":    4096,
		"allowed_dirs": []string{"~/work", "~/proj"},
		"status":       "paused",
	}, "")
	defer patchRes.Body.Close()
	if patchRes.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(patchRes.Body)
		t.Fatalf("PATCH status = %d body=%s", patchRes.StatusCode, string(body))
	}
	var patched GrantView
	if err := json.NewDecoder(patchRes.Body).Decode(&patched); err != nil {
		t.Fatal(err)
	}
	if patched.MemoryMB != 4096 || patched.Status != "paused" || !slices.Equal(patched.AllowedDirs, []string{"~/work", "~/proj"}) {
		t.Fatalf("unexpected patched grant: %+v", patched)
	}

	// Active WS must close immediately!
	vasyaWS.SetReadDeadline(time.Now().Add(500 * time.Millisecond))
	if _, _, err := vasyaWS.ReadMessage(); err == nil {
		t.Fatal("expected vasya WS to close immediately after pause")
	}

	// Verify provisioner received normalized dirs, update, and freeze.
	prov.mu.Lock()
	if len(prov.ensureReqs) != 1 || !slices.Equal(prov.ensureReqs[0].AllowedDirs, []string{"/home/srv-u-vasya/work"}) {
		t.Fatalf("unexpected ensureReqs: %+v", prov.ensureReqs)
	}
	if len(prov.updateReqs) != 1 || prov.updateReqs[0].MemoryMB != 4096 || !slices.Equal(prov.updateReqs[0].PreviousDirs, []string{"/home/srv-u-vasya/work"}) || !slices.Equal(prov.updateReqs[0].AllowedDirs, []string{"/home/srv-u-vasya/work", "/home/srv-u-vasya/proj"}) {
		t.Fatalf("unexpected updateReqs: %+v", prov.updateReqs)
	}
	if !slices.Equal(prov.frozen, []string{"vasya"}) {
		t.Fatalf("unexpected frozen calls: %+v", prov.frozen)
	}
	prov.mu.Unlock()

	// Unpause vasya -> calls unfreeze
	unpauseRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/vasya", ownerKey, nil, map[string]any{
		"status": "active",
	}, "")
	unpauseRes.Body.Close()
	if unpauseRes.StatusCode != http.StatusOK {
		t.Fatalf("unpause status = %d", unpauseRes.StatusCode)
	}
	prov.mu.Lock()
	if !slices.Equal(prov.unfrozen, []string{"vasya"}) {
		t.Fatalf("unexpected unfrozen calls: %+v", prov.unfrozen)
	}
	prov.mu.Unlock()

	// 4. Rotate token -> old fails, new works
	oldToken := created.Token
	rotRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants/vasya/rotate", ownerKey, nil, nil, "")
	defer rotRes.Body.Close()
	if rotRes.StatusCode != http.StatusOK {
		t.Fatalf("rotate status = %d", rotRes.StatusCode)
	}
	var rotated GrantView
	if err := json.NewDecoder(rotRes.Body).Decode(&rotated); err != nil {
		t.Fatal(err)
	}
	if rotated.Token == "" || rotated.Token == oldToken || rotated.TokenVersion != 2 {
		t.Fatalf("unexpected rotated grant: %+v", rotated)
	}

	oldCheck := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", oldToken, nil, nil, "")
	oldCheck.Body.Close()
	if oldCheck.StatusCode != http.StatusUnauthorized {
		t.Fatalf("old token status = %d, want 401", oldCheck.StatusCode)
	}
	newCheck := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", rotated.Token, nil, nil, "")
	newCheck.Body.Close()
	if newCheck.StatusCode != http.StatusOK {
		t.Fatalf("new token status = %d, want 200", newCheck.StatusCode)
	}

	// 5. Kick -> closes worker sessions, calls provisioner kick, returns 204
	kickRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants/vasya/kick", ownerKey, nil, nil, "")
	kickRes.Body.Close()
	if kickRes.StatusCode != http.StatusNoContent {
		t.Fatalf("kick status = %d, want 204", kickRes.StatusCode)
	}
	if workerHub.get(vasyaSessID) != nil {
		t.Fatal("expected vasya session to be closed on kick")
	}
	prov.mu.Lock()
	if !slices.Equal(prov.kicked, []string{"vasya"}) {
		t.Fatalf("unexpected kicked calls: %+v", prov.kicked)
	}
	prov.mu.Unlock()

	// 6. QR SVG -> 200, image/svg+xml, valid <svg
	qrRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/admin/grants/vasya/qr.svg", ownerKey, nil, nil, "")
	defer qrRes.Body.Close()
	if qrRes.StatusCode != http.StatusOK {
		t.Fatalf("qr.svg status = %d, want 200", qrRes.StatusCode)
	}
	if ct := qrRes.Header.Get("Content-Type"); !strings.HasPrefix(ct, "image/svg+xml") {
		t.Fatalf("qr.svg Content-Type = %q, want image/svg+xml", ct)
	}
	qrBody, _ := io.ReadAll(qrRes.Body)
	if !strings.HasPrefix(string(qrBody), "<svg") || !strings.Contains(string(qrBody), "</svg>") || !strings.Contains(string(qrBody), "viewBox=") {
		t.Fatalf("invalid SVG response: %q", string(qrBody))
	}

	// 7. Delete with ?purge=1 -> 204, calls provisioner delete with purge_files=true
	delRes := doJSON(t, client, http.MethodDelete, ts.URL+"/api/admin/grants/vasya?purge=1", ownerKey, nil, nil, "")
	delRes.Body.Close()
	if delRes.StatusCode != http.StatusNoContent {
		t.Fatalf("DELETE status = %d, want 204", delRes.StatusCode)
	}
	prov.mu.Lock()
	if len(prov.deleteReqs) != 1 || prov.deleteReqs[0].ID != "vasya" || !prov.deleteReqs[0].PurgeFiles || !slices.Equal(prov.deleteReqs[0].PreviousDirs, []string{"/home/srv-u-vasya/work", "/home/srv-u-vasya/proj"}) {
		t.Fatalf("unexpected deleteReqs: %+v", prov.deleteReqs)
	}
	prov.mu.Unlock()

	// Deleted grant is gone.
	afterListRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/admin/grants", ownerKey, nil, nil, "")
	defer afterListRes.Body.Close()
	var afterList []GrantView
	if err := json.NewDecoder(afterListRes.Body).Decode(&afterList); err != nil {
		t.Fatal(err)
	}
	if len(afterList) != 0 {
		t.Fatalf("expected empty list after delete, got %+v", afterList)
	}
}

func TestEventsWebSocketPush(t *testing.T) {
	s, ts, store := newTestGateway(t, "")
	ownerKey := s.cfg.Key
	vasyaToken := "vasya-events-token-1234567890"
	if err := store.Upsert(Grant{
		ID:           "vasya",
		Label:        "Vasya",
		Token:        vasyaToken,
		TokenVersion: 1,
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
	}); err != nil {
		t.Fatal(err)
	}

	ownerSessID := strings.Repeat("1", 32)
	vasyaSessID := strings.Repeat("2", 32)
	addFakeSession(s.h, ownerSessID, "")
	addFakeSession(s.h, vasyaSessID, "vasya")

	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/events"

	// Owner connects and receives initial sessions + grants frames.
	ownerWS, _, err := websocket.DefaultDialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + ownerKey}})
	if err != nil {
		t.Fatalf("owner ws dial failed: %v", err)
	}
	defer ownerWS.Close()

	readEvent := func(conn *websocket.Conn, timeout time.Duration) (string, json.RawMessage, error) {
		conn.SetReadDeadline(time.Now().Add(timeout))
		_, data, err := conn.ReadMessage()
		if err != nil {
			return "", nil, err
		}
		var env struct {
			Type string `json:"type"`
		}
		if err := json.Unmarshal(data, &env); err != nil {
			return "", nil, err
		}
		return env.Type, data, nil
	}

	gotSessions := false
	gotGrants := false
	for i := 0; i < 2; i++ {
		typ, raw, err := readEvent(ownerWS, time.Second)
		if err != nil {
			t.Fatalf("owner initial frame %d failed: %v", i, err)
		}
		switch typ {
		case "sessions":
			var msg struct {
				Sessions []Info `json:"sessions"`
			}
			if err := json.Unmarshal(raw, &msg); err != nil {
				t.Fatal(err)
			}
			if len(msg.Sessions) != 2 {
				t.Fatalf("owner expected 2 sessions, got %+v", msg.Sessions)
			}
			gotSessions = true
		case "grants":
			var msg struct {
				Grants []GrantView `json:"grants"`
			}
			if err := json.Unmarshal(raw, &msg); err != nil {
				t.Fatal(err)
			}
			if len(msg.Grants) != 1 || msg.Grants[0].ID != "vasya" {
				t.Fatalf("owner initial grants mismatch: %+v", msg.Grants)
			}
			gotGrants = true
		default:
			t.Fatalf("unexpected event type %q", typ)
		}
	}
	if !gotSessions || !gotGrants {
		t.Fatalf("owner missing initial frames: sessions=%v grants=%v", gotSessions, gotGrants)
	}

	// Owner creates a new grant via POST /api/admin/grants -> receives pushed grants update within 200ms!
	client := &http.Client{}
	start := time.Now()
	createRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", ownerKey, nil, map[string]any{
		"id":    "petya",
		"label": "Petya",
	}, "")
	createRes.Body.Close()
	if createRes.StatusCode != http.StatusCreated {
		t.Fatalf("POST petya status = %d", createRes.StatusCode)
	}

	var typ string
	var raw []byte
	for {
		remaining := 200*time.Millisecond - time.Since(start)
		if remaining <= 0 {
			t.Fatalf("owner did not receive pushed grants update within 200ms (elapsed %v)", time.Since(start))
		}
		var err error
		typ, raw, err = readEvent(ownerWS, remaining)
		if err != nil {
			t.Fatalf("owner did not receive pushed grants update within 200ms (elapsed %v): %v", time.Since(start), err)
		}
		if typ == "grants" {
			break
		}
		if typ != "sessions" {
			t.Fatalf("expected pushed grants event, got %q", typ)
		}
	}
	var pushedGrants struct {
		Grants []GrantView `json:"grants"`
	}
	if err := json.Unmarshal(raw, &pushedGrants); err != nil {
		t.Fatal(err)
	}
	if len(pushedGrants.Grants) != 2 {
		t.Fatalf("expected 2 grants after create, got %+v", pushedGrants.Grants)
	}

	// Worker connects to /api/events -> receives ONLY their own sessions, NEVER grants or owner sessions.
	workerWS, _, err := websocket.DefaultDialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + vasyaToken}})
	if err != nil {
		t.Fatalf("worker ws dial failed: %v", err)
	}
	defer workerWS.Close()

	typ, raw, err = readEvent(workerWS, time.Second)
	if err != nil {
		t.Fatalf("worker initial frame failed: %v", err)
	}
	if typ != "sessions" {
		t.Fatalf("worker received non-sessions event %q", typ)
	}
	var workerSess struct {
		Sessions []Info `json:"sessions"`
	}
	if err := json.Unmarshal(raw, &workerSess); err != nil {
		t.Fatal(err)
	}
	if len(workerSess.Sessions) != 1 || workerSess.Sessions[0].ID != vasyaSessID {
		t.Fatalf("worker saw wrong sessions: %+v", workerSess.Sessions)
	}

	// Trigger another grant change (creating kolya) and make sure worker NEVER receives a grants frame.
	kolyaRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", ownerKey, nil, map[string]any{"id": "kolya"}, "")
	kolyaRes.Body.Close()
	if kolyaRes.StatusCode != http.StatusCreated {
		t.Fatalf("POST kolya status = %d", kolyaRes.StatusCode)
	}
	if typ, _, err := readEvent(workerWS, 150*time.Millisecond); err == nil {
		t.Fatalf("worker unexpectedly received frame %q on unrelated grant change", typ)
	}

	// Pause vasya -> worker WS closes immediately!
	pauseRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/vasya", ownerKey, nil, map[string]any{"status": "paused"}, "")
	pauseRes.Body.Close()
	if pauseRes.StatusCode != http.StatusOK {
		t.Fatalf("pause vasya status = %d", pauseRes.StatusCode)
	}
	if _, _, err := readEvent(workerWS, 250*time.Millisecond); err == nil {
		t.Fatal("expected worker WS to close immediately on pause")
	}
}

func TestAdminGrantsWithRealAdminHandlerAndTildeDirs(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "config"))

	workerSock, _ := startFakeWorkerUnixServer(t, "vasya")
	ownerSock, _ := startFakeWorkerUnixServer(t, "")
	teamSock, _ := startFakeWorkerUnixServer(t, "")

	fb := &fakeProvisionBackend{
		ensureResp: ProvisionResponse{
			Socket: workerSock,
			UID:    2002,
			Home:   "/home/srv-u-vasya",
		},
	}
	adminSock := filepath.Join(t.TempDir(), "admin.sock")
	adminLn, err := net.Listen("unix", adminSock)
	if err != nil {
		t.Fatal(err)
	}
	adminSrv := &http.Server{Handler: adminHandler(fb)}
	go adminSrv.Serve(adminLn)
	t.Cleanup(func() {
		adminSrv.Close()
		adminLn.Close()
		_ = os.Remove(adminSock)
	})

	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	listenAddr := l.Addr().String()
	l.Close()

	if err := setup([]string{"--config-only", "--domain", "srv.example.test", "--listen", listenAddr}); err != nil {
		t.Fatal(err)
	}
	cfg, err := loadSettings()
	if err != nil {
		t.Fatal(err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() {
		done <- serveZone(ctx, cfg, newHub(config.Config{}), zones{
			upstream:      teamSock,
			ownerUpstream: ownerSock,
			adminUpstream: adminSock,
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

	baseURL := "http://" + listenAddr
	client := &http.Client{Timeout: 3 * time.Second}
	deadline := time.Now().Add(3 * time.Second)
	for {
		req, _ := http.NewRequest(http.MethodGet, baseURL+"/api/admin/grants", nil)
		req.Host = cfg.Domain
		req.Header.Set("Authorization", "Bearer "+cfg.Key)
		res, err := client.Do(req)
		if err == nil {
			res.Body.Close()
			if res.StatusCode == http.StatusOK {
				break
			}
		}
		if time.Now().After(deadline) {
			t.Fatalf("gateway did not become ready: %v", err)
		}
		time.Sleep(20 * time.Millisecond)
	}

	callGate := func(method, path string, body any) *http.Response {
		t.Helper()
		var rdr io.Reader
		if body != nil {
			b, err := json.Marshal(body)
			if err != nil {
				t.Fatal(err)
			}
			rdr = bytes.NewReader(b)
		}
		req, err := http.NewRequest(method, baseURL+path, rdr)
		if err != nil {
			t.Fatal(err)
		}
		req.Host = cfg.Domain
		req.Header.Set("Authorization", "Bearer "+cfg.Key)
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		res, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		return res
	}

	// Reject ~other and .. traversal
	for _, badDir := range []string{"~other/work", "~/../etc"} {
		res := callGate(http.MethodPost, "/api/admin/grants", map[string]any{
			"id":           "badguy",
			"allowed_dirs": []string{badDir},
		})
		res.Body.Close()
		if res.StatusCode != http.StatusBadRequest {
			t.Fatalf("POST with %q status = %d, want 400", badDir, res.StatusCode)
		}
	}

	// POST with ~/work -> real adminHandler normalizes and passes /home/srv-u-vasya/work to backend
	postRes := callGate(http.MethodPost, "/api/admin/grants", map[string]any{
		"id":           "vasya",
		"allowed_dirs": []string{"~/work"},
	})
	postBody, _ := io.ReadAll(postRes.Body)
	postRes.Body.Close()
	if postRes.StatusCode != http.StatusCreated {
		t.Fatalf("POST status = %d body=%s", postRes.StatusCode, string(postBody))
	}
	if len(fb.ensureCalls) != 1 || !slices.Equal(fb.ensureCalls[0].AllowedDirs, []string{"/home/srv-u-vasya/work"}) {
		t.Fatalf("ensureCalls mismatch: %+v", fb.ensureCalls)
	}

	// PATCH with ~/work and ~/proj -> real adminHandler receives normalized PreviousDirs and AllowedDirs
	patchRes := callGate(http.MethodPatch, "/api/admin/grants/vasya", map[string]any{
		"allowed_dirs": []string{"~/work", "~/proj"},
	})
	patchBody, _ := io.ReadAll(patchRes.Body)
	patchRes.Body.Close()
	if patchRes.StatusCode != http.StatusOK {
		t.Fatalf("PATCH status = %d body=%s", patchRes.StatusCode, string(patchBody))
	}
	if len(fb.updateCalls) != 1 ||
		!slices.Equal(fb.updateCalls[0].PreviousDirs, []string{"/home/srv-u-vasya/work"}) ||
		!slices.Equal(fb.updateCalls[0].AllowedDirs, []string{"/home/srv-u-vasya/work", "/home/srv-u-vasya/proj"}) {
		t.Fatalf("updateCalls mismatch: %+v", fb.updateCalls)
	}

	// DELETE ?purge=1 -> real adminHandler receives normalized PreviousDirs
	delRes := callGate(http.MethodDelete, "/api/admin/grants/vasya?purge=1", nil)
	delBody, _ := io.ReadAll(delRes.Body)
	delRes.Body.Close()
	if delRes.StatusCode != http.StatusNoContent {
		t.Fatalf("DELETE status = %d body=%s", delRes.StatusCode, string(delBody))
	}
	if len(fb.deleteCalls) != 1 ||
		!fb.deleteCalls[0].PurgeFiles ||
		!slices.Equal(fb.deleteCalls[0].PreviousDirs, []string{"/home/srv-u-vasya/work", "/home/srv-u-vasya/proj"}) {
		t.Fatalf("deleteCalls mismatch: %+v", fb.deleteCalls)
	}
}

func TestPausedWorkerStalledSocketDoesNotBlockGateway(t *testing.T) {
	stalledSock := filepath.Join(t.TempDir(), "stalled.sock")
	stalledLn, err := net.Listen("unix", stalledSock)
	if err != nil {
		t.Fatal(err)
	}
	unblock := make(chan struct{})
	var stalledDials atomic.Int64
	stalledSrv := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		stalledDials.Add(1)
		select {
		case <-unblock:
		case <-r.Context().Done():
		}
	})}
	go stalledSrv.Serve(stalledLn)
	t.Cleanup(func() {
		close(unblock)
		stalledSrv.Close()
		stalledLn.Close()
		_ = os.Remove(stalledSock)
	})

	activeSock, activeHub := startFakeWorkerUnixServer(t, "active_w")
	ownerSock, _ := startFakeWorkerUnixServer(t, "")
	addFakeSession(activeHub, strings.Repeat("a", 32), "active_w")

	s, ts, store := newTestGateway(t, "")
	s.ownerProxy = workerProxy(ownerSock)
	for _, gr := range []Grant{
		{ID: "active_w", Token: "tok-active-1234567890", Status: "active", AllowDesktop: true, AllowWeb: true, Socket: activeSock},
		{ID: "paused_w", Token: "tok-paused-1234567890", Status: "paused", AllowDesktop: true, AllowWeb: true, Socket: stalledSock},
		{ID: "revoked_w", Token: "tok-revoked-123456789", Status: "revoked", AllowDesktop: true, AllowWeb: true, Socket: stalledSock},
		{ID: "expired_w", Token: "tok-expired-123456789", Status: "active", ExpiresAt: time.Now().Add(-time.Minute).Unix(), AllowDesktop: true, AllowWeb: true, Socket: stalledSock},
	} {
		if err := store.Upsert(gr); err != nil {
			t.Fatal(err)
		}
	}

	client := &http.Client{Timeout: 3 * time.Second}
	start := time.Now()

	sessRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/sessions", s.cfg.Key, nil, nil, "")
	var sessions []Info
	if err := json.NewDecoder(sessRes.Body).Decode(&sessions); err != nil {
		sessRes.Body.Close()
		t.Fatal(err)
	}
	sessRes.Body.Close()
	if sessRes.StatusCode != http.StatusOK || len(sessions) != 1 || sessions[0].Worker != "active_w" {
		t.Fatalf("GET /api/sessions = %d %+v", sessRes.StatusCode, sessions)
	}

	grantsRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/admin/grants", s.cfg.Key, nil, nil, "")
	var grants []GrantView
	if err := json.NewDecoder(grantsRes.Body).Decode(&grants); err != nil {
		grantsRes.Body.Close()
		t.Fatal(err)
	}
	grantsRes.Body.Close()
	if grantsRes.StatusCode != http.StatusOK || len(grants) != 4 {
		t.Fatalf("GET /api/admin/grants = %d len=%d", grantsRes.StatusCode, len(grants))
	}

	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/events"
	ws, _, err := websocket.DefaultDialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + s.cfg.Key}})
	if err != nil {
		t.Fatalf("events WS dial failed: %v", err)
	}
	defer ws.Close()
	for i := 0; i < 2; i++ {
		ws.SetReadDeadline(time.Now().Add(500 * time.Millisecond))
		if _, _, err := ws.ReadMessage(); err != nil {
			t.Fatalf("events WS initial frame %d failed: %v", i, err)
		}
	}

	if elapsed := time.Since(start); elapsed > 500*time.Millisecond {
		t.Fatalf("gateway stalled on non-active worker sockets (%v)", elapsed)
	}
	if calls := stalledDials.Load(); calls != 0 {
		t.Fatalf("stalled non-active worker sockets were dialed %d times, want 0", calls)
	}
}

func TestFullAccessGrantLifecycleAndIsolation(t *testing.T) {
	ownerSock, ownerHub := startFakeWorkerUnixServer(t, "")
	otherSock, otherHub := startFakeWorkerUnixServer(t, "other")
	ownerSessID := strings.Repeat("1", 32)
	otherSessID := strings.Repeat("2", 32)
	addFakeSession(ownerHub, ownerSessID, "")
	addFakeSession(otherHub, otherSessID, "other")

	hydroSock, _ := startFakeWorkerUnixServer(t, "hydro")
	fb := &fakeProvisionBackend{
		ensureResp: ProvisionResponse{
			Socket: hydroSock,
			UID:    2003,
			Home:   "/home/srv-u-hydro",
		},
	}
	adminSock := filepath.Join(t.TempDir(), "admin.sock")
	adminLn, err := net.Listen("unix", adminSock)
	if err != nil {
		t.Fatal(err)
	}
	adminSrv := &http.Server{Handler: adminHandler(fb)}
	go adminSrv.Serve(adminLn)
	t.Cleanup(func() {
		adminSrv.Close()
		adminLn.Close()
		_ = os.Remove(adminSock)
	})
	s, ts, store := newTestGateway(t, adminSock)
	s.ownerProxy = workerProxy(ownerSock)
	if err := store.Upsert(Grant{
		ID:           "other",
		Token:        "tok-other-worker-123456",
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
		Socket:       otherSock,
	}); err != nil {
		t.Fatal(err)
	}

	client := &http.Client{
		Timeout: 5 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}

	// 1. Create a FullAccess grant -> does NOT call provisioner EnsureWorker, normalizes fields.
	createRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", s.cfg.Key, nil, map[string]any{
		"id":           "hydro",
		"label":        "Hydro Root",
		"full_access":  true,
		"read_only":    true,
		"allow_shell":  false,
		"max_sessions": 4,
		"memory_mb":    2048,
		"cpu_percent":  150,
	}, "")
	var created GrantView
	if err := json.NewDecoder(createRes.Body).Decode(&created); err != nil {
		createRes.Body.Close()
		t.Fatal(err)
	}
	createRes.Body.Close()
	if createRes.StatusCode != http.StatusCreated {
		t.Fatalf("create full_access status = %d, want 201", createRes.StatusCode)
	}
	if !created.FullAccess || created.ReadOnly || !created.AllowShell || created.MaxSessions != 0 || created.MemoryMB != 0 || created.CPUPercent != 0 || created.Socket != "" {
		t.Fatalf("full_access grant not normalized: %+v", created)
	}
	if len(fb.ensureCalls) != 0 {
		t.Fatalf("expected 0 ensureCalls for full_access grant, got %d", len(fb.ensureCalls))
	}

	// 2. Bearer desktop auth: catalog exposes fullAccess=true, isAdmin=false, canInvite=false;
	// MUST NOT see owner's personal sessions or other workers' sessions!
	catRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", created.Token, nil, nil, "")
	var cat map[string]any
	if err := json.NewDecoder(catRes.Body).Decode(&cat); err != nil {
		catRes.Body.Close()
		t.Fatal(err)
	}
	catRes.Body.Close()
	if catRes.StatusCode != http.StatusOK || cat["fullAccess"] != true || cat["isAdmin"] != false || cat["canInvite"] != false || cat["role"] != "owner" {
		t.Fatalf("full_access catalog mismatch: status=%d body=%+v", catRes.StatusCode, cat)
	}

	sessRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/sessions", created.Token, nil, nil, "")
	var sessions []Info
	if err := json.NewDecoder(sessRes.Body).Decode(&sessions); err != nil {
		sessRes.Body.Close()
		t.Fatal(err)
	}
	sessRes.Body.Close()
	if sessRes.StatusCode != http.StatusOK || len(sessions) != 0 {
		t.Fatalf("full_access MUST see 0 owner sessions before creating own: status=%d %+v", sessRes.StatusCode, sessions)
	}

	// Direct access to owner's session (output / ask-batch / wait) MUST return 404!
	for _, check := range []struct {
		method string
		path   string
		body   any
	}{
		{http.MethodGet, "/api/sessions/" + ownerSessID + "/output", nil},
		{http.MethodPost, "/api/sessions/" + ownerSessID + "/close", nil},
		{http.MethodPost, "/api/sessions/ask-batch", map[string]any{"prompts": []map[string]any{{"session": ownerSessID, "prompt": "hi"}}}},
		{http.MethodPost, "/api/sessions/wait", map[string]any{"sessions": []string{"*"}}},
	} {
		r := doJSON(t, client, check.method, ts.URL+check.path, created.Token, nil, check.body, "")
		r.Body.Close()
		if r.StatusCode != http.StatusNotFound {
			t.Fatalf("full_access %s %s = %d, want 404 (owner session must stay private)", check.method, check.path, r.StatusCode)
		}
	}

	// Record a session created by hydro -> hydro sees ONLY his own session, while real owner sees both (hydro's tagged worker="hydro")!
	hydroSessID := strings.Repeat("3", 32)
	addFakeSession(ownerHub, hydroSessID, "")
	s.setGrantSession(hydroSessID, "hydro")

	sessRes2 := doJSON(t, client, http.MethodGet, ts.URL+"/api/sessions", created.Token, nil, nil, "")
	var hydroSessions []Info
	if err := json.NewDecoder(sessRes2.Body).Decode(&hydroSessions); err != nil {
		sessRes2.Body.Close()
		t.Fatal(err)
	}
	sessRes2.Body.Close()
	if sessRes2.StatusCode != http.StatusOK || len(hydroSessions) != 1 || hydroSessions[0].ID != hydroSessID || hydroSessions[0].ReadOnly {
		t.Fatalf("full_access own sessions mismatch: status=%d %+v", sessRes2.StatusCode, hydroSessions)
	}

	ownerSessRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/sessions", s.cfg.Key, nil, nil, "")
	var ownerVisible []Info
	if err := json.NewDecoder(ownerSessRes.Body).Decode(&ownerVisible); err != nil {
		ownerSessRes.Body.Close()
		t.Fatal(err)
	}
	ownerSessRes.Body.Close()
	foundHydroTag := false
	for _, row := range ownerVisible {
		if row.ID == hydroSessID && row.Worker == "hydro" {
			foundHydroTag = true
		}
	}
	if !foundHydroTag {
		t.Fatalf("real owner should see hydro full_access session tagged worker=hydro, got %+v", ownerVisible)
	}

	// Admin endpoints remain forbidden (404) for full_access grant!
	adminRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/admin/grants", created.Token, nil, nil, "")
	adminRes.Body.Close()
	if adminRes.StatusCode != http.StatusNotFound {
		t.Fatalf("full_access GET /api/admin/grants = %d, want 404", adminRes.StatusCode)
	}

	// 3. Web login via ?key= sets cookie, redirects to /team/, works on /team/api/catalog & blocks /team/api/admin/grants.
	loginReq, _ := http.NewRequest(http.MethodGet, ts.URL+"/?key="+url.QueryEscape(created.Token), nil)
	loginReq.Host = s.cfg.Domain
	loginRes, err := client.Do(loginReq)
	if err != nil {
		t.Fatal(err)
	}
	loginRes.Body.Close()
	if loginRes.StatusCode != http.StatusSeeOther || loginRes.Header.Get("Location") != "/team/" {
		t.Fatalf("web ?key= login = %d loc=%q, want 303 /team/", loginRes.StatusCode, loginRes.Header.Get("Location"))
	}
	var authCookie *http.Cookie
	for _, c := range loginRes.Cookies() {
		if c.Name == s.cookieName() {
			authCookie = c
		}
	}
	if authCookie == nil {
		t.Fatal("missing auth cookie after ?key= login")
	}
	webCatRes := doJSON(t, client, http.MethodGet, ts.URL+"/team/api/catalog", "", authCookie, nil, "")
	var webCat map[string]any
	if err := json.NewDecoder(webCatRes.Body).Decode(&webCat); err != nil {
		webCatRes.Body.Close()
		t.Fatal(err)
	}
	webCatRes.Body.Close()
	if webCatRes.StatusCode != http.StatusOK || webCat["fullAccess"] != true || webCat["isAdmin"] != false {
		t.Fatalf("web /team/api/catalog mismatch: %d %+v", webCatRes.StatusCode, webCat)
	}
	webAdminRes := doJSON(t, client, http.MethodGet, ts.URL+"/team/api/admin/grants", "", authCookie, nil, "")
	webAdminRes.Body.Close()
	if webAdminRes.StatusCode != http.StatusNotFound {
		t.Fatalf("web /team/api/admin/grants = %d, want 404", webAdminRes.StatusCode)
	}

	// 4. /api/events WS: receives ONLY hydro's own session (no owner sessions, no grants frame), and live-retires when paused!
	wsURL := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/events"
	ws, _, err := websocket.DefaultDialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + created.Token}})
	if err != nil {
		t.Fatalf("full_access events WS dial failed: %v", err)
	}
	defer ws.Close()
	ws.SetReadDeadline(time.Now().Add(500 * time.Millisecond))
	_, rawMsg, err := ws.ReadMessage()
	if err != nil {
		t.Fatalf("full_access events WS initial frame failed: %v", err)
	}
	var firstEv struct {
		Type     string `json:"type"`
		Sessions []Info `json:"sessions"`
	}
	if err := json.Unmarshal(rawMsg, &firstEv); err != nil || firstEv.Type != "sessions" || len(firstEv.Sessions) != 1 || firstEv.Sessions[0].ID != hydroSessID {
		t.Fatalf("unexpected initial WS event (must only contain hydroSessID): %s", string(rawMsg))
	}

	// Pause full_access grant -> WS must close immediately and token must return 401!
	pauseRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/hydro", s.cfg.Key, nil, map[string]any{"status": "paused"}, "")
	pauseRes.Body.Close()
	if pauseRes.StatusCode != http.StatusOK {
		t.Fatalf("pause full_access status = %d", pauseRes.StatusCode)
	}
	ws.SetReadDeadline(time.Now().Add(500 * time.Millisecond))
	if _, _, err := ws.ReadMessage(); err == nil {
		t.Fatal("expected paused full_access WS to close")
	}
	deniedRes := doJSON(t, client, http.MethodGet, ts.URL+"/api/sessions", created.Token, nil, nil, "")
	deniedRes.Body.Close()
	if deniedRes.StatusCode != http.StatusUnauthorized {
		t.Fatalf("paused full_access GET /api/sessions = %d, want 401", deniedRes.StatusCode)
	}

	// Resume + kick + downgrade -> full_access=false calls ensure; upgrade -> full_access=true calls delete(purge=false).
	resumeRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/hydro", s.cfg.Key, nil, map[string]any{"status": "active"}, "")
	resumeRes.Body.Close()
	kickRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants/hydro/kick", s.cfg.Key, nil, nil, "")
	kickRes.Body.Close()
	if kickRes.StatusCode != http.StatusNoContent || len(fb.kickCalls) != 0 {
		t.Fatalf("kick full_access status=%d kickCalls=%d", kickRes.StatusCode, len(fb.kickCalls))
	}

	downRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/hydro", s.cfg.Key, nil, map[string]any{
		"full_access": false,
		"memory_mb":   2048,
	}, "")
	var downgraded GrantView
	if err := json.NewDecoder(downRes.Body).Decode(&downgraded); err != nil {
		downRes.Body.Close()
		t.Fatal(err)
	}
	downRes.Body.Close()
	if downRes.StatusCode != http.StatusOK || downgraded.FullAccess || downgraded.Socket == "" || len(fb.ensureCalls) != 1 {
		t.Fatalf("downgrade mismatch: status=%d %+v ensureCalls=%d", downRes.StatusCode, downgraded, len(fb.ensureCalls))
	}

	upRes := doJSON(t, client, http.MethodPatch, ts.URL+"/api/admin/grants/hydro", s.cfg.Key, nil, map[string]any{
		"full_access": true,
	}, "")
	var upgraded GrantView
	if err := json.NewDecoder(upRes.Body).Decode(&upgraded); err != nil {
		upRes.Body.Close()
		t.Fatal(err)
	}
	upRes.Body.Close()
	if upRes.StatusCode != http.StatusOK || !upgraded.FullAccess || upgraded.Socket != "" || len(fb.deleteCalls) != 1 || fb.deleteCalls[0].PurgeFiles {
		t.Fatalf("upgrade mismatch: status=%d %+v deleteCalls=%+v", upRes.StatusCode, upgraded, fb.deleteCalls)
	}

	// Delete full_access grant -> succeeds without calling provisioner delete again.
	delRes := doJSON(t, client, http.MethodDelete, ts.URL+"/api/admin/grants/hydro", s.cfg.Key, nil, nil, "")
	delRes.Body.Close()
	if delRes.StatusCode != http.StatusNoContent || len(fb.deleteCalls) != 1 {
		t.Fatalf("delete full_access status=%d deleteCalls=%d", delRes.StatusCode, len(fb.deleteCalls))
	}
}

func TestOneTimeInvitesAndPerDeviceRevocation(t *testing.T) {
	ownerSock, _ := startFakeWorkerUnixServer(t, "")
	s, ts, _ := newTestGateway(t, "")
	s.ownerProxy = workerProxy(ownerSock)

	client := &http.Client{Timeout: 5 * time.Second}

	// 1. Creating a grant auto-issues a 1-time invite code, clean /join/<CODE> URL, and srv:// deep-link.
	createRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants", s.cfg.Key, nil, map[string]any{
		"id":          "alex",
		"label":       "Alex",
		"full_access": true,
	}, "")
	var created GrantView
	if err := json.NewDecoder(createRes.Body).Decode(&created); err != nil {
		createRes.Body.Close()
		t.Fatal(err)
	}
	createRes.Body.Close()
	if createRes.StatusCode != http.StatusCreated || created.InviteCode == "" || !strings.HasSuffix(created.InviteURL, "/join/"+created.InviteCode) || !strings.HasPrefix(created.DeepLink, "srv://join?") || created.Role != "full" {
		t.Fatalf("expected auto-issued one-time invite, got %+v", created)
	}

	// 2. Public GET /join/<CODE> returns HTML landing page & GET /api/invite/<CODE> returns safe metadata (never a token).
	pageReq, _ := http.NewRequest(http.MethodGet, ts.URL+"/join/"+created.InviteCode, nil)
	pageReq.Host = s.cfg.Domain
	pageRes, err := client.Do(pageReq)
	if err != nil {
		t.Fatal(err)
	}
	pageBody, _ := io.ReadAll(pageRes.Body)
	pageRes.Body.Close()
	if pageRes.StatusCode != http.StatusOK || !strings.Contains(string(pageBody), "join.js") {
		t.Fatalf("GET /join/<code> status=%d body_len=%d", pageRes.StatusCode, len(pageBody))
	}

	lookReq, _ := http.NewRequest(http.MethodGet, ts.URL+"/api/invite/"+created.InviteCode, nil)
	lookReq.Host = s.cfg.Domain
	lookRes, err := client.Do(lookReq)
	if err != nil {
		t.Fatal(err)
	}
	var meta map[string]any
	if err := json.NewDecoder(lookRes.Body).Decode(&meta); err != nil {
		lookRes.Body.Close()
		t.Fatal(err)
	}
	lookRes.Body.Close()
	if lookRes.StatusCode != http.StatusOK || meta["id"] != "alex" || meta["role"] != "full" || meta["token"] != nil {
		t.Fatalf("GET /api/invite/<code> mismatch: status=%d %+v", lookRes.StatusCode, meta)
	}

	// 3. Desktop claims 1-time invite -> receives per-device token; second claim with same code MUST fail 404!
	claim1Res := doJSON(t, client, http.MethodPost, ts.URL+"/api/invite/claim", "", nil, map[string]any{
		"code":        created.InviteCode,
		"channel":     "desktop",
		"device_name": "MacBook Pro",
	}, "")
	var claim1 struct {
		OK       bool   `json:"ok"`
		Token    string `json:"token"`
		DeviceID string `json:"device_id"`
	}
	if err := json.NewDecoder(claim1Res.Body).Decode(&claim1); err != nil {
		claim1Res.Body.Close()
		t.Fatal(err)
	}
	claim1Res.Body.Close()
	if claim1Res.StatusCode != http.StatusOK || !claim1.OK || claim1.Token == "" || claim1.DeviceID == "" {
		t.Fatalf("desktop claim failed: status=%d %+v", claim1Res.StatusCode, claim1)
	}

	replayRes := doJSON(t, client, http.MethodPost, ts.URL+"/api/invite/claim", "", nil, map[string]any{
		"code":        created.InviteCode,
		"channel":     "desktop",
		"device_name": "Attacker",
	}, "")
	replayRes.Body.Close()
	if replayRes.StatusCode != http.StatusNotFound {
		t.Fatalf("replayed invite code = %d, want 404", replayRes.StatusCode)
	}

	// 4. Issue a second invite without kicking Device 1; Web claims Device 2 with HttpOnly device cookie.
	inv2Res := doJSON(t, client, http.MethodPost, ts.URL+"/api/admin/grants/alex/invite", s.cfg.Key, nil, nil, "")
	var inv2 GrantView
	if err := json.NewDecoder(inv2Res.Body).Decode(&inv2); err != nil {
		inv2Res.Body.Close()
		t.Fatal(err)
	}
	inv2Res.Body.Close()
	if inv2Res.StatusCode != http.StatusOK || inv2.InviteCode == "" || len(inv2.Devices) != 1 {
		t.Fatalf("second invite mismatch: status=%d %+v", inv2Res.StatusCode, inv2)
	}

	claim2Res := doJSON(t, client, http.MethodPost, ts.URL+"/api/invite/claim", "", nil, map[string]any{
		"code":        inv2.InviteCode,
		"channel":     "web",
		"device_name": "Chrome · macOS",
	}, "https://"+s.cfg.Domain)
	var webCookie *http.Cookie
	for _, c := range claim2Res.Cookies() {
		if c.Name == s.cookieName() {
			webCookie = c
		}
	}
	claim2Res.Body.Close()
	if claim2Res.StatusCode != http.StatusOK || webCookie == nil {
		t.Fatalf("web claim failed: status=%d cookie=%v", claim2Res.StatusCode, webCookie)
	}

	// Both devices authenticate cleanly.
	d1Cat := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", claim1.Token, nil, nil, "")
	d1Cat.Body.Close()
	d2Cat := doJSON(t, client, http.MethodGet, ts.URL+"/team/api/catalog", "", webCookie, nil, "")
	d2Cat.Body.Close()
	if d1Cat.StatusCode != http.StatusOK || d2Cat.StatusCode != http.StatusOK {
		t.Fatalf("both claimed devices must authenticate: d1=%d d2=%d", d1Cat.StatusCode, d2Cat.StatusCode)
	}

	// 5. Revoke ONLY Device 1 -> Device 1 is immediately denied (401) while Device 2 stays signed in (200)!
	revRes := doJSON(t, client, http.MethodDelete, ts.URL+"/api/admin/grants/alex/devices/"+claim1.DeviceID, s.cfg.Key, nil, nil, "")
	var afterRev GrantView
	if err := json.NewDecoder(revRes.Body).Decode(&afterRev); err != nil {
		revRes.Body.Close()
		t.Fatal(err)
	}
	revRes.Body.Close()
	if revRes.StatusCode != http.StatusOK || len(afterRev.Devices) != 1 {
		t.Fatalf("revoke device 1 mismatch: status=%d devices=%+v", revRes.StatusCode, afterRev.Devices)
	}

	d1After := doJSON(t, client, http.MethodGet, ts.URL+"/api/catalog", claim1.Token, nil, nil, "")
	d1After.Body.Close()
	d2After := doJSON(t, client, http.MethodGet, ts.URL+"/team/api/catalog", "", webCookie, nil, "")
	d2After.Body.Close()
	if d1After.StatusCode != http.StatusUnauthorized || d2After.StatusCode != http.StatusOK {
		t.Fatalf("selective device revocation failed: d1=%d (want 401), d2=%d (want 200)", d1After.StatusCode, d2After.StatusCode)
	}
}
