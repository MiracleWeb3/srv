package ui

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
	"srv.local/launcher/internal/ssh"
)

func TestUIActiveOptionsShowsWorkerLabel(t *testing.T) {
	m := fixture(t)
	now := time.Now().UnixMilli()
	workerID := strings.Repeat("a", 32)
	ownerID := strings.Repeat("b", 32)
	m.sessions[m.host] = serverSessions{
		rows: []sessionwire.Info{
			{ID: workerID, Host: "local", Dir: "/srv/app", Agent: "claude", Worker: "vasya", Started: now, Updated: now},
			{ID: ownerID, Host: "local", Dir: "/srv/api", Agent: "codex", Worker: "", Started: now, Updated: now},
		},
	}

	opts := m.activeOptions()
	if len(opts) != 2 {
		t.Fatalf("activeOptions count = %d, want 2", len(opts))
	}
	if !strings.Contains(opts[0].Label, "[vasya]") {
		t.Fatalf("worker option label %q missing [vasya] badge", opts[0].Label)
	}
	if strings.Contains(opts[1].Label, "[") {
		t.Fatalf("owner option label %q should not contain worker badge", opts[1].Label)
	}

	// Also verify grid cards render [vasya] for worker session and omit it for owner.
	m.board, m.w, m.h = true, 120, 26
	screen := ansi.Strip(m.View())
	if !strings.Contains(screen, "[vasya]") {
		t.Fatalf("board view missing [vasya] badge:\n%s", screen)
	}
	if strings.Count(screen, "[vasya]") != 1 {
		t.Fatalf("board view should render [vasya] exactly once, got %d:\n%s", strings.Count(screen, "[vasya]"), screen)
	}
}

func TestNodeScanAndInspect(t *testing.T) {
	// Ensure zero ssh subprocesses can ever execute.
	t.Setenv("PATH", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())

	const wantToken = "ui-node-tok"
	const sessID = "0123456789abcdef0123456789abcdef"

	var (
		mu             sync.Mutex
		dirsHits       int
		sessionsHits   int
		previewHits    int
		closeHits      int
		gotAuths       []string
	)
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		gotAuths = append(gotAuths, r.Header.Get("Authorization"))
		mu.Unlock()
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch {
		case r.Method == http.MethodGet && r.URL.Path == "/api/dirs":
			mu.Lock()
			dirsHits++
			mu.Unlock()
			_ = json.NewEncoder(w).Encode(map[string]any{
				"path":   "/srv/work",
				"parent": "/srv",
				"dirs":   []string{"alpha", "beta"},
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions":
			mu.Lock()
			sessionsHits++
			if r.URL.Query().Get("preview") == "1" {
				previewHits++
			}
			mu.Unlock()
			_ = json.NewEncoder(w).Encode([]sessionwire.Info{{
				ID:      sessID,
				Host:    "local",
				Dir:     "/srv/work/alpha",
				Agent:   "claude",
				Worker:  "vasya",
				Started: time.Now().UnixMilli(),
				Updated: time.Now().UnixMilli(),
				Preview: []string{"line 1"},
			}})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sessID+"/close":
			mu.Lock()
			closeHits++
			mu.Unlock()
			w.WriteHeader(http.StatusNoContent)
		default:
			http.Error(w, "not found: "+r.URL.Path, http.StatusNotFound)
		}
	}))
	defer ts.Close()

	cfg := config.Config{
		Theme: config.Themes[0],
		Servers: []config.Server{{
			Host:  "node1",
			URL:   ts.URL,
			Token: wantToken,
			Color: "#89b4fa",
		}},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	m := New(cfg, "")

	// 1. Session refresh (standard & preview) over nodeclient.
	runCmd := func(cmd tea.Cmd) {
		if cmd == nil {
			return
		}
		msg := cmd()
		if batch, ok := msg.(tea.BatchMsg); ok {
			for _, sub := range batch {
				if sub != nil {
					m.Update(sub())
				}
			}
			return
		}
		m.Update(msg)
	}

	runCmd(m.refreshSessions(true))
	if got := len(m.sessions["node1"].rows); got != 1 || m.sessions["node1"].rows[0].Worker != "vasya" {
		t.Fatalf("refreshSessions rows = %+v, err = %v", m.sessions["node1"].rows, m.sessions["node1"].err)
	}

	m.board = true
	runCmd(m.refreshSessions(true))
	m.board = false

	// 2. Snapshot / inspect over nodeclient (zero SSH).
	snapMsg := snapshot(m.cfg)()
	m.Update(snapMsg)
	if m.nodes["node1"].meta.Mark != "●" {
		t.Fatalf("node snapshot mark = %q, err = %q, want ●", m.nodes["node1"].meta.Mark, m.nodes["node1"].err)
	}

	// 3. Scan folders over nodeclient.
	scanCmd := m.action(Ref{Area: "scan"})
	if scanCmd == nil {
		t.Fatal("scan action returned nil cmd")
	}
	m.Update(scanCmd())

	foundAlpha, foundBeta := false, false
	for _, p := range m.projects("node1") {
		if p.Dir == "/srv/work/alpha" {
			foundAlpha = true
		}
		if p.Dir == "/srv/work/beta" {
			foundBeta = true
		}
	}
	if !foundAlpha || !foundBeta {
		t.Fatalf("node projects missing alpha/beta: %+v", m.projects("node1"))
	}

	// 4. Kill managed session over nodeclient.
	killCmd := m.remove(Live{
		Key:    sessID,
		Name:   "claude",
		Remote: ssh.Session{Kind: "managed", ID: sessID},
	}, "node1")
	if killCmd == nil {
		t.Fatal("remove returned nil cmd")
	}
	res := killCmd().(result)
	if res.err != nil {
		t.Fatalf("remove node session failed: %v", res.err)
	}

	mu.Lock()
	defer mu.Unlock()
	if dirsHits < 2 {
		t.Fatalf("GET /api/dirs hits = %d, want >= 2", dirsHits)
	}
	if sessionsHits != 2 || previewHits != 1 {
		t.Fatalf("sessionsHits=%d previewHits=%d, want 2 and 1", sessionsHits, previewHits)
	}
	if closeHits != 1 {
		t.Fatalf("closeHits = %d, want 1", closeHits)
	}
}
