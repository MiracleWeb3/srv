//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"fmt"
	"image"
	"image/png"
	"io"
	"net/http"
	"net/http/httptest"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

func TestProxyPhoneSession(t *testing.T) {
	// Use a real PTY and TLS reverse proxy; the executable is a deterministic
	// interactive fixture, with no accounts, network, or CLI model charges.
	dir := t.TempDir()
	t.Setenv("SHELL", "/bin/bash")
	probe := filepath.Join(dir, "fixture")
	code := `#!/bin/sh
stty raw -echo
printf '\033[?1049h\033[?2004h'
i=0; while [ "$i" -lt 5100 ]; do printf 'entry%04d\r\n' "$i"; i=$((i+1)); done
printf 'AGENT READY'
cat > capture
`
	if e := os.WriteFile(probe, []byte(code), 0700); e != nil {
		t.Fatal(e)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "Probe", Command: []string{probe}}}})
	cfg := settings{Path: secret(16), Key: secret(20), Signing: secret(32)}
	s := &server{cfg: cfg, h: h, failures: map[string]attempt{}}
	backend := httptest.NewServer(s.handler(false))
	defer backend.Close()
	upstream, _ := url.Parse(backend.URL)
	proxy := httputil.NewSingleHostReverseProxy(upstream)
	gateway := httptest.NewTLSServer(proxy)
	defer gateway.Close()
	s.cfg.Domain = strings.TrimPrefix(gateway.URL, "https://")
	base := gateway.URL + "/" + cfg.Path + "/"
	client := gateway.Client()
	var cookie *http.Cookie
	call := func(method, target string, body []byte, sendCookie bool) *http.Response {
		t.Helper()
		req, _ := http.NewRequest(method, target, bytes.NewReader(body))
		req.Header.Set("Origin", gateway.URL)
		req.Header.Set("Content-Type", "application/json")
		if cookie != nil && sendCookie {
			req.AddCookie(cookie)
		}
		resp, e := client.Do(req)
		if e != nil {
			t.Fatal(e)
		}
		return resp
	}
	status := func(r *http.Response, expected int) {
		t.Helper()
		defer r.Body.Close()
		if r.StatusCode != expected {
			body, _ := io.ReadAll(r.Body)
			t.Fatalf("%s got %d: %s", r.Request.URL.Path, r.StatusCode, body)
		}
	}
	status(call("GET", gateway.URL+"/", nil, false), 404)
	status(call("POST", base+"api/fake", nil, false), 404)
	status(call("GET", base+"api/sessions", nil, false), 401)
	key, _ := json.Marshal(map[string]string{"key": cfg.Key})
	for i := 1; i <= 5; i++ {
		r := call("POST", base+"login", []byte(`{"key":"wrong"}`), false)
		if i == 5 {
			status(r, 429)
		} else {
			status(r, 401)
		}
	}
	status(call("POST", base+"login", key, false), 429)
	s.mu.Lock()
	for ip, a := range s.failures {
		a.until = time.Now().Add(-time.Minute)
		s.failures[ip] = a
	}
	s.mu.Unlock()
	r := call("POST", base+"login", key, false)
	cookies := r.Cookies()
	status(r, 204)
	if len(cookies) != 1 {
		t.Fatal("missing cookie")
	}
	cookie = cookies[0]
	if !cookie.Secure || !cookie.HttpOnly || cookie.SameSite != http.SameSiteLaxMode || cookie.Path != "/"+cfg.Path+"/" {
		t.Fatal("cookie scope")
	}
	for _, path := range []string{"", "manifest.json", "vendor/xterm.js", "icon-192.png"} {
		status(call("GET", base+path, nil, true), 200)
	}
	l := Launch{Host: "local", Agent: "Probe", Dir: filepath.Join(dir, "project 'name'"), Rows: 12, Cols: 55}
	launch, _ := json.Marshal(l)
	r = call("POST", base+"api/sessions", launch, true)
	var created Info
	if e := json.NewDecoder(r.Body).Decode(&created); e != nil {
		t.Fatal(e)
	}
	r.Body.Close()
	obj := h.get(created.ID)
	if obj == nil {
		t.Fatal("no session")
	}
	defer h.remove(created.ID)
	pid := obj.cmd.Process.Pid
	wsURL := "wss" + strings.TrimPrefix(base, "https") + "api/sessions/" + created.ID + "/stream"
	d := websocket.Dialer{TLSClientConfig: client.Transport.(*http.Transport).TLSClientConfig}
	headers := http.Header{"Origin": {gateway.URL}, "Cookie": {cookie.Name + "=" + cookie.Value}}
	open := func() *websocket.Conn {
		t.Helper()
		conn, _, e := d.Dial(wsURL, headers)
		if e != nil {
			t.Fatal(e)
		}
		conn.SetReadDeadline(time.Now().Add(12 * time.Second))
		return conn
	}
	conn := open()
	for {
		var f frame
		if e := conn.ReadJSON(&f); e != nil {
			t.Fatal(e)
		}
		if strings.Contains(f.Data, "AGENT READY") {
			break
		}
	}
	conn.Close()
	conn = open()
	defer conn.Close()
	var snap frame
	if e := conn.ReadJSON(&snap); e != nil {
		t.Fatal(e)
	}
	if !strings.Contains(snap.Data, "entry0000") || !strings.Contains(snap.Data, "entry5099") || !strings.Contains(snap.Data, "AGENT READY") || h.get(created.ID).cmd.Process.Pid != pid {
		t.Fatal("reconnect lost history, screen or process")
	}
	tail := snap.Data
	for i := 0; i < 5100; i++ {
		var found bool
		_, tail, found = strings.Cut(tail, fmt.Sprintf("entry%04d", i))
		if !found {
			t.Fatalf("missing history line %d", i)
		}
	}
	route := base + "api/sessions/" + created.ID + "/"
	prompt := "first line\nsecond line"
	body, _ := json.Marshal(input{"prompt", prompt})
	start := time.Now()
	status(call("POST", route+"input", body, true), 204)
	if time.Since(start) < 50*time.Millisecond {
		t.Fatal("missing paste delay")
	}
	deadline := time.Now().Add(2 * time.Second)
	for {
		b, _ := os.ReadFile(filepath.Join(l.Dir, "capture"))
		if string(b) == "\x1b[200~"+prompt+"\x1b[201~\r" {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("paste bytes: %q", b)
		}
		time.Sleep(5 * time.Millisecond)
	}
	var im bytes.Buffer
	png.Encode(&im, image.NewRGBA(image.Rect(0, 0, 3, 3)))
	r = call("POST", route+"png", im.Bytes(), true)
	var res map[string]string
	json.NewDecoder(r.Body).Decode(&res)
	r.Body.Close()
	path := res["path"]
	if !imagePath.MatchString(path) {
		t.Fatal("PNG not stored")
	}
	defer os.Remove(path)
	b, e := os.ReadFile(path)
	if e != nil || !bytes.Equal(b, im.Bytes()) {
		t.Fatal("PNG mismatch")
	}
	if st, _ := os.Stat(path); st.Mode().Perm() != 0600 {
		t.Fatal("PNG permissions")
	}
	status(call("POST", route+"png", []byte("not png"), true), 400)
	req, _ := http.NewRequest("POST", route+"close", nil)
	req.AddCookie(cookie)
	req.Header.Set("Origin", "https://elsewhere.invalid")
	r, e = client.Do(req)
	if e != nil {
		t.Fatal(e)
	}
	status(r, 403)
	status(call("POST", route+"close", nil, true), 204)
	if h.get(created.ID) != nil {
		t.Fatal("session not removed")
	}
}
func TestRegisteredCommands(t *testing.T) {
	h := newHub(config.Config{})
	if len(h.agents) != 14 {
		t.Fatal(len(h.agents))
	}
	for _, a := range h.agents {
		cmd, e := h.command(Launch{Host: "local", Dir: "~/space ' test", Agent: a.ID}, nil)
		if e != nil {
			t.Fatal(e)
		}
		if cmd.Args[1] != "-lic" || cmd.Args[len(cmd.Args)-1] != a.Command[0] || len(a.Command) != 1 {
			t.Fatal(a.ID, cmd.Args)
		}
	}
	if _, e := h.command(Launch{Host: "unknown", Dir: "~", Agent: "claude"}, nil); e == nil {
		t.Fatal("unconfigured host")
	}
	if cmd, e := h.command(Launch{Host: "local", Dir: "~", Agent: "claude"}, nil); e != nil {
		t.Fatal(e)
	} else if got, want := strings.Contains(cmd.Args[2], "umask 022"), os.Geteuid() == 0; got != want {
		t.Fatalf("local umask restore = %v, want %v", got, want)
	}
	hRemote := newHub(config.Config{Servers: []config.Server{{Host: "srv2"}}})
	if cmd, e := hRemote.command(Launch{Host: "srv2", Dir: "~", Agent: "claude"}, nil); e != nil {
		t.Fatal(e)
	} else if strings.Contains(cmd.Args[len(cmd.Args)-1], "umask 022") {
		t.Fatal("remote ssh command should not inject local umask override")
	}
	for _, bad := range []string{"0.0.0.0:8787", "[::]:8787", "localhost:8787", "127.0.0.1:0"} {
		if loopback(bad) == nil {
			t.Fatal(bad)
		}
	}
	if loopback("127.0.0.1:8787") != nil {
		t.Fatal("default listen")
	}
	r := httptest.NewRequest("POST", "/", nil)
	r.RemoteAddr = "127.0.0.1:888"
	r.Header.Set("X-Forwarded-For", "192.0.2.1, 192.0.2.2")
	if clientIP(r) != "192.0.2.2" {
		t.Fatal("trusted wrong hop")
	}
	r.RemoteAddr = "192.0.2.3:80"
	if clientIP(r) != "192.0.2.3" {
		t.Fatal("trusted non-proxy")
	}
}

