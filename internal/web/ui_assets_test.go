//go:build !windows

package web

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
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
	for _, assetName := range []string{"access.js", "app.js", "ui.js", "panel.js", "files.js", "onboard.js"} {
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
		"ui.js",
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
	for _, name := range []string{"app.js", "access.js", "ui.js", "panel.js", "files.js", "onboard.js"} {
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

func TestWebAppleDesignAccessibilityGuard(t *testing.T) {
	cssBytes, err := assets.ReadFile("style.css")
	if err != nil {
		t.Fatalf("read style.css: %v", err)
	}
	css := string(cssBytes)

	// Zero hardcoded px font-size declarations; Dynamic Type requires rem scaling.
	rePxFont := regexp.MustCompile(`font-size\s*:\s*[0-9.]+px`)
	if loc := rePxFont.FindString(css); loc != "" {
		t.Fatalf("style.css has hardcoded px font-size %q (must use rem)", loc)
	}

	// Minimum 0.6875rem (11pt iOS floor at 16px root) across all font-size declarations.
	reRemFont := regexp.MustCompile(`font-size\s*:\s*([0-9.]+)rem`)
	matches := reRemFont.FindAllStringSubmatch(css, -1)
	if len(matches) == 0 {
		t.Fatal("style.css has no rem font-size declarations")
	}
	for _, m := range matches {
		val, err := strconv.ParseFloat(m[1], 64)
		if err != nil {
			t.Fatalf("parse rem value %q: %v", m[1], err)
		}
		if val < 0.6875-1e-6 {
			t.Fatalf("style.css font-size %srem is below 0.6875rem (11pt iOS minimum)", m[1])
		}
	}

	// Light mode segmented controls, touch pad, and composer must use semantic tokens, not hardcoded dark fills.
	for _, token := range []string{"--segment-fg:", "--pad-bg:", "--compose-bg:", "--wait-pill-fg:", "--red-fill:"} {
		if !strings.Contains(css, token) {
			t.Fatalf("style.css missing semantic contrast token %s", token)
		}
	}
	if strings.Contains(css, "0.01ms !important") {
		t.Fatal("style.css prefers-reduced-motion must use gentle opacity cross-fades, not 0.01ms !important")
	}
	// Red text on dark elevated/glass surfaces must use --red-sheet (>= 4.5:1), never raw --red (#FF453A).
	reLowContrastRedText := regexp.MustCompile(`(?m)(?:^|[{;\s])color\s*:\s*var\(--red\)`)
	if loc := reLowContrastRedText.FindString(css); loc != "" {
		t.Fatalf("style.css uses low-contrast text color %q (use var(--red-sheet) for WCAG AA)", strings.TrimSpace(loc))
	}

	// HTML must expose VoiceOver-accessible sheet grabber, nested sheet Back button, and aria-current="page" on mobile tabs.
	htmlBytes, err := assets.ReadFile("index.html")
	if err != nil {
		t.Fatalf("read index.html: %v", err)
	}
	html := string(htmlBytes)
	for _, needle := range []string{`id="sheet-grabber"`, `id="sheet-back"`, `id="tab-chats" type="button" class="m-tab" aria-current="page"`} {
		if !strings.Contains(html, needle) {
			t.Fatalf("index.html missing %q", needle)
		}
	}

	// Session/sidebar rows must use real sibling <button> elements, never <span role="button"> inside a button.
	appBytes, err := assets.ReadFile("app.js")
	if err != nil {
		t.Fatalf("read app.js: %v", err)
	}
	if strings.Contains(string(appBytes), `setAttribute('role', 'button')`) {
		t.Fatal("app.js must not use <span role=\"button\"> nested inside row buttons")
	}
}

func TestWebAssetsGzipAndETag(t *testing.T) {
	cfg := settings{
		Domain:  "example.test",
		Path:    "panel",
		Key:     "owner-secret-key-12345",
		Signing: "signing-secret-for-gzip-test",
	}
	s := &server{
		cfg:      cfg,
		h:        newHub(config.Config{}),
		failures: map[string]attempt{},
	}
	handler := s.handler(false)

	loginBody, _ := json.Marshal(map[string]string{"key": cfg.Key})
	lreq := httptest.NewRequest(http.MethodPost, "https://"+cfg.Domain+"/"+cfg.Path+"/login", bytes.NewReader(loginBody))
	lreq.Header.Set("Origin", "https://"+cfg.Domain)
	lreq.Header.Set("Content-Type", "application/json")
	lw := httptest.NewRecorder()
	handler.ServeHTTP(lw, lreq)
	cookie := lw.Result().Cookies()[0]

	// Protected large JS bundle: gzipped + ETag + private, no-cache.
	req := httptest.NewRequest(http.MethodGet, "https://"+cfg.Domain+"/"+cfg.Path+"/vendor/xterm.js", nil)
	req.Header.Set("Accept-Encoding", "gzip, deflate")
	req.AddCookie(cookie)
	w := httptest.NewRecorder()
	handler.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("GET xterm.js = %d, want 200", w.Code)
	}
	if w.Header().Get("Content-Encoding") != "gzip" {
		t.Fatalf("Content-Encoding = %q, want gzip", w.Header().Get("Content-Encoding"))
	}
	if w.Header().Get("Cache-Control") != "private, no-cache" {
		t.Fatalf("Cache-Control = %q, want private, no-cache", w.Header().Get("Cache-Control"))
	}
	etag := w.Header().Get("ETag")
	if etag == "" {
		t.Fatal("missing ETag header on xterm.js")
	}
	raw, err := assets.ReadFile("vendor/xterm.js")
	if err != nil {
		t.Fatal(err)
	}
	if w.Body.Len() >= len(raw)/2 {
		t.Fatalf("gzipped xterm.js = %d bytes, expected < 50%% of raw %d", w.Body.Len(), len(raw))
	}
	gr, err := gzip.NewReader(bytes.NewReader(w.Body.Bytes()))
	if err != nil {
		t.Fatalf("gzip.NewReader: %v", err)
	}
	decoded, err := io.ReadAll(gr)
	if err != nil || !bytes.Equal(decoded, raw) {
		t.Fatalf("decoded gzip payload mismatch (err=%v, len=%d vs %d)", err, len(decoded), len(raw))
	}

	// Matching If-None-Match returns 304 Not Modified with empty body.
	req304 := httptest.NewRequest(http.MethodGet, "https://"+cfg.Domain+"/"+cfg.Path+"/vendor/xterm.js", nil)
	req304.Header.Set("If-None-Match", etag)
	req304.AddCookie(cookie)
	w304 := httptest.NewRecorder()
	handler.ServeHTTP(w304, req304)
	if w304.Code != http.StatusNotModified || w304.Body.Len() != 0 {
		t.Fatalf("304 check got status=%d len=%d", w304.Code, w304.Body.Len())
	}

	// Unauthenticated request with valid ETag must still return 404, never 304.
	reqUnauth := httptest.NewRequest(http.MethodGet, "https://"+cfg.Domain+"/"+cfg.Path+"/vendor/xterm.js", nil)
	reqUnauth.Header.Set("If-None-Match", etag)
	wUnauth := httptest.NewRecorder()
	handler.ServeHTTP(wUnauth, reqUnauth)
	if wUnauth.Code != http.StatusNotFound {
		t.Fatalf("unauthenticated ETag probe got %d, want 404", wUnauth.Code)
	}

	// HTML entrypoints must preserve Cache-Control: no-store even while gzipped.
	reqHtml := httptest.NewRequest(http.MethodGet, "https://"+cfg.Domain+"/"+cfg.Path+"/", nil)
	reqHtml.Header.Set("Accept-Encoding", "gzip")
	reqHtml.AddCookie(cookie)
	wHtml := httptest.NewRecorder()
	handler.ServeHTTP(wHtml, reqHtml)
	if wHtml.Code != http.StatusOK || wHtml.Header().Get("Cache-Control") != "no-store" || wHtml.Header().Get("Content-Encoding") != "gzip" {
		t.Fatalf("index.html headers status=%d cc=%q ce=%q", wHtml.Code, wHtml.Header().Get("Cache-Control"), wHtml.Header().Get("Content-Encoding"))
	}
}
