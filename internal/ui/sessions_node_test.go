package ui

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/agents"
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

func TestWorkerCatalogFiltersAccessDirsAgentsAndBrowse(t *testing.T) {
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	const tok = "worker-tok-xyz"
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+tok {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/api/catalog":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"hosts":     map[string][]string{"local": {"/srv/shared/work", "/srv/shared/api"}},
				"agents":    []agents.Agent{{ID: "claude", Name: "Claude Code"}, {ID: "shell", Name: "Обычный терминал"}},
				"isAdmin":   false,
				"canInvite": false,
				"role":      "team",
			})
		case "/api/dirs":
			p := r.URL.Query().Get("path")
			switch p {
			case "", "/srv/shared/work":
				_ = json.NewEncoder(w).Encode(map[string]any{
					"path":   "/srv/shared/work",
					"parent": "/srv/shared/work",
					"dirs":   []string{"site"},
				})
			case "/srv/shared/work/site":
				_ = json.NewEncoder(w).Encode(map[string]any{
					"path":   "/srv/shared/work/site",
					"parent": "/srv/shared/work",
					"dirs":   []string{"frontend"},
				})
			case "/srv/shared/api":
				_ = json.NewEncoder(w).Encode(map[string]any{
					"path":   "/srv/shared/api",
					"parent": "/srv/shared/api",
					"dirs":   []string{},
				})
			default:
				http.Error(w, "Папка запрещена политикой доступа", http.StatusForbidden)
			}
		default:
			http.NotFound(w, r)
		}
	}))
	defer ts.Close()

	cfgPath := filepath.Join(t.TempDir(), "config.yaml")
	if err := config.UpsertNode(cfgPath, config.Server{Host: "srv", URL: ts.URL, Token: tok}); err != nil {
		t.Fatal(err)
	}
	cfg, err := config.Load(cfgPath)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Presets = []config.Preset{
		{Name: "OpenCode", Command: []string{"opencode"}},
		{Name: "Claude Code", Command: []string{"claude"}},
		{Name: "Aider", Command: []string{"aider"}},
		{Name: "Shell"},
	}

	m := New(cfg, cfgPath)
	m.w, m.h = 110, 30
	m.Update(snapshot(m.cfg)())

	// Worker must not see G Доступы and pressing G must not open AccessModel.
	screen := ansi.Strip(m.View())
	if strings.Contains(screen, "G Доступы") {
		t.Fatalf("worker serverStep should hide G Доступы:\n%s", screen)
	}
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("g")})
	if m.modal != nil {
		t.Fatalf("worker pressing G should not open access modal")
	}

	// Folder step lists both allowed roots + subdir, and omits disallowed ~.
	m.step = folderStep
	var dirs []string
	for _, p := range m.projects("srv") {
		dirs = append(dirs, p.Dir)
	}
	joined := strings.Join(dirs, ",")
	if strings.Contains(joined, "~") {
		t.Fatalf("worker restricted to /srv/shared/* should not see ~: %v", dirs)
	}
	if !strings.Contains(joined, "/srv/shared/work") || !strings.Contains(joined, "/srv/shared/api") || !strings.Contains(joined, "/srv/shared/work/site") {
		t.Fatalf("expected allowed roots & subdirs, got %v", dirs)
	}

	// Interactive subfolder browse via 'o': open /srv/shared/work -> drill into site -> Space selects.
	m.action(Ref{Area: "project", Host: "srv", Key: "/srv/shared/work"})
	cmd := m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("o")})
	if cmd == nil {
		t.Fatal("expected browse command on 'o'")
	}
	m.Update(cmd())
	if m.modal == nil || m.modal.kind != "browse-dir" {
		t.Fatalf("expected browse-dir modal, got %+v", m.modal)
	}
	// Move down to "▸ site" (index 1 since Parent == Path) and Enter to drill down.
	m.modal.index = 1
	drillCmd := m.key(tea.KeyMsg{Type: tea.KeyEnter})
	if drillCmd == nil {
		t.Fatal("expected drill-down ListDirs cmd")
	}
	m.Update(drillCmd())
	if m.modal == nil || m.modal.body != "/srv/shared/work/site" {
		t.Fatalf("expected browse modal at /srv/shared/work/site, got %+v", m.modal)
	}
	// Press Space to pick current folder.
	pickCmd := m.key(tea.KeyMsg{Type: tea.KeySpace})
	if pickCmd == nil {
		t.Fatal("expected storeFolder cmd on Space")
	}
	m.Update(pickCmd())
	if m.step != agentStep || m.project != "/srv/shared/work/site" {
		t.Fatalf("after browse pick: step=%v project=%q", m.step, m.project)
	}

	// Agent step filters presets to only Claude Code and Shell.
	agentItems := m.items()
	if len(agentItems) != 2 {
		t.Fatalf("worker visible agents = %+v, want 2 (Claude Code, Shell)", agentItems)
	}
	if !strings.Contains(agentItems[0].Label, "Claude Code") || !strings.Contains(agentItems[1].Label, "Shell") {
		t.Fatalf("unexpected filtered agents: %+v", agentItems)
	}
}

