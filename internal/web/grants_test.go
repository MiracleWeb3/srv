//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net"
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

func TestGrantStoreCRUDAndRetire(t *testing.T) {
	for _, bad := range []string{"", "a", "A", "Vasya", "1vasya", "-vasya", "_vasya", "../root", "vasya!", "a b", "a012345678901234567890"} {
		if ValidWorkerID(bad) {
			t.Fatalf("expected invalid worker ID %q", bad)
		}
	}
	for _, good := range []string{"ab", "vasya", "worker_1-a", "a01234567890123456789"} {
		if !ValidWorkerID(good) {
			t.Fatalf("expected valid worker ID %q", good)
		}
	}

	path := filepath.Join(t.TempDir(), "grants.json")
	store, err := NewGrantStore(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{ID: "../bad", Token: "tok-bad-1234567890", Status: "active"}); err == nil {
		t.Fatal("expected error for invalid worker ID")
	}

	gr := Grant{
		ID:            "vasya",
		Label:         "Vasya Dev",
		Token:         "tok-vasya-1234567890",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    false,
		AllowedAgents: []string{"claude"},
		AllowedDirs:   []string{"~/work"},
		MaxSessions:   2,
		MemoryMB:      2048,
		CPUPercent:    100,
	}
	if err := store.Upsert(gr); err != nil {
		t.Fatal(err)
	}
	st, err := os.Stat(path)
	if err != nil || st.Mode().Perm() != 0600 {
		t.Fatalf("grants.json mode = %v, err = %v", st.Mode().Perm(), err)
	}

	reloaded, err := NewGrantStore(path)
	if err != nil {
		t.Fatal(err)
	}
	got, ok := reloaded.Get("vasya")
	if !ok || got.Label != "Vasya Dev" || got.Token != gr.Token || got.MemoryMB != 2048 || got.MaxSessions != 2 {
		t.Fatalf("reloaded grant mismatch: %+v ok=%v", got, ok)
	}
	if matched, ok := reloaded.MatchToken(gr.Token); !ok || matched.ID != "vasya" {
		t.Fatalf("MatchToken failed: %+v ok=%v", matched, ok)
	}
	if _, ok := reloaded.MatchToken("wrong-token"); ok {
		t.Fatal("matched wrong token")
	}
	if _, ok := reloaded.MatchToken(""); ok {
		t.Fatal("matched empty token")
	}

	ch := store.RetireChan("vasya")
	store.Retire("vasya")
	select {
	case <-ch:
	case <-time.After(200 * time.Millisecond):
		t.Fatal("Retire did not close RetireChan immediately")
	}
	ch2 := store.RetireChan("vasya")
	select {
	case <-ch2:
		t.Fatal("replacement RetireChan should still be open")
	default:
	}

	deleted, ok, err := store.Delete("vasya")
	if err != nil || !ok || deleted.ID != "vasya" {
		t.Fatalf("Delete failed: %+v ok=%v err=%v", deleted, ok, err)
	}
	select {
	case <-ch2:
	case <-time.After(200 * time.Millisecond):
		t.Fatal("Delete did not close RetireChan")
	}
	if _, ok := store.Get("vasya"); ok {
		t.Fatal("deleted grant still present")
	}
	reloaded2, err := NewGrantStore(path)
	if err != nil {
		t.Fatal(err)
	}
	if len(reloaded2.List()) != 0 {
		t.Fatalf("expected empty list after delete, got %+v", reloaded2.List())
	}
}

