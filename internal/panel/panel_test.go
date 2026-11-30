package panel

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestPanelAuthOriginProxyAndTokenIsolation(t *testing.T) {
	// Mock remote node that checks Bearer token and serves catalog + sessions.
	const nodeSecret = "super-secret-node-token-999"
	node := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+nodeSecret {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/api/catalog":
			_ = json.NewEncoder(w).Encode(map[string]any{"role": "owner", "isAdmin": true, "hosts": map[string][]string{"local": {"~"}}})
		case "/api/sessions":
			_ = json.NewEncoder(w).Encode([]map[string]any{{"id": "0123456789abcdef0123456789abcdef", "name": "billing", "agent": "claude", "dir": "/opt/app"}})
		case "/api/admin/grants":
			_ = json.NewEncoder(w).Encode([]map[string]any{{"id": "vasya", "status": "active"}})
		default:
			http.NotFound(w, r)
		}
	}))
	defer node.Close()

	cfgPath := filepath.Join(t.TempDir(), "config.yaml")
	if err := config.UpsertServer(cfgPath, config.Server{
		Host:  "srv1",
		URL:   node.URL,
		Token: nodeSecret,
		Group: "PROD",
	}); err != nil {
		t.Fatal(err)
	}

	p := NewServer(cfgPath)
	defer p.Close()
	h := p.Handler()

	// 1. Unauthenticated API call is rejected.
	req := httptest.NewRequest(http.MethodGet, "http://127.0.0.1:9999/api/panel/meta", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("unauthed meta = %d, want 401", w.Code)
	}

	// 2. Evil Origin on POST is rejected.
	req = httptest.NewRequest(http.MethodPost, "http://127.0.0.1:9999/api/s/local-pc/sessions", bytes.NewReader([]byte(`{}`)))
	req.Header.Set("Authorization", "Bearer "+p.Token())
	req.Header.Set("Origin", "https://evil.example")
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusForbidden {
		t.Fatalf("evil origin = %d, want 403", w.Code)
	}

	// 3. /api/panel/meta and /api/panel/servers never leak nodeSecret.
	req = httptest.NewRequest(http.MethodGet, "http://127.0.0.1:9999/api/panel/servers", nil)
	req.Header.Set("Authorization", "Bearer "+p.Token())
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("panel servers = %d: %s", w.Code, w.Body.String())
	}
	if strings.Contains(w.Body.String(), nodeSecret) {
		t.Fatal("panel servers response leaked node token!")
	}
	var sums []ServerSummary
	if err := json.Unmarshal(w.Body.Bytes(), &sums); err != nil || len(sums) != 1 || !sums[0].Reachable || sums[0].SessionsCount != 1 || sums[0].WorkersCount != 1 {
		t.Fatalf("unexpected summaries: %+v err=%v", sums, err)
	}

	// 4. Transparent proxy injects Bearer token server-side and returns named sessions.
	req = httptest.NewRequest(http.MethodGet, "http://127.0.0.1:9999/api/s/srv1/sessions", nil)
	req.Header.Set("Authorization", "Bearer "+p.Token())
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), "billing") {
		t.Fatalf("proxied sessions = %d: %s", w.Code, w.Body.String())
	}

	// 5. Key login sets HttpOnly cookie and redirects to /.
	req = httptest.NewRequest(http.MethodGet, "http://127.0.0.1:9999/?key="+p.Token(), nil)
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusFound || len(w.Result().Cookies()) == 0 {
		t.Fatalf("key login = %d cookies=%d", w.Code, len(w.Result().Cookies()))
	}
}