func TestMagicLinkWorkspaces(t *testing.T) {
	proxy := func(label string) *httputil.ReverseProxy {
		backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path != "/api/visible-sessions" {
				missing(w)
				return
			}
			if label == "owner" && r.Header.Get("X-Srv-Role") != "owner" {
				jsonOut(w, []Info{})
				return
			}
			jsonOut(w, []Info{{ID: label}})
		}))
		t.Cleanup(backend.Close)
		u, _ := url.Parse(backend.URL)
		return httputil.NewSingleHostReverseProxy(u)
	}
	s := &server{cfg: settings{Domain: "example.test", DomainEntry: true, Path: "workspacepath", Key: "private-test-key", TeamKey: "shared-test-key", Signing: "test signature"}, failures: map[string]attempt{}, proxy: proxy("team"), ownerProxy: proxy("owner")}
	call := func(path string, c *http.Cookie) *httptest.ResponseRecorder {
		req := httptest.NewRequest("GET", "https://example.test"+path, nil)
		if c != nil {
			req.AddCookie(c)
		}
		w := httptest.NewRecorder()
		s.handler(false).ServeHTTP(w, req)
		return w
	}
	for _, role := range []string{"owner", "team"} {
		key, other := s.cfg.Key, "team"
		if role == "team" {
			key, other = s.cfg.TeamKey, "owner"
		}
		w := call("/?key="+key, nil)
		if w.Code != 303 || w.Header().Get("Location") != s.prefix(role) {
			t.Fatalf("redirect for %s", role)
		}
		cookie := w.Result().Cookies()[0]
		if !cookie.HttpOnly || !cookie.Secure || cookie.MaxAge != 365*86400 || cookie.Path != "/" {
			t.Fatal("cookie attributes")
		}
		w = call(s.prefix(role)+"api/sessions", cookie)
		var rows []Info
		expected := 1
		if role == "owner" {
			expected = 2
		}
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &rows) != nil || len(rows) != expected || rows[0].ID != role {
			t.Fatalf("wrong backend for %s", role)
		}
		if w = call(s.prefix(other)+"api/sessions", cookie); w.Code != 404 {
			t.Fatal("cross-role path")
		}
	}
	for i := 1; i <= 5; i++ {
		want := 401
		if i == 5 {
			want = 429
		}
		if w := call("/?key=wrong", nil); w.Code != want {
			t.Fatal("rate limit", i, w.Code)
		}
	}
	if w := call("/?key="+s.cfg.Key, nil); w.Code != 429 || w.Header().Get("Retry-After") == "" {
		t.Fatal("blocked address")
	}
}