func TestBearerAndCookieAuthAndInstantRevoke(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")

	probe := filepath.Join(home, "probe")
	if err := os.WriteFile(probe, []byte("#!/bin/sh\nstty raw -echo\nprintf 'READY\\r\\n'\ncat\n"), 0700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "claude", Command: []string{probe}}}})
	store, err := NewGrantStore(filepath.Join(home, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}

	cfg := settings{
		Domain:      "example.test",
		DomainEntry: true,
		Path:        "ownerpath123456",
		Key:         "owner-secret-key-123456",
		Signing:     "signing-secret-at-least-32-chars!!",
	}
	s := &server{
		cfg:      cfg,
		h:        h,
		grants:   store,
		failures: map[string]attempt{},
		retire:   make(chan struct{}),
	}

	tlsSrv := httptest.NewTLSServer(s.handler(false))
	defer tlsSrv.Close()
	s.cfg.Domain = strings.TrimPrefix(tlsSrv.URL, "https://")
	client := tlsSrv.Client()
	client.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }

	doReq := func(method, rawURL, bearer string, cookie *http.Cookie, origin string, body any) *http.Response {
		t.Helper()
		var rdr io.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			rdr = bytes.NewReader(b)
		}
		req, err := http.NewRequest(method, tlsSrv.URL+rawURL, rdr)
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
		resp, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		return resp
	}

	vasya := Grant{
		ID:           "vasya",
		Token:        "worker-vasya-token-123456",
		TokenVersion: 1,
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
		AllowShell:   true,
	}
	if err := store.Upsert(vasya); err != nil {
		t.Fatal(err)
	}

	// Owner Bearer works without Origin on POST and GET
	r := doReq("GET", "/api/sessions", cfg.Key, nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("owner Bearer GET /api/sessions = %d", r.StatusCode)
	}
	r = doReq("POST", "/api/sessions", cfg.Key, nil, "", Launch{Host: "local", Dir: "~", Agent: "claude"})
	var ownerSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&ownerSess) != nil {
		t.Fatalf("owner Bearer POST /api/sessions = %d", r.StatusCode)
	}
	r.Body.Close()
	defer h.remove(ownerSess.ID)

	// Worker Bearer works without Origin
	r = doReq("GET", "/api/sessions", vasya.Token, nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("worker Bearer GET /api/sessions = %d", r.StatusCode)
	}
	// Worker cannot access owner secret path or admin routes
	r = doReq("GET", "/"+cfg.Path+"/api/sessions", vasya.Token, nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 404 {
		t.Fatalf("worker Bearer owner path = %d, want 404", r.StatusCode)
	}
	r = doReq("GET", "/api/admin/grants", vasya.Token, nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 404 {
		t.Fatalf("worker Bearer admin route = %d, want 404", r.StatusCode)
	}

	// Worker cookie login via magic link & POST /team/login
	r = doReq("GET", "/?key="+url.QueryEscape(vasya.Token), "", nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 303 || r.Header.Get("Location") != "/team/" || len(r.Cookies()) == 0 {
		t.Fatalf("worker magic link login status=%d loc=%q cookies=%v", r.StatusCode, r.Header.Get("Location"), r.Cookies())
	}
	workerCookie := r.Cookies()[0]
	r = doReq("GET", "/team/api/sessions", "", workerCookie, "", nil)
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("worker cookie GET /team/api/sessions = %d", r.StatusCode)
	}
	r = doReq("GET", "/team/api/admin/grants", "", workerCookie, "", nil)
	r.Body.Close()
	if r.StatusCode != 404 {
		t.Fatalf("worker cookie admin route = %d, want 404", r.StatusCode)
	}

	// allow_desktop: false rejects Bearer, allows web
	vasya.AllowDesktop = false
	if err := store.Upsert(vasya); err != nil {
		t.Fatal(err)
	}
	r = doReq("GET", "/api/sessions", vasya.Token, nil, "", nil)
	r.Body.Close()
	if r.StatusCode != 401 {
		t.Fatalf("allow_desktop=false Bearer = %d, want 401", r.StatusCode)
	}
	r = doReq("GET", "/team/api/sessions", "", workerCookie, "", nil)
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("allow_desktop=false cookie = %d, want 200", r.StatusCode)
	}

	// allow_web: false rejects cookie login & existing cookie
	vasya.AllowDesktop = true
	vasya.AllowWeb = false
	if err := store.Upsert(vasya); err != nil {
		t.Fatal(err)
	}
	r = doReq("GET", "/team/api/sessions", "", workerCookie, "", nil)
	r.Body.Close()
	if r.StatusCode != 401 {
		t.Fatalf("allow_web=false cookie = %d, want 401", r.StatusCode)
	}
	r = doReq("POST", "/team/login", "", nil, tlsSrv.URL, map[string]string{"key": vasya.Token})
	r.Body.Close()
	if r.StatusCode != 401 {
		t.Fatalf("allow_web=false login = %d, want 401", r.StatusCode)
	}

	// Clear rate limit and re-enable web + desktop for status checks & live WS revoke
	s.mu.Lock()
	clear(s.failures)
	s.mu.Unlock()
	vasya.AllowWeb = true
	if err := store.Upsert(vasya); err != nil {
		t.Fatal(err)
	}

	// Launch session as worker & connect desktop WebSocket
	r = doReq("POST", "/api/sessions", vasya.Token, nil, "", Launch{Host: "local", Dir: "~", Agent: "claude"})
	var workerSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&workerSess) != nil {
		t.Fatalf("worker POST /api/sessions = %d", r.StatusCode)
	}
	r.Body.Close()
	defer h.remove(workerSess.ID)

	wsURL := "wss" + strings.TrimPrefix(tlsSrv.URL, "https") + "/api/sessions/" + workerSess.ID + "/stream?v=2&client=desktop"
	dialer := websocket.Dialer{TLSClientConfig: client.Transport.(*http.Transport).TLSClientConfig}
	conn, _, err := dialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + vasya.Token}})
	if err != nil {
		t.Fatalf("worker desktop WS dial: %v", err)
	}
	defer conn.Close()
	var f frame
	if err := conn.ReadJSON(&f); err != nil || !f.Snapshot {
		t.Fatalf("expected initial desktop snapshot frame, got %+v err=%v", f, err)
	}

	// Pause/retire immediately closes live WS
	vasya.Status = "paused"
	if err := store.Upsert(vasya); err != nil {
		t.Fatal(err)
	}
	store.Retire("vasya")
	closed := make(chan error, 1)
	go func() {
		var tmp frame
		for {
			if err := conn.ReadJSON(&tmp); err != nil {
				closed <- err
				return
			}
		}
	}()
	select {
	case err := <-closed:
		if err == nil {
			t.Fatal("expected WS error on retire")
		}
	case <-time.After(time.Second):
		t.Fatal("live WebSocket stayed open after Retire")
	}

	// Upsert tightening (ReadOnly false->true, ExpiresAt in past) must retire live WS without manual store.Retire
	for _, tc := range []struct {
		name   string
		mutate func(*Grant)
	}{
		{"read_only_downgrade", func(g *Grant) { g.ReadOnly = true }},
		{"expiry_tightened", func(g *Grant) { g.ExpiresAt = time.Now().Add(-time.Second).Unix() }},
	} {
		vasya.Status = "active"
		vasya.ReadOnly = false
		vasya.ExpiresAt = 0
		if err := store.Upsert(vasya); err != nil {
			t.Fatal(err)
		}
		c2, _, err := dialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + vasya.Token}})
		if err != nil {
			t.Fatalf("%s WS dial: %v", tc.name, err)
		}
		var snap frame
		if err := c2.ReadJSON(&snap); err != nil {
			c2.Close()
			t.Fatalf("%s WS initial read: %v", tc.name, err)
		}
		g := vasya
		tc.mutate(&g)
		if err := store.Upsert(g); err != nil {
			c2.Close()
			t.Fatal(err)
		}
		done := make(chan error, 1)
		go func() {
			var tmp frame
			for {
				if err := c2.ReadJSON(&tmp); err != nil {
					done <- err
					return
				}
			}
		}()
		select {
		case <-done:
			c2.Close()
		case <-time.After(time.Second):
			c2.Close()
			t.Fatalf("%s: Upsert did not retire live WS without manual Retire", tc.name)
		}
	}

	// Paused, revoked, expired rejected with 401 on GET and POST
	for _, tc := range []struct {
		name   string
		mutate func(*Grant)
	}{
		{"paused", func(g *Grant) { g.Status = "paused"; g.ExpiresAt = 0 }},
		{"revoked", func(g *Grant) { g.Status = "revoked"; g.ExpiresAt = 0 }},
		{"expired", func(g *Grant) { g.Status = "active"; g.ExpiresAt = time.Now().Add(-time.Minute).Unix() }},
	} {
		g := vasya
		tc.mutate(&g)
		if err := store.Upsert(g); err != nil {
			t.Fatal(err)
		}
		for _, method := range []string{"GET", "POST"} {
			r := doReq(method, "/api/sessions", g.Token, nil, "", Launch{Host: "local", Dir: "~", Agent: "claude"})
			r.Body.Close()
			if r.StatusCode != 401 {
				t.Fatalf("%s %s = %d, want 401", tc.name, method, r.StatusCode)
			}
		}
	}
}