func TestServerAddAndRemoveInTUI(t *testing.T) {
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	const tok = "join-tok-999"
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/api/catalog" && r.Header.Get("Authorization") == "Bearer "+tok {
			_ = json.NewEncoder(w).Encode(map[string]any{"isAdmin": true, "role": "owner", "hosts": map[string][]string{"local": {"~"}}})
			return
		}
		http.NotFound(w, r)
	}))
	defer ts.Close()

	cfgPath := filepath.Join(t.TempDir(), "config.yaml")
	initial := "theme: auto\nservers:\n  - host: work\n    color: \"#909090\"\npresets:\n  - name: Shell\n"
	if err := os.WriteFile(cfgPath, []byte(initial), 0600); err != nil {
		t.Fatal(err)
	}
	cfg, err := config.Load(cfgPath)
	if err != nil {
		t.Fatal(err)
	}

	m := New(cfg, cfgPath)
	m.w, m.h = 110, 30
	m.serverSelection = Ref{Area: "fleet", Host: "work"}

	// Cannot delete the last remaining server.
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("x")})
	if m.modal != nil || !strings.Contains(m.status, "последний сервер") {
		t.Fatalf("expected refusal on last server delete, modal=%v status=%q", m.modal, m.status)
	}

	// Press 'n' to open Add Server modal (defaults to HTTPS node), paste join link, submit.
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("n")})
	if m.modal == nil || m.modal.kind != "add" || !m.modal.addNode {
		t.Fatalf("expected add node modal, got %+v", m.modal)
	}
	joinLink := ts.URL + "/?key=" + tok
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(joinLink)})
	if m.modal.fields[1] != tok || m.modal.fields[2] == "" {
		t.Fatalf("expected auto-parsed token and alias, got fields=%q", m.modal.fields)
	}
	m.modal.fields[2] = "srv-new"
	saveCmd := m.key(tea.KeyMsg{Type: tea.KeyCtrlS})
	if saveCmd == nil {
		t.Fatal("expected async saveNode command")
	}
	m.Update(saveCmd())
	if _, ok := m.cfg.Host("srv-new"); !ok {
		t.Fatalf("srv-new not added to config: %+v", m.cfg.Servers)
	}

	// Now delete stale "work" server via 'x' + confirm.
	m.serverSelection = Ref{Area: "fleet", Host: "work"}
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("x")})
	if m.modal == nil || m.modal.kind != "confirm" {
		t.Fatalf("expected confirm modal for deleting work, got %+v", m.modal)
	}
	m.modal.index = 1 // "Удалить"
	rmCmd := m.key(tea.KeyMsg{Type: tea.KeyEnter})
	if rmCmd == nil {
		t.Fatal("expected removeServer cmd")
	}
	m.Update(rmCmd())
	if _, ok := m.cfg.Host("work"); ok {
		t.Fatalf("work was not removed from config: %+v", m.cfg.Servers)
	}
	if len(m.cfg.Servers) != 1 || m.cfg.Servers[0].Host != "srv-new" {
		t.Fatalf("remaining servers = %+v, want [srv-new]", m.cfg.Servers)
	}
}
