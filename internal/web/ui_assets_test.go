//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestWebAssetsServedAndProtected(t *testing.T) {
	cfg := settings{
		Domain:  "example.test",
		Path:    "panel",
		Key:     "owner-secret-key-12345",
		TeamKey: "team-secret-key-12345",
		Signing: "signing-secret-for-ui-test",
	}
	s := &server{
		cfg:      cfg,
		h:        newHub(config.Config{}),
		failures: map[string]attempt{},
	}
	handler := s.handler(false)

	call := func(method, route string, body []byte, cookie *http.Cookie) *httptest.ResponseRecorder {
		t.Helper()
		req := httptest.NewRequest(method, "https://"+cfg.Domain+"/"+cfg.Path+"/"+route, bytes.NewReader(body))
		req.Header.Set("Origin", "https://"+cfg.Domain)
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		if cookie != nil {
			req.AddCookie(cookie)
		}
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		return w
	}

	// Unauthenticated requests to protected JS assets must receive 404.
	for _, assetName := range []string{"access.js", "app.js", "panel.js", "files.js", "onboard.js"} {
		w := call(http.MethodGet, assetName, nil, nil)
		if w.Code != http.StatusNotFound {
			t.Fatalf("unauthenticated GET %s = %d, want 404", assetName, w.Code)
		}
	}

	// Login as owner.
	loginBody, _ := json.Marshal(map[string]string{"key": cfg.Key})
	w := call(http.MethodPost, "login", loginBody, nil)
	if w.Code != http.StatusNoContent {
		t.Fatalf("owner login = %d: %s", w.Code, w.Body.String())
	}
	cookies := w.Result().Cookies()
	if len(cookies) == 0 {
		t.Fatal("owner login did not set auth cookie")
	}
	ownerCookie := cookies[0]

	// Authenticated owner gets 200 for access.js.
	w = call(http.MethodGet, "access.js", nil, ownerCookie)
	if w.Code != http.StatusOK {
		t.Fatalf("authenticated GET access.js = %d, want 200", w.Code)
	}
	if !strings.Contains(w.Header().Get("Content-Type"), "javascript") {
		t.Fatalf("access.js Content-Type = %q, want javascript", w.Header().Get("Content-Type"))
	}
	if w.Body.Len() == 0 {
		t.Fatal("access.js body is empty")
	}

	// Authenticated owner gets index.html with desktop sidebar, access view, and preserved mobile containers.
	w = call(http.MethodGet, "", nil, ownerCookie)
	if w.Code != http.StatusOK {
		t.Fatalf("authenticated GET index = %d, want 200", w.Code)
	}
	html := w.Body.String()
	for _, needle := range []string{
		`id="sidebar"`,
		`id="drawer-toggle"`,
		`id="drawer-backdrop"`,
		`id="files-toggle"`,
		`id="sb-palette"`,
		`id="access-view"`,
		`src="access.js"`,
		`id="terminal-view"`,
		`id="session-grid"`,
		`id="composer"`,
		`id="trackpad"`,
		`id="reader"`,
		`id="dialog"`,
	} {
		if !strings.Contains(html, needle) {
			t.Fatalf("index.html missing required markup %q", needle)
		}
	}
}

func TestWebJSNoSyntaxErrors(t *testing.T) {
	node, err := exec.LookPath("node")
	if err != nil {
		t.Skip("node not installed in PATH")
	}
	files := []string{
		"app.js",
		"access.js",
		"panel.js",
		"files.js",
		"onboard.js",
		"controls.js",
		"composer.js",
		"geometry.js",
		"reader.js",
		"outbox.js",
		"viewport.js",
		"login.js",
		"sw.js",
	}
	for _, name := range files {
		p := filepath.Join("assets", name)
		cmd := exec.Command(node, "--check", p)
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("node --check %s failed: %v\n%s", p, err, out)
		}
	}
}

func TestWebAssetsNoUnsafeInnerHTML(t *testing.T) {
	for _, name := range []string{"app.js", "access.js", "panel.js", "files.js", "onboard.js"} {
		b, err := assets.ReadFile(name)
		if err != nil {
			t.Fatalf("read embedded %s: %v", name, err)
		}
		src := string(b)
		for _, forbidden := range []string{"innerHTML", "outerHTML", "insertAdjacentHTML"} {
			if strings.Contains(src, forbidden) {
				t.Fatalf("%s must not use %s", name, forbidden)
			}
		}
	}
}