func TestWorkerPolicyEnforcement(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")

	tmpRoot := t.TempDir()
	projA := filepath.Join(tmpRoot, "proj-a")
	projASecret := filepath.Join(tmpRoot, "proj-a-secret")
	outside := filepath.Join(tmpRoot, "outside")
	workDir := filepath.Join(home, "work")
	for _, d := range []string{workDir, projA, projASecret, outside} {
		if err := os.MkdirAll(d, 0700); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Symlink(outside, filepath.Join(workDir, "escape")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(filepath.Join("..", "..", filepath.Base(outside)), filepath.Join(workDir, "rel_escape")); err != nil {
		// outside is under tmpRoot while workDir is under home; compute relative target cleanly
		rel, rerr := filepath.Rel(workDir, outside)
		if rerr != nil {
			t.Fatal(rerr)
		}
		if err := os.Symlink(rel, filepath.Join(workDir, "rel_escape")); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Symlink(outside, filepath.Join(projA, "escape")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(filepath.Join(outside, "missing"), filepath.Join(projA, "dangling")); err != nil {
		t.Fatal(err)
	}

	// Deterministic local executables: long-lived probe, fast-exit probe, and input-driven exit probe
	stayScript := filepath.Join(tmpRoot, "stay")
	exitScript := filepath.Join(tmpRoot, "quick")
	waitExitScript := filepath.Join(tmpRoot, "waitexit")
	if err := os.WriteFile(stayScript, []byte("#!/bin/sh\nstty raw -echo\nprintf 'STAY READY\\r\\n'\ncat\n"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(exitScript, []byte("#!/bin/sh\nprintf 'QUICK DONE\\r\\n'\nexit 0\n"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(waitExitScript, []byte("#!/bin/sh\nprintf 'WAIT READY\\r\\n'\nread -r line\nexit 0\n"), 0700); err != nil {
		t.Fatal(err)
	}

	workerHub := newHub(config.Config{
		Presets: []config.Preset{
			{Name: "claude", Command: []string{stayScript}},
			{Name: "codex", Command: []string{exitScript}},
		},
	})
	personalHub := newHub(config.Config{
		Presets: []config.Preset{
			{Name: "claude", Command: []string{stayScript}},
			{Name: "codex", Command: []string{exitScript}},
		},
	})
	petyaHub := newHub(config.Config{
		Presets: []config.Preset{
			{Name: "claude", Command: []string{stayScript}},
			{Name: "codex", Command: []string{exitScript}},
			{Name: "waiter", Command: []string{waitExitScript}},
		},
	})
	roHub := newHub(config.Config{
		Presets: []config.Preset{{Name: "claude", Command: []string{stayScript}}},
	})

	sockDir := t.TempDir()
	startWorkerUnix := func(name string, wh *hub, personal bool) string {
		sockPath := filepath.Join(sockDir, name+".sock")
		ln, err := net.Listen("unix", sockPath)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { ln.Close() })
		ws := &server{h: wh, worker: true, personal: personal, retire: make(chan struct{})}
		srv := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			v := workerViewer(r)
			r = withViewer(r, v)
			ws.handler(true).ServeHTTP(w, r)
		})}
		go srv.Serve(ln)
		t.Cleanup(func() { srv.Close() })
		return sockPath
	}

	personalSock := startWorkerUnix("personal", personalHub, true)
	vasyaSock := startWorkerUnix("vasya", workerHub, false)
	petyaSock := startWorkerUnix("petya", petyaHub, false)
	roSock := startWorkerUnix("viewer_ro", roHub, false)

	store, err := NewGrantStore(filepath.Join(home, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	vasya := Grant{
		ID:            "vasya",
		Token:         "vasya-policy-token-12345",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    false,
		AllowedAgents: []string{"claude"},
		AllowedDirs:   []string{"~/work", projA},
		MaxSessions:   1,
		Socket:        vasyaSock,
	}
	petya := Grant{
		ID:           "petya",
		Token:        "petya-policy-token-12345",
		TokenVersion: 1,
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
		AllowShell:   true,
		Socket:       petyaSock,
	}
	ro := Grant{
		ID:           "viewer_ro",
		Token:        "ro-policy-token-1234567",
		TokenVersion: 1,
		Status:       "active",
		ReadOnly:     true,
		AllowDesktop: true,
		AllowWeb:     true,
		Socket:       roSock,
	}
	for _, g := range []Grant{vasya, petya, ro} {
		if err := store.Upsert(g); err != nil {
			t.Fatal(err)
		}
	}

	gate := &server{
		cfg: settings{
			Domain:      "gate.test",
			DomainEntry: true,
			Path:        "ownersecret12345",
			Key:         "owner-gateway-key-123456",
			Signing:     "gateway-signing-secret-32-chars!!",
		},
		grants:     store,
		ownerProxy: workerProxy(personalSock),
		failures:   map[string]attempt{},
		retire:     make(chan struct{}),
	}
	tlsGate := httptest.NewTLSServer(gate.handler(false))
	defer tlsGate.Close()
	gate.cfg.Domain = strings.TrimPrefix(tlsGate.URL, "https://")
	client := tlsGate.Client()

	call := func(method, path, token string, body any) *http.Response {
		t.Helper()
		var rdr io.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			rdr = bytes.NewReader(b)
		}
		req, _ := http.NewRequest(method, tlsGate.URL+path, rdr)
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		req.Header.Set("Authorization", "Bearer "+token)
		resp, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		return resp
	}

	// 1. AllowedDirs enforcement
	for _, okDir := range []string{"~/work", projA} {
		r := call("GET", "/api/dirs?host=local&path="+url.QueryEscape(okDir), vasya.Token, nil)
		r.Body.Close()
		if r.StatusCode != 200 {
			t.Fatalf("allowed dir %q returned %d", okDir, r.StatusCode)
		}
	}
	for _, badDir := range []string{
		projASecret,
		"~/work/../../etc",
		"~/work/escape",
		"~/work/escape/../pwned",
		"work/escape/../pwned",
		"~/work/rel_escape/../pwned",
		filepath.Join(projA, "escape"),
		filepath.Join(projA, "escape", "sub"),
		filepath.Join(projA, "dangling"),
	} {
		if pathAllowed(home, badDir, vasya.AllowedDirs) {
			t.Fatalf("pathAllowed accepted escape path %q", badDir)
		}
		if pathAllowed(home, badDir, nil) {
			t.Fatalf("pathAllowed (default ~) accepted escape path %q", badDir)
		}
		r := call("GET", "/api/dirs?host=local&path="+url.QueryEscape(badDir), vasya.Token, nil)
		r.Body.Close()
		if r.StatusCode != 403 {
			t.Fatalf("forbidden dir %q GET /api/dirs = %d, want 403", badDir, r.StatusCode)
		}
		r = call("POST", "/api/sessions", vasya.Token, Launch{Host: "local", Dir: badDir, Agent: "claude"})
		r.Body.Close()
		if r.StatusCode != 403 {
			t.Fatalf("forbidden dir %q POST /api/sessions = %d, want 403", badDir, r.StatusCode)
		}
	}
	if _, err := os.Stat(filepath.Join(tmpRoot, "pwned")); !os.IsNotExist(err) {
		t.Fatalf("symlink traversal created directory outside sandbox: %v", err)
	}

	// 2. AllowedAgents & AllowShell enforcement
	r := call("GET", "/api/catalog", vasya.Token, nil)
	var cat struct {
		Agents []struct {
			ID string `json:"id"`
		} `json:"agents"`
		CanInvite bool `json:"canInvite"`
	}
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&cat) != nil {
		t.Fatalf("catalog failed: %d", r.StatusCode)
	}
	r.Body.Close()
	if len(cat.Agents) != 1 || cat.Agents[0].ID != "claude" || cat.CanInvite {
		t.Fatalf("unexpected worker catalog: %+v", cat)
	}

	for _, badLaunch := range []Launch{
		{Host: "local", Dir: projA, Agent: "codex"},
		{Host: "local", Dir: projA, Agent: "shell"},
		{Host: "local", Dir: projA, Agent: "Shell"},
		{Host: "local", Dir: projA, Agent: "shell", Args: []string{stayScript}},
		{Host: "local", Dir: projA, Agent: "claude", Args: []string{stayScript, "--evil"}},
		{Host: "local", Dir: projA, Agent: "claude", Args: []string{"/bin/sh"}},
		{Host: "local", Dir: projA, Agent: "codex", Args: []string{exitScript}},
	} {
		r := call("POST", "/api/sessions", vasya.Token, badLaunch)
		r.Body.Close()
		if r.StatusCode != 403 {
			t.Fatalf("disallowed launch %+v = %d, want 403", badLaunch, r.StatusCode)
		}
	}

	// Exact command match via Args works, and launching claude creates session #1
	r = call("POST", "/api/sessions", vasya.Token, Launch{Host: "local", Dir: projA, Agent: "claude", Args: []string{stayScript}})
	var vasyaSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&vasyaSess) != nil {
		t.Fatalf("allowed exact Args launch failed: %d", r.StatusCode)
	}
	r.Body.Close()
	defer workerHub.remove(vasyaSess.ID)

	// POST .../shell rejected with 403 when AllowShell: false
	r = call("POST", "/api/sessions/"+vasyaSess.ID+"/shell", vasya.Token, struct{}{})
	r.Body.Close()
	if r.StatusCode != 403 {
		t.Fatalf("POST .../shell = %d, want 403", r.StatusCode)
	}

	// 3. MaxSessions: 1 rejects 2nd active session with 429
	r = call("POST", "/api/sessions", vasya.Token, Launch{Host: "local", Dir: workDir, Agent: "claude"})
	r.Body.Close()
	if r.StatusCode != 429 {
		t.Fatalf("second session with MaxSessions=1 = %d, want 429", r.StatusCode)
	}

	// Owner creates a personal session & shares it; ReadOnly worker can view stream ONLY after sharing, cannot mutate
	r = call("POST", "/api/sessions", gate.cfg.Key, Launch{Host: "local", Dir: "~", Agent: "claude"})
	var ownerSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&ownerSess) != nil {
		t.Fatalf("owner create = %d", r.StatusCode)
	}
	r.Body.Close()
	defer personalHub.remove(ownerSess.ID)

	// Private owner session is invisible to ro and vasya
	for _, tok := range []string{vasya.Token, ro.Token} {
		r = call("GET", "/api/sessions/"+ownerSess.ID+"/stream", tok, nil)
		r.Body.Close()
		if r.StatusCode != 404 {
			t.Fatalf("private owner session visible to worker = %d, want 404", r.StatusCode)
		}
	}

	// Share ownerSess -> ro can view stream (read-only), cannot see vasyaSess, cannot create/input/close/restart/shell
	r = call("POST", "/api/sessions/"+ownerSess.ID+"/visibility", gate.cfg.Key, map[string]bool{"shared": true})
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("owner share = %d", r.StatusCode)
	}
	r = call("GET", "/api/sessions/"+vasyaSess.ID+"/stream", ro.Token, nil)
	r.Body.Close()
	if r.StatusCode != 404 {
		t.Fatalf("ro worker saw vasya private session = %d, want 404", r.StatusCode)
	}
	r = call("POST", "/api/sessions", ro.Token, Launch{Host: "local", Dir: "~", Agent: "claude"})
	r.Body.Close()
	if r.StatusCode != 403 {
		t.Fatalf("read-only create = %d, want 403", r.StatusCode)
	}
	for _, op := range []string{"input", "close", "restart", "shell"} {
		r = call("POST", "/api/sessions/"+ownerSess.ID+"/"+op, ro.Token, map[string]string{})
		r.Body.Close()
		if r.StatusCode != 403 && r.StatusCode != 404 {
			t.Fatalf("read-only %s = %d, want 403/404", op, r.StatusCode)
		}
	}
	dialer := websocket.Dialer{TLSClientConfig: client.Transport.(*http.Transport).TLSClientConfig}
	roConn, _, err := dialer.Dial("wss"+strings.TrimPrefix(tlsGate.URL, "https")+"/api/sessions/"+ownerSess.ID+"/stream?v=2", http.Header{"Authorization": {"Bearer " + ro.Token}})
	if err != nil {
		t.Fatalf("read-only WS dial failed: %v", err)
	}
	var roFrame frame
	if err := roConn.ReadJSON(&roFrame); err != nil {
		t.Fatalf("read-only WS read failed: %v", err)
	}
	// Sending input on read-only WS must close connection without writing to PTY
	_ = roConn.WriteJSON(input{Type: "raw", Text: "forbidden"})
	_ = roConn.SetReadDeadline(time.Now().Add(time.Second))
	for {
		if err := roConn.ReadJSON(&roFrame); err != nil {
			break
		}
	}
	roConn.Close()

	// Unshare ownerSess so owner visibility count stays clean
	r = call("POST", "/api/sessions/"+ownerSess.ID+"/visibility", gate.cfg.Key, map[string]bool{"shared": false})
	r.Body.Close()

	// 5. OwnerVisibility & worker-to-worker isolation + AllowShell=false no-fallback-shell + proxy WS retire
	r = call("POST", "/api/sessions", petya.Token, Launch{Host: "local", Dir: "~", Agent: "claude"})
	var petyaSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&petyaSess) != nil {
		t.Fatalf("petya create = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(petyaSess.ID)

	// Owner can also launch a custom Args session (and ?worker=vasya)
	customSub := filepath.Join(tmpRoot, "owner-custom-dir")
	r = call("POST", "/api/sessions", gate.cfg.Key, Launch{Host: "local", Dir: customSub, Agent: "Custom Exit", Args: []string{exitScript}, CreateDir: true})
	if r.StatusCode != 200 {
		t.Fatalf("owner custom Args launch = %d", r.StatusCode)
	}
	var customSess Info
	_ = json.NewDecoder(r.Body).Decode(&customSess)
	r.Body.Close()
	defer personalHub.remove(customSess.ID)
	// Wait for quick exitScript to complete (which also confirms CreateDir ran before exec)
	deadline := time.Now().Add(3 * time.Second)
	for personalHub.get(customSess.ID) != nil && time.Now().Before(deadline) {
		time.Sleep(15 * time.Millisecond)
	}
	if personalHub.get(customSess.ID) != nil {
		t.Fatal("owner custom Args session did not exit after command finished")
	}
	if _, err := os.Stat(customSub); err != nil {
		t.Fatalf("CreateDir did not create directory: %v", err)
	}

	// Owner can launch inside vasya's sandbox via ?worker=vasya
	r = call("POST", "/api/sessions?worker=vasya", gate.cfg.Key, Launch{Host: "local", Dir: workDir, Agent: "claude"})
	var ownerForVasya Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&ownerForVasya) != nil {
		t.Fatalf("owner ?worker=vasya launch = %d", r.StatusCode)
	}
	r.Body.Close()
	defer workerHub.remove(ownerForVasya.ID)

	r = call("GET", "/api/sessions", gate.cfg.Key, nil)
	var all []Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&all) != nil {
		t.Fatalf("owner list = %d", r.StatusCode)
	}
	r.Body.Close()
	if len(all) != 4 {
		t.Fatalf("owner expected 4 sessions, got %d: %+v", len(all), all)
	}
	byID := map[string]Info{}
	for _, item := range all {
		byID[item.ID] = item
		if item.ReadOnly {
			t.Fatalf("owner session %s marked read_only", item.ID)
		}
	}
	if byID[ownerSess.ID].Worker != "" || byID[vasyaSess.ID].Worker != "vasya" || byID[ownerForVasya.ID].Worker != "vasya" || byID[petyaSess.ID].Worker != "petya" {
		t.Fatalf("unexpected Worker tags: %+v", byID)
	}

	// Owner can control vasya's session
	r = call("POST", "/api/sessions/"+vasyaSess.ID+"/input", gate.cfg.Key, input{Type: "raw", Text: "ok"})
	r.Body.Close()
	if r.StatusCode != 204 {
		t.Fatalf("owner input on vasya session = %d, want 204", r.StatusCode)
	}

	// Vasya sees his own + owner-launched-in-vasya-sandbox sessions, never owner personal or petya sessions
	r = call("GET", "/api/sessions", vasya.Token, nil)
	var vasyaList []Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&vasyaList) != nil {
		t.Fatalf("vasya list = %d", r.StatusCode)
	}
	r.Body.Close()
	if len(vasyaList) != 2 {
		t.Fatalf("vasya expected 2 sessions, got %+v", vasyaList)
	}
	for _, item := range vasyaList {
		if item.ID != vasyaSess.ID && item.ID != ownerForVasya.ID {
			t.Fatalf("vasya visibility leak: %+v", vasyaList)
		}
	}
	for _, hiddenID := range []string{ownerSess.ID, petyaSess.ID} {
		r = call("GET", "/api/sessions/"+hiddenID+"/stream", vasya.Token, nil)
		r.Body.Close()
		if r.StatusCode != 404 {
			t.Fatalf("vasya accessing %s = %d, want 404", hiddenID, r.StatusCode)
		}
	}

	// Proxied WS over gateway disconnects immediately when Retire fires for petya
	pConn, _, err := dialer.Dial("wss"+strings.TrimPrefix(tlsGate.URL, "https")+"/api/sessions/"+petyaSess.ID+"/stream?v=2&client=desktop", http.Header{"Authorization": {"Bearer " + petya.Token}})
	if err != nil {
		t.Fatalf("petya WS dial failed: %v", err)
	}
	defer pConn.Close()
	var pf frame
	if err := pConn.ReadJSON(&pf); err != nil || !pf.Snapshot {
		t.Fatalf("petya expected snapshot frame, got %+v err=%v", pf, err)
	}
	petya.Status = "paused"
	if err := store.Upsert(petya); err != nil {
		t.Fatal(err)
	}
	store.Retire("petya")
	pClosed := make(chan error, 1)
	go func() {
		var tmp frame
		for {
			if err := pConn.ReadJSON(&tmp); err != nil {
				pClosed <- err
				return
			}
		}
	}()
	select {
	case <-pClosed:
	case <-time.After(time.Second):
		t.Fatal("proxied WS stayed open after Retire")
	}

	// Worker with AllowShell=false running a fast-exit agent exits PTY instead of falling back to shell
	noShellGrant := Grant{
		ID:            "noshell_w",
		Token:         "noshell-worker-token-1234",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    false,
		AllowedAgents: []string{"codex"},
		Socket:        petyaSock,
	}
	if err := store.Upsert(noShellGrant); err != nil {
		t.Fatal(err)
	}
	r = call("POST", "/api/sessions", noShellGrant.Token, Launch{Host: "local", Dir: "~", Agent: "codex"})
	var noShellSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&noShellSess) != nil {
		t.Fatalf("noshell_w launch codex = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(noShellSess.ID)
	deadline = time.Now().Add(3 * time.Second)
	for petyaHub.get(noShellSess.ID) != nil && time.Now().Before(deadline) {
		time.Sleep(15 * time.Millisecond)
	}
	if petyaHub.get(noShellSess.ID) != nil {
		t.Fatal("worker with AllowShell=false fell back to shell instead of exiting")
	}

	// Worker with AllowShell=true and empty AllowedAgents=[] can launch shell, cannot launch claude
	shellOnlyGrant := Grant{
		ID:            "shell_only",
		Token:         "shell-only-worker-token-1",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    true,
		AllowedAgents: []string{},
		Socket:        petyaSock,
	}
	if err := store.Upsert(shellOnlyGrant); err != nil {
		t.Fatal(err)
	}
	r = call("GET", "/api/catalog", shellOnlyGrant.Token, nil)
	var shellCat struct {
		Agents []struct {
			ID string `json:"id"`
		} `json:"agents"`
	}
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&shellCat) != nil {
		t.Fatalf("shellOnly catalog failed: %d", r.StatusCode)
	}
	r.Body.Close()
	if len(shellCat.Agents) != 1 || shellCat.Agents[0].ID != "shell" {
		t.Fatalf("shellOnly catalog agents = %+v, want [{ID:shell}]", shellCat.Agents)
	}
	r = call("POST", "/api/sessions", shellOnlyGrant.Token, Launch{Host: "local", Dir: "~", Agent: "claude"})
	r.Body.Close()
	if r.StatusCode != 403 {
		t.Fatalf("shellOnly launching claude = %d, want 403", r.StatusCode)
	}
	r = call("POST", "/api/sessions", shellOnlyGrant.Token, Launch{Host: "local", Dir: "~", Agent: "Shell"})
	var shellSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&shellSess) != nil {
		t.Fatalf("shellOnly launching shell = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(shellSess.ID)

	// Important 2: restart updates noShell from current grant AllowShell=false
	restartGrant := Grant{
		ID:            "restart_w",
		Token:         "restart-worker-token-1234",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    true,
		AllowedAgents: []string{"waiter"},
		Socket:        petyaSock,
	}
	if err := store.Upsert(restartGrant); err != nil {
		t.Fatal(err)
	}
	r = call("POST", "/api/sessions", restartGrant.Token, Launch{Host: "local", Dir: "~", Agent: "waiter"})
	var waitSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&waitSess) != nil {
		t.Fatalf("restart_w launch waiter = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(waitSess.ID)
	waitReady := func(s *session) {
		t.Helper()
		dl := time.Now().Add(3 * time.Second)
		for time.Now().Before(dl) {
			s.mu.Lock()
			ready := strings.Contains(s.vt.Render(), "WAIT READY")
			s.mu.Unlock()
			if ready {
				return
			}
			time.Sleep(15 * time.Millisecond)
		}
		t.Fatal("waiter script did not print WAIT READY")
	}
	waitReady(petyaHub.get(waitSess.ID))
	restartGrant.AllowShell = false
	if err := store.Upsert(restartGrant); err != nil {
		t.Fatal(err)
	}
	r = call("POST", "/api/sessions/"+waitSess.ID+"/restart", restartGrant.Token, struct{}{})
	r.Body.Close()
	if r.StatusCode != 200 {
		t.Fatalf("restart after AllowShell=false = %d", r.StatusCode)
	}
	waitReady(petyaHub.get(waitSess.ID))
	r = call("POST", "/api/sessions/"+waitSess.ID+"/input", restartGrant.Token, input{Type: "raw", Text: "go\r"})
	r.Body.Close()
	if r.StatusCode != 204 {
		t.Fatalf("input to restarted session = %d", r.StatusCode)
	}
	deadline = time.Now().Add(3 * time.Second)
	for petyaHub.get(waitSess.ID) != nil && time.Now().Before(deadline) {
		time.Sleep(15 * time.Millisecond)
	}
	if petyaHub.get(waitSess.ID) != nil {
		t.Fatal("restarted session kept stale noShell=false and fell back to shell")
	}

	// Important 1: owner ?worker=shared_a on shared s.proxy does not leak to shared_b and keeps Worker="shared_a"
	sharedHub := newHub(config.Config{Presets: []config.Preset{{Name: "claude", Command: []string{stayScript}}}})
	sharedSock := startWorkerUnix("shared", sharedHub, false)
	sharedStore, err := NewGrantStore(filepath.Join(home, "shared-grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	sharedA := Grant{ID: "shared_a", Token: "shared-a-token-12345678", TokenVersion: 1, Status: "active", AllowDesktop: true, AllowWeb: true}
	sharedB := Grant{ID: "shared_b", Token: "shared-b-token-12345678", TokenVersion: 1, Status: "active", AllowDesktop: true, AllowWeb: true}
	for _, g := range []Grant{sharedA, sharedB} {
		if err := sharedStore.Upsert(g); err != nil {
			t.Fatal(err)
		}
	}
	sharedGate := &server{
		cfg:        gate.cfg,
		grants:     sharedStore,
		proxy:      workerProxy(sharedSock),
		ownerProxy: workerProxy(personalSock),
		failures:   map[string]attempt{},
		retire:     make(chan struct{}),
	}
	tlsSharedGate := httptest.NewTLSServer(sharedGate.handler(false))
	defer tlsSharedGate.Close()
	sharedGate.cfg.Domain = strings.TrimPrefix(tlsSharedGate.URL, "https://")
	sharedClient := tlsSharedGate.Client()
	callShared := func(method, path, token string, body any) *http.Response {
		t.Helper()
		var rdr io.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			rdr = bytes.NewReader(b)
		}
		req, _ := http.NewRequest(method, tlsSharedGate.URL+path, rdr)
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		req.Header.Set("Authorization", "Bearer "+token)
		resp, err := sharedClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		return resp
	}
	r = callShared("POST", "/api/sessions?worker=shared_a", sharedGate.cfg.Key, Launch{Host: "local", Dir: "~", Agent: "claude"})
	var sharedASess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&sharedASess) != nil {
		t.Fatalf("owner ?worker=shared_a = %d", r.StatusCode)
	}
	r.Body.Close()
	defer sharedHub.remove(sharedASess.ID)

	r = callShared("GET", "/api/sessions", sharedA.Token, nil)
	var listA []Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&listA) != nil || len(listA) != 1 || listA[0].ID != sharedASess.ID || listA[0].ReadOnly {
		t.Fatalf("shared_a sessions = %d %+v", r.StatusCode, listA)
	}
	r.Body.Close()

	r = callShared("GET", "/api/sessions", sharedB.Token, nil)
	var listB []Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&listB) != nil || len(listB) != 0 {
		t.Fatalf("shared_b visibility leak on shared socket: %d %+v", r.StatusCode, listB)
	}
	r.Body.Close()
	for _, m := range []struct{ method, suffix string }{{"GET", "/stream"}, {"POST", "/input"}} {
		r = callShared(m.method, "/api/sessions/"+sharedASess.ID+m.suffix, sharedB.Token, map[string]string{})
		r.Body.Close()
		if r.StatusCode != 404 {
			t.Fatalf("shared_b %s %s = %d, want 404", m.method, m.suffix, r.StatusCode)
		}
	}

	r = callShared("GET", "/api/sessions", sharedGate.cfg.Key, nil)
	var ownerSharedAll []Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&ownerSharedAll) != nil {
		t.Fatalf("owner list on shared gate = %d", r.StatusCode)
	}
	r.Body.Close()
	foundA := false
	for _, item := range ownerSharedAll {
		if item.ID == sharedASess.ID {
			foundA = true
			if item.Worker != "shared_a" {
				t.Fatalf("owner ?worker=shared_a tagged Worker=%q, want shared_a", item.Worker)
			}
		}
	}
	if !foundA {
		t.Fatal("owner missing shared_a session")
	}

	// Owner ?worker=noshell_w applies AllowShell=false and strictDir=true so fast-exit agent does not drop into finish_shell
	r = call("POST", "/api/sessions?worker=noshell_w", gate.cfg.Key, Launch{Host: "local", Dir: "~", Agent: "codex"})
	var ownerNoShell Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&ownerNoShell) != nil {
		t.Fatalf("owner ?worker=noshell_w launch = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(ownerNoShell.ID)
	deadline = time.Now().Add(3 * time.Second)
	for petyaHub.get(ownerNoShell.ID) != nil && time.Now().Before(deadline) {
		time.Sleep(15 * time.Millisecond)
	}
	if petyaHub.get(ownerNoShell.ID) != nil {
		t.Fatal("owner ?worker=noshell_w session fell back to finish_shell")
	}

	// Restart / shell re-check AllowedDirs when grant AllowedDirs is narrowed
	narrowGrant := Grant{
		ID:            "narrow_w",
		Token:         "narrow-worker-token-1234",
		TokenVersion:  1,
		Status:        "active",
		AllowDesktop:  true,
		AllowWeb:      true,
		AllowShell:    true,
		AllowedAgents: []string{"waiter"},
		AllowedDirs:   []string{projA, workDir},
		Socket:        petyaSock,
	}
	if err := store.Upsert(narrowGrant); err != nil {
		t.Fatal(err)
	}
	r = call("POST", "/api/sessions", narrowGrant.Token, Launch{Host: "local", Dir: projA, Agent: "waiter"})
	var narrowSess Info
	if r.StatusCode != 200 || json.NewDecoder(r.Body).Decode(&narrowSess) != nil {
		t.Fatalf("narrow_w launch waiter = %d", r.StatusCode)
	}
	r.Body.Close()
	defer petyaHub.remove(narrowSess.ID)

	narrowGrant.AllowedDirs = []string{workDir}
	if err := store.Upsert(narrowGrant); err != nil {
		t.Fatal(err)
	}
	for _, op := range []string{"restart", "shell"} {
		r = call("POST", "/api/sessions/"+narrowSess.ID+"/"+op, narrowGrant.Token, struct{}{})
		r.Body.Close()
		if r.StatusCode != 403 {
			t.Fatalf("narrowed AllowedDirs POST .../%s = %d, want 403", op, r.StatusCode)
		}
	}
}

func TestResolveWalkBranchingDoS(t *testing.T) {
	dir := t.TempDir()
	if err := os.MkdirAll(filepath.Join(dir, "s0"), 0700); err != nil {
		t.Fatal(err)
	}
	for i := 1; i <= 20; i++ {
		prev := fmt.Sprintf("s%d", i-1)
		target := prev + "/../" + prev
		if err := os.Symlink(target, filepath.Join(dir, fmt.Sprintf("s%d", i))); err != nil {
			t.Fatal(err)
		}
	}
	start := time.Now()
	if _, ok := resolveWalk(filepath.Join(dir, "s20"), 0, nil); ok {
		t.Fatal("expected branching symlink traversal to hit step limit and return false")
	}
	if elapsed := time.Since(start); elapsed > 500*time.Millisecond {
		t.Fatalf("resolveWalk took too long on branching symlinks: %v", elapsed)
	}
}

func TestStreamFutureExpiryClosesWS(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")

	probe := filepath.Join(home, "probe")
	if err := os.WriteFile(probe, []byte("#!/bin/sh\nstty raw -echo\nprintf 'READY\\r\\n'\ncat\n"), 0700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "claude", Command: []string{probe}}}})
	store, err := NewGrantStore(filepath.Join(home, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	gr := Grant{
		ID:           "timed",
		Token:        "timed-worker-token-123456",
		TokenVersion: 1,
		Status:       "active",
		AllowDesktop: true,
		AllowWeb:     true,
		ExpiresAt:    time.Now().Unix() + 2,
	}
	if err := store.Upsert(gr); err != nil {
		t.Fatal(err)
	}
	s := &server{
		cfg: settings{
			Domain:  "example.test",
			Path:    "ownerpath123456",
			Key:     "owner-secret-key-123456",
			Signing: "signing-secret-at-least-32-chars!!",
		},
		h:        h,
		grants:   store,
		failures: map[string]attempt{},
		retire:   make(chan struct{}),
	}
	tlsSrv := httptest.NewTLSServer(s.handler(false))
	defer tlsSrv.Close()
	s.cfg.Domain = strings.TrimPrefix(tlsSrv.URL, "https://")
	client := tlsSrv.Client()

	req, _ := http.NewRequest(http.MethodPost, tlsSrv.URL+"/api/sessions", strings.NewReader(`{"host":"local","dir":"~","agent":"claude"}`))
	req.Header.Set("Authorization", "Bearer "+gr.Token)
	req.Header.Set("Content-Type", "application/json")
	res, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	var sess Info
	if res.StatusCode != 200 || json.NewDecoder(res.Body).Decode(&sess) != nil {
		t.Fatalf("create timed session = %d", res.StatusCode)
	}
	res.Body.Close()
	defer h.remove(sess.ID)

	dialer := websocket.Dialer{TLSClientConfig: client.Transport.(*http.Transport).TLSClientConfig}
	wsURL := "wss" + strings.TrimPrefix(tlsSrv.URL, "https") + "/api/sessions/" + sess.ID + "/stream?v=2&client=desktop"
	conn, _, err := dialer.Dial(wsURL, http.Header{"Authorization": {"Bearer " + gr.Token}})
	if err != nil {
		t.Fatalf("dial timed WS: %v", err)
	}
	defer conn.Close()
	var snap frame
	if err := conn.ReadJSON(&snap); err != nil || !snap.Snapshot {
		t.Fatalf("expected snapshot frame, got %+v err=%v", snap, err)
	}

	closed := make(chan error, 1)
	go func() {
		var tmp frame
		for {
			if err := conn.ReadJSON(&tmp); err != nil {
				closed <- err
				return
			}
		}
	}()
	select {
	case <-closed:
	case <-time.After(3500 * time.Millisecond):
		t.Fatal("live terminal WebSocket stayed open after ExpiresAt")
	}
}

func TestPrivateServerHidesTeamRouteWhenNoTeamAccess(t *testing.T) {
	dir := t.TempDir()
	store, err := NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	cfg := settings{
		Domain:      "example.test",
		DomainEntry: true,
		Path:        "ownerpath123456",
		Key:         "owner-secret-key-123456",
		Signing:     "signing-secret-at-least-32-chars!!",
	}
	s := &server{
		cfg:      cfg,
		h:        newHub(config.Config{}),
		grants:   store,
		failures: map[string]attempt{},
		retire:   make(chan struct{}),
	}
	call := func(method, path string, cookie *http.Cookie, body string) *httptest.ResponseRecorder {
		var rdr io.Reader
		if body != "" {
			rdr = strings.NewReader(body)
		}
		req := httptest.NewRequest(method, "https://"+cfg.Domain+path, rdr)
		req.Header.Set("Origin", "https://"+cfg.Domain)
		if body != "" {
			req.Header.Set("Content-Type", "application/json")
		}
		if cookie != nil {
			req.AddCookie(cookie)
		}
		w := httptest.NewRecorder()
		s.handler(false).ServeHTTP(w, req)
		return w
	}

	// With TeamKey == "" and 0 grants, /team/ must return 404
	for _, tc := range []struct {
		method, path, body string
	}{
		{http.MethodGet, "/team/", ""},
		{http.MethodGet, "/team/?key=anything", ""},
		{http.MethodPost, "/team/login", `{"key":"anything"}`},
	} {
		if w := call(tc.method, tc.path, nil, tc.body); w.Code != http.StatusNotFound {
			t.Fatalf("%s %s with no team access = %d, want 404", tc.method, tc.path, w.Code)
		}
	}

	// Owner logs in and gets stable cookie
	login := call(http.MethodPost, "/"+cfg.Path+"/login", nil, `{"key":"`+cfg.Key+`"}`)
	if login.Code != http.StatusNoContent || len(login.Result().Cookies()) == 0 {
		t.Fatalf("owner login failed: %d", login.Code)
	}
	ownerCookie := login.Result().Cookies()[0]

	// Adding a grant enables /team/, while owner's existing cookie stays valid
	if err := store.Upsert(Grant{ID: "vasya", Token: "vasya-tok-1234567890", Status: "active", AllowWeb: true}); err != nil {
		t.Fatal(err)
	}
	if w := call(http.MethodGet, "/team/", nil, ""); w.Code != http.StatusOK {
		t.Fatalf("GET /team/ with grant present = %d, want 200", w.Code)
	}
	if w := call(http.MethodGet, "/"+cfg.Path+"/api/sessions", ownerCookie, ""); w.Code != http.StatusOK {
		t.Fatalf("owner existing cookie after adding grant = %d, want 200", w.Code)
	}

	// Deleting the grant hides /team/ again, while owner's existing cookie stays valid
	if _, _, err := store.Delete("vasya"); err != nil {
		t.Fatal(err)
	}
	if w := call(http.MethodGet, "/team/", nil, ""); w.Code != http.StatusNotFound {
		t.Fatalf("GET /team/ after deleting last grant = %d, want 404", w.Code)
	}
	if w := call(http.MethodGet, "/"+cfg.Path+"/api/sessions", ownerCookie, ""); w.Code != http.StatusOK {
		t.Fatalf("owner existing cookie after deleting grant = %d, want 200", w.Code)
	}
}

func TestOwnerSingleServerWorkerLaunchEnforcesNoShell(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")

	exitScript := filepath.Join(home, "quick")
	if err := os.WriteFile(exitScript, []byte("#!/bin/sh\nexit 0\n"), 0700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "codex", Command: []string{exitScript}}}})
	store, err := NewGrantStore(filepath.Join(home, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Upsert(Grant{
		ID:         "noshell",
		Token:      "noshell-single-token-123",
		Status:     "active",
		AllowShell: false,
	}); err != nil {
		t.Fatal(err)
	}
	s := &server{
		cfg: settings{
			Domain:  "example.test",
			Path:    "ownerpath123456",
			Key:     "owner-secret-key-123456",
			Signing: "signing-secret-at-least-32-chars!!",
		},
		h:        h,
		grants:   store,
		failures: map[string]attempt{},
		retire:   make(chan struct{}),
	}
	req := httptest.NewRequest(http.MethodPost, "https://"+s.cfg.Domain+"/api/sessions?worker=noshell", strings.NewReader(`{"host":"local","dir":"~","agent":"codex"}`))
	req.Header.Set("Authorization", "Bearer "+s.cfg.Key)
	req.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	s.handler(false).ServeHTTP(w, req)
	var sess Info
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &sess) != nil {
		t.Fatalf("POST ?worker=noshell = %d body=%s", w.Code, w.Body.String())
	}
	if obj := h.get(sess.ID); obj != nil {
		if !obj.noShell || !obj.strictDir {
			t.Fatalf("expected noShell=true and strictDir=true, got noShell=%v strictDir=%v", obj.noShell, obj.strictDir)
		}
	}
	deadline := time.Now().Add(3 * time.Second)
	for h.get(sess.ID) != nil && time.Now().Before(deadline) {
		time.Sleep(15 * time.Millisecond)
	}
	if h.get(sess.ID) != nil {
		h.remove(sess.ID)
		t.Fatal("owner ?worker=noshell fell back to finish_shell")
	}
}
