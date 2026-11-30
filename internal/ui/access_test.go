package ui

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
)

type mockGrantAPI struct {
	mu       sync.Mutex
	grants   map[string]nodeclient.GrantView
	order    []string
	created  []nodeclient.CreateGrantRequest
	patched  []nodeclient.UpdateGrantRequest
	kicked   []string
	purged   map[string]bool
	listHits int
	token    string
	server   *httptest.Server
}

func newMockGrantAPI(t *testing.T, token string, initial ...nodeclient.GrantView) *mockGrantAPI {
	t.Helper()
	m := &mockGrantAPI{
		grants: make(map[string]nodeclient.GrantView),
		purged: make(map[string]bool),
		token:  token,
	}
	for _, g := range initial {
		m.grants[g.ID] = g
		m.order = append(m.order, g.ID)
	}
	m.server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+m.token {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		m.mu.Lock()
		defer m.mu.Unlock()

		if r.URL.Path == "/api/dirs" {
			reqPath := r.URL.Query().Get("path")
			if reqPath == "" || reqPath == "/" {
				_ = json.NewEncoder(w).Encode(nodeclient.FolderListing{
					Path:   "/",
					Parent: "/",
					Dirs:   []string{"srv", "opt"},
				})
				return
			}
			_ = json.NewEncoder(w).Encode(nodeclient.FolderListing{
				Path:   reqPath,
				Parent: "/",
				Dirs:   []string{"app"},
			})
			return
		}

		path := strings.TrimPrefix(r.URL.Path, "/api/admin/grants")
		if path == "" {
			switch r.Method {
			case http.MethodGet:
				m.listHits++
				out := make([]nodeclient.GrantView, 0, len(m.order))
				for _, id := range m.order {
					if g, ok := m.grants[id]; ok {
						out = append(out, g)
					}
				}
				_ = json.NewEncoder(w).Encode(out)
				return
			case http.MethodPost:
				var req nodeclient.CreateGrantRequest
				if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				m.created = append(m.created, req)
				var allowedAgents []string
				if req.AllowedAgents != nil {
					allowedAgents = append([]string{}, *req.AllowedAgents...)
				}
				gv := nodeclient.GrantView{
					ID:            req.ID,
					Label:         req.Label,
					Token:         "tok-v1-" + req.ID,
					TokenVersion:  1,
					Status:        "active",
					AllowDesktop:  req.AllowDesktop == nil || *req.AllowDesktop,
					AllowWeb:      req.AllowWeb == nil || *req.AllowWeb,
					AllowShell:    req.AllowShell != nil && *req.AllowShell,
					ReadOnly:       req.ReadOnly != nil && *req.ReadOnly,
					AllowedAgents:  allowedAgents,
					IsolatedAgents: append([]string{}, req.IsolatedAgents...),
					AllowedDirs:    append([]string{}, req.AllowedDirs...),
					MaxSessions:   req.MaxSessions,
					MemoryMB:      req.MemoryMB,
					CPUPercent:    req.CPUPercent,
					WebURL:        "https://node.example.com/?key=tok-v1-" + req.ID,
					JoinCmd:       "srv join 'https://node.example.com/?key=tok-v1-" + req.ID + "'",
				}
				if _, exists := m.grants[req.ID]; !exists {
					m.order = append(m.order, req.ID)
				}
				m.grants[req.ID] = gv
				w.WriteHeader(http.StatusCreated)
				_ = json.NewEncoder(w).Encode(gv)
				return
			}
		}

		parts := strings.Split(strings.TrimPrefix(path, "/"), "/")
		id := parts[0]
		gv, ok := m.grants[id]
		if !ok {
			http.NotFound(w, r)
			return
		}
		if len(parts) == 1 {
			switch r.Method {
			case http.MethodPatch:
				var raw map[string]json.RawMessage
				var req nodeclient.UpdateGrantRequest
				var buf []byte
				if err := json.NewDecoder(r.Body).Decode(&raw); err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				buf, _ = json.Marshal(raw)
				if err := json.Unmarshal(buf, &req); err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				m.patched = append(m.patched, req)
				if req.Status != nil {
					gv.Status = *req.Status
				}
				if req.Label != nil {
					gv.Label = *req.Label
				}
				if req.ReadOnly != nil {
					gv.ReadOnly = *req.ReadOnly
				}
				if req.AllowDesktop != nil {
					gv.AllowDesktop = *req.AllowDesktop
				}
				if req.AllowWeb != nil {
					gv.AllowWeb = *req.AllowWeb
				}
				if req.AllowShell != nil {
					gv.AllowShell = *req.AllowShell
				}
				if rawAgents, present := raw["allowed_agents"]; present {
					if strings.TrimSpace(string(rawAgents)) == "null" {
						gv.AllowedAgents = nil
					} else if req.AllowedAgents != nil {
						gv.AllowedAgents = append([]string{}, *req.AllowedAgents...)
					}
				}
				if req.IsolatedAgents != nil {
					gv.IsolatedAgents = append([]string{}, *req.IsolatedAgents...)
				}
				if req.AllowedDirs != nil {
					gv.AllowedDirs = append([]string{}, *req.AllowedDirs...)
				}
				if req.MemoryMB != nil {
					gv.MemoryMB = *req.MemoryMB
				}
				if req.CPUPercent != nil {
					gv.CPUPercent = *req.CPUPercent
				}
				if req.MaxSessions != nil {
					gv.MaxSessions = *req.MaxSessions
				}
				m.grants[id] = gv
				_ = json.NewEncoder(w).Encode(gv)
				return
			case http.MethodDelete:
				if r.URL.Query().Get("purge") == "1" {
					m.purged[id] = true
				}
				delete(m.grants, id)
				w.WriteHeader(http.StatusNoContent)
				return
			}
		}
		if len(parts) == 2 && r.Method == http.MethodPost {
			switch parts[1] {
			case "rotate":
				gv.TokenVersion++
				gv.Token = "tok-v2-" + id
				gv.WebURL = "https://node.example.com/?key=" + gv.Token
				gv.JoinCmd = "srv join '" + gv.WebURL + "'"
				m.grants[id] = gv
				_ = json.NewEncoder(w).Encode(gv)
				return
			case "kick":
				m.kicked = append(m.kicked, id)
				gv.Sessions = 0
				m.grants[id] = gv
				w.WriteHeader(http.StatusNoContent)
				return
			}
		}
		http.NotFound(w, r)
	}))
	t.Cleanup(m.server.Close)
	return m
}

func runAccessCmd(am *AccessModel, cmd tea.Cmd) {
	runAccessCmdDepth(am, cmd, 0)
}

func runAccessCmdDepth(am *AccessModel, cmd tea.Cmd, depth int) {
	if cmd == nil || depth > 8 {
		return
	}
	msg := cmd()
	if batch, ok := msg.(tea.BatchMsg); ok {
		for _, sub := range batch {
			if sub != nil {
				runAccessCmdDepth(am, sub, depth+1)
			}
		}
		return
	}
	if _, isTick := msg.(ambientTickMsg); isTick {
		am.Update(msg)
		return
	}
	_, next := am.Update(msg)
	if next != nil {
		runAccessCmdDepth(am, next, depth+1)
	}
}

func runModelCmd(m *Model, cmd tea.Cmd) {
	runModelCmdDepth(m, cmd, 0)
}

func runModelCmdDepth(m *Model, cmd tea.Cmd, depth int) {
	if cmd == nil || depth > 8 {
		return
	}
	msg := cmd()
	if batch, ok := msg.(tea.BatchMsg); ok {
		for _, sub := range batch {
			if sub != nil {
				runModelCmdDepth(m, sub, depth+1)
			}
		}
		return
	}
	switch msg.(type) {
	case ambientTickMsg, frameMsg, tick:
		m.Update(msg)
		return
	}
	_, next := m.Update(msg)
	if next != nil {
		runModelCmdDepth(m, next, depth+1)
	}
}

func TestAccessModelLifecycle(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	const tok = "owner-tok"
	api := newMockGrantAPI(t, tok,
		nodeclient.GrantView{
			ID:            "vasya",
			Label:         "Вася Dev",
			Status:        "active",
			AllowDesktop:  true,
			AllowWeb:      true,
			AllowShell:    false,
			AllowedAgents: []string{"claude", "codex"},
			AllowedDirs:   []string{"/srv/app"},
			MemoryMB:      2048,
			CPUPercent:    150,
			MaxSessions:   4,
			Sessions:      2,
			WebURL:        "https://node.example.com/?key=tok-vasya",
			JoinCmd:       "srv join 'https://node.example.com/?key=tok-vasya'",
			Stats: &nodeclient.WorkerStats{
				MemoryBytes: 512 * 1024 * 1024,
				CPUUsec:     12_500_000,
				Active:      true,
				UID:         1042,
			},
		},
		nodeclient.GrantView{
			ID:            "petya",
			Label:         "Петя QA",
			Status:        "paused",
			AllowDesktop:  true,
			AllowWeb:      true,
			AllowedAgents: []string{},
			ReadOnly:      true,
			Sessions:      0,
			Stats: &nodeclient.WorkerStats{
				MemoryBytes: 128 * 1024 * 1024,
				CPUUsec:     2_000_000,
				UID:         1043,
			},
		},
	)

	cfg := config.Config{
		Theme: "catppuccin-mocha",
		Servers: []config.Server{{
			Host:  "prod-node",
			URL:   api.server.URL,
			Token: tok,
			Color: "#89b4fa",
		}},
		Presets: []config.Preset{{Name: "Shell"}},
	}

	am, err := newAccessModel(cfg, "", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	var copied []string
	am.copyFn = func(s string) error {
		copied = append(copied, s)
		return nil
	}
	am.Update(tea.WindowSizeMsg{Width: 120, Height: 32})
	runAccessCmd(am, am.Init())

	// 1. Verify master-detail (w=120) render: crest, pill, summary, roster + inspector details.
	view := ansi.Strip(am.View())
	for _, want := range []string{
		"SRV · ДОСТУПЫ",
		"[prod-node ●]",
		"1/2",
		"640 МБ",
		"vasya (Вася Dev)",
		"● Активен",
		"UID 1042",
		"2/4 сес.",
		"512 МБ/2 ГБ",
		"13с (150%)",
		"[✓ ПК]",
		"[✓ Веб]",
		"[✕ Shell]",
		"claude",
		"codex",
		"└─ /srv/app",
		"[q] QR",
		"petya (Петя QA)",
	} {
		if !strings.Contains(view, want) {
			t.Fatalf("master-detail view (w=120) missing %q:\n%s", want, view)
		}
	}

	// 2. Create a new grant ('n' -> fill form -> submit -> displays web_url & srv join & copies).
	_, cmd := am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("n")})
	runAccessCmd(am, cmd)
	if am.mode != accessModeCreate {
		t.Fatalf("expected accessModeCreate, got %v", am.mode)
	}

	sendRunes := func(s string) {
		_, c := am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(s)})
		runAccessCmd(am, c)
	}
	sendKey := func(kt tea.KeyType) {
		_, c := am.Update(tea.KeyMsg{Type: kt})
		runAccessCmd(am, c)
	}

	sendRunes("kolya")
	sendKey(tea.KeyTab) // preset field
	sendKey(tea.KeyRight)
	if am.form.preset != 1 || am.form.ram != "0" {
		t.Fatalf("preset switch failed: preset=%d ram=%q", am.form.preset, am.form.ram)
	}
	sendKey(tea.KeyLeft) // back to Агенты (claude/codex)
	if am.form.preset != 0 || am.form.ram != "0" {
		t.Fatalf("preset switch back failed: preset=%d ram=%q", am.form.preset, am.form.ram)
	}
	sendKey(tea.KeyTab) // dirs field
	sendRunes("/srv/api")
	sendKey(tea.KeyTab) // RAM field
	sendKey(tea.KeyCtrlU)
	sendRunes("1024")
	sendKey(tea.KeyEnter) // submit

	if am.mode != accessModeInvite {
		t.Fatalf("expected accessModeInvite after create, got %v (form err=%q, err=%q)", am.mode, am.form.err, am.err)
	}
	inviteView := ansi.Strip(am.View())
	wantJoin := "srv join 'https://node.example.com/?key=tok-v1-kolya'"
	if !strings.Contains(inviteView, "https://node.example.com/?key=tok-v1-kolya") || !strings.Contains(inviteView, wantJoin) {
		t.Fatalf("invite view missing URL/join command:\n%s", inviteView)
	}
	if len(copied) != 1 || copied[0] != wantJoin {
		t.Fatalf("copied after create = %v, want [%q]", copied, wantJoin)
	}
	api.mu.Lock()
	if len(api.created) != 1 || api.created[0].ID != "kolya" || api.created[0].MemoryMB != 1024 ||
		!slices.Equal(api.created[0].AllowedDirs, []string{"/srv/api"}) ||
		api.created[0].AllowedAgents == nil || !slices.Equal(*api.created[0].AllowedAgents, []string{"claude", "codex"}) {
		t.Fatalf("unexpected create payload: %+v", api.created)
	}
	api.mu.Unlock()

	// Dismiss invite back to list (kolya is selected).
	sendKey(tea.KeyEnter)
	if am.mode != accessModeList || am.grants[am.index].ID != "kolya" {
		t.Fatalf("expected list with kolya selected, got mode=%v index=%d", am.mode, am.index)
	}

	// 3. Pause & resume ('p').
	sendRunes("p")
	if am.grants[am.index].Status != "paused" {
		t.Fatalf("expected kolya paused, got %q", am.grants[am.index].Status)
	}
	if !strings.Contains(ansi.Strip(am.View()), "⏸ Пауза") {
		t.Fatal("paused status not rendered")
	}
	sendRunes("p")
	if am.grants[am.index].Status != "active" {
		t.Fatalf("expected kolya active after resume, got %q", am.grants[am.index].Status)
	}

	// 4. Rotate ('r') -> displays & copies rotated srv join.
	sendRunes("r")
	if am.mode != accessModeInvite {
		t.Fatalf("expected invite after rotate, got %v", am.mode)
	}
	wantRotated := "srv join 'https://node.example.com/?key=tok-v2-kolya'"
	if !strings.Contains(ansi.Strip(am.View()), wantRotated) {
		t.Fatalf("rotated invite missing %q", wantRotated)
	}
	if len(copied) != 2 || copied[1] != wantRotated {
		t.Fatalf("copied after rotate = %v", copied)
	}
	sendKey(tea.KeyEsc)

	// 5. Copy ('c') from list.
	sendRunes("c")
	if len(copied) != 3 || copied[2] != wantRotated {
		t.Fatalf("copied after 'c' = %v", copied)
	}

	// 6. Kick ('k') on vasya (index 0) refreshes session count to 0.
	am.index = 0
	sendRunes("k")
	api.mu.Lock()
	kicked := append([]string{}, api.kicked...)
	api.mu.Unlock()
	if !slices.Equal(kicked, []string{"vasya"}) {
		t.Fatalf("kicked = %v, want [vasya]", kicked)
	}
	if am.grants[0].Sessions != 0 {
		t.Fatalf("expected vasya sessions refreshed to 0 after kick, got %d", am.grants[0].Sessions)
	}

	// 7. Refresh ('R').
	api.mu.Lock()
	beforeHits := api.listHits
	api.mu.Unlock()
	sendRunes("R")
	api.mu.Lock()
	afterHits := api.listHits
	api.mu.Unlock()
	if afterHits != beforeHits+1 {
		t.Fatalf("expected R to trigger GET /api/admin/grants (%d -> %d)", beforeHits, afterHits)
	}

	// 8. Delete ('x' + confirm).
	am.selectByID("kolya")
	sendRunes("x")
	if am.mode != accessModeConfirmDelete {
		t.Fatalf("expected confirm delete mode, got %v", am.mode)
	}
	sendKey(tea.KeyEsc) // cancel first
	if am.mode != accessModeList || len(am.grants) != 3 {
		t.Fatalf("cancel delete should keep kolya")
	}
	sendKey(tea.KeyDelete)
	sendRunes("y")
	if am.mode != accessModeList || len(am.grants) != 2 {
		t.Fatalf("expected kolya deleted, remaining=%d err=%q", len(am.grants), am.err)
	}
	for _, g := range am.grants {
		if g.ID == "kolya" || g.ID == "" {
			t.Fatalf("unexpected grant in list after delete: %+v", g)
		}
	}

	// 8b. Creating with invalid ID shows inline validation error without hitting network.
	sendRunes("n")
	sendRunes("Bad ID!")
	sendKey(tea.KeyTab)
	sendKey(tea.KeyTab)
	sendKey(tea.KeyTab)
	sendKey(tea.KeyEnter)
	if am.mode != accessModeCreate || am.form.err == "" {
		t.Fatalf("expected inline validation error on invalid ID, mode=%v err=%q", am.mode, am.form.err)
	}
	sendKey(tea.KeyEsc)

	// 9. Quit ('Esc') in standalone mode emits tea.QuitMsg.
	_, quitCmd := am.Update(tea.KeyMsg{Type: tea.KeyEsc})
	if quitCmd == nil {
		t.Fatal("Esc returned nil cmd")
	}
	if _, ok := quitCmd().(tea.QuitMsg); !ok {
		t.Fatal("Esc did not emit tea.QuitMsg")
	}
}

func TestAccessModelMasterDetailVsNarrow(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	api := newMockGrantAPI(t, "tok",
		nodeclient.GrantView{
			ID:            "vasya",
			Label:         "Вася",
			Status:        "active",
			AllowDesktop:  true,
			AllowWeb:      true,
			AllowShell:    true,
			AllowedAgents: []string{"claude", "codex"},
			AllowedDirs:   []string{"/srv/app", "/srv/api"},
			MemoryMB:      2048,
			CPUPercent:    100,
			MaxSessions:   4,
			Sessions:      1,
			Stats: &nodeclient.WorkerStats{
				MemoryBytes: 512 * 1024 * 1024,
				CPUUsec:     4_200_000,
				Active:      true,
				UID:         1010,
			},
		},
	)
	cfg := config.Config{
		Theme:   "catppuccin-mocha",
		Servers: []config.Server{{Host: "srv1", URL: api.server.URL, Token: "tok"}},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	am, err := newAccessModel(cfg, "", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	runAccessCmd(am, am.Init())

	// Wide (w=120): master-detail with vertical divider, inspector folder tree & capability pills.
	am.Update(tea.WindowSizeMsg{Width: 120, Height: 30})
	wide := ansi.Strip(am.View())
	for _, want := range []string{"UID 1010", "[✓ ПК]", "[✓ Веб]", "[✓ Shell]", "├─ /srv/app", "└─ /srv/api", "[q] QR"} {
		if !strings.Contains(wide, want) {
			t.Fatalf("wide view (w=120) missing %q:\n%s", want, wide)
		}
	}

	// Narrow (w=72): single-pane fallback without inspector folder tree.
	am.Update(tea.WindowSizeMsg{Width: 72, Height: 24})
	narrow := ansi.Strip(am.View())
	for _, want := range []string{"vasya (Вася)", "● Активен", "claude,codex", "/srv/app"} {
		if !strings.Contains(narrow, want) {
			t.Fatalf("narrow view (w=72) missing %q:\n%s", want, narrow)
		}
	}
	if strings.Contains(narrow, "└─ /srv/api") {
		t.Fatalf("narrow view (w=72) should not render master-detail folder tree:\n%s", narrow)
	}
}

func TestAccessModelInlineEdit(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	api := newMockGrantAPI(t, "tok",
		nodeclient.GrantView{
			ID:            "vasya",
			Label:         "Вася",
			Status:        "active",
			AllowDesktop:  true,
			AllowWeb:      true,
			AllowShell:    false,
			ReadOnly:      false,
			AllowedAgents: []string{"claude"},
			AllowedDirs:   []string{"/srv/app"},
			MemoryMB:      2048,
			CPUPercent:    100,
			MaxSessions:   4,
		},
	)
	cfg := config.Config{
		Theme:   "catppuccin-mocha",
		Servers: []config.Server{{Host: "srv1", URL: api.server.URL, Token: "tok"}},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	am, err := newAccessModel(cfg, "", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	am.Update(tea.WindowSizeMsg{Width: 120, Height: 30})
	runAccessCmd(am, am.Init())

	sendRunes := func(s string) {
		_, c := am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(s)})
		runAccessCmd(am, c)
	}
	sendKey := func(kt tea.KeyType) {
		_, c := am.Update(tea.KeyMsg{Type: kt})
		runAccessCmd(am, c)
	}

	// Open inline edit ('e').
	sendRunes("e")
	if am.mode != accessModeEdit {
		t.Fatalf("expected accessModeEdit, got %v", am.mode)
	}
	editView := ansi.Strip(am.View())
	if !strings.Contains(editView, "Редактирование") || !strings.Contains(editView, "Shell") {
		t.Fatalf("edit view missing expected labels:\n%s", editView)
	}

	// Field 0 (PC): keep true. Tab -> Field 1 (Web): toggle false.
	sendKey(tea.KeyTab)
	sendRunes(" ")
	// Tab -> Field 2 (Shell): toggle true.
	sendKey(tea.KeyTab)
	sendRunes(" ")
	// Tab -> Field 3 (ReadOnly): keep false. Tab -> Field 4 (Agents): set "claude, codex".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("claude, codex")
	// Tab -> Field 5 (IsolatedAgents): set "agy".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("agy")
	// Tab -> Field 6 (Dirs): set "/srv/app, /srv/docs".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("/srv/app, /srv/docs")
	// Tab -> Field 7 (RAM MB): set "4096".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("4096")
	// Tab -> Field 8 (CPU %): set "200".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("200")
	// Tab -> Field 9 (MaxSessions): set "6".
	sendKey(tea.KeyTab)
	sendKey(tea.KeyCtrlU)
	sendRunes("6")
	// Submit with Enter on last field.
	sendKey(tea.KeyEnter)

	if am.mode != accessModeList {
		t.Fatalf("expected return to accessModeList after edit, got %v (err=%q)", am.mode, am.editForm.err)
	}

	g := am.grants[0]
	if !g.AllowDesktop || g.AllowWeb || !g.AllowShell || g.ReadOnly {
		t.Fatalf("unexpected capability flags after edit: pc=%v web=%v shell=%v ro=%v",
			g.AllowDesktop, g.AllowWeb, g.AllowShell, g.ReadOnly)
	}
	if !slices.Equal(g.AllowedAgents, []string{"claude", "codex"}) {
		t.Fatalf("AllowedAgents = %v, want [claude codex]", g.AllowedAgents)
	}
	if !slices.Equal(g.IsolatedAgents, []string{"agy"}) {
		t.Fatalf("IsolatedAgents = %v, want [agy]", g.IsolatedAgents)
	}
	if !slices.Equal(g.AllowedDirs, []string{"/srv/app", "/srv/docs"}) {
		t.Fatalf("AllowedDirs = %v, want [/srv/app /srv/docs]", g.AllowedDirs)
	}
	if g.MemoryMB != 4096 || g.CPUPercent != 200 || g.MaxSessions != 6 {
		t.Fatalf("quotas = (%d, %d, %d), want (4096, 200, 6)", g.MemoryMB, g.CPUPercent, g.MaxSessions)
	}

	// Edit again: set Agents to "-" (none) and submit via Ctrl+S.
	sendRunes("e")
	am.editForm.field = 4
	sendKey(tea.KeyCtrlU)
	sendRunes("-")
	sendKey(tea.KeyCtrlS)
	if am.mode != accessModeList {
		t.Fatalf("expected accessModeList after ctrl+s, got %v", am.mode)
	}
	if am.grants[0].AllowedAgents == nil || len(am.grants[0].AllowedAgents) != 0 {
		t.Fatalf("expected empty non-nil AllowedAgents for '-', got %#v", am.grants[0].AllowedAgents)
	}
}

func TestAccessModelQRModal(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	api := newMockGrantAPI(t, "tok",
		nodeclient.GrantView{
			ID:      "vasya",
			Label:   "Вася",
			Status:  "active",
			WebURL:  "https://srv.example.com/?key=secret123",
			JoinCmd: "srv join 'https://srv.example.com/?key=secret123'",
		},
	)
	cfg := config.Config{
		Theme:   "catppuccin-mocha",
		Servers: []config.Server{{Host: "srv1", URL: api.server.URL, Token: "tok"}},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	am, err := newAccessModel(cfg, "", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	var copied []string
	am.copyFn = func(s string) error {
		copied = append(copied, s)
		return nil
	}
	am.Update(tea.WindowSizeMsg{Width: 120, Height: 36})
	runAccessCmd(am, am.Init())

	// Press 'q' to open QR modal.
	_, cmd := am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("q")})
	runAccessCmd(am, cmd)
	if am.mode != accessModeQR {
		t.Fatalf("expected accessModeQR on 'q', got %v", am.mode)
	}

	tallView := ansi.Strip(am.View())
	for _, want := range []string{
		"QR и подключение",
		"https://srv.example.com/?key=secret123",
		"srv join 'https://srv.example.com/?key=secret123'",
		"[1] Linux",
		"[2] Win",
		"[3] srv join",
		"[4] Web",
	} {
		if !strings.Contains(tallView, want) {
			t.Fatalf("QR modal missing %q:\n%s", want, tallView)
		}
	}
	if !strings.ContainsAny(tallView, "▀▄█") {
		t.Fatalf("tall QR modal (h=36) should render half-block QR glyphs:\n%s", tallView)
	}

	// Copy web URL with 'u'/'4', join cmd with 'c'/'3', install cmd with '1'.
	_, cmd = am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("u")})
	runAccessCmd(am, cmd)
	_, cmd = am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("c")})
	runAccessCmd(am, cmd)
	_, cmd = am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("1")})
	runAccessCmd(am, cmd)
	if len(copied) != 3 || copied[0] != "https://srv.example.com/?key=secret123" || copied[1] != "srv join 'https://srv.example.com/?key=secret123'" || !strings.Contains(copied[2], "SRV_JOIN_URL='https://srv.example.com/?key=secret123'") {
		t.Fatalf("unexpected copies in QR modal: %v", copied)
	}

	// Short terminal (h=14) omits QR gracefully while still showing URL and join cmd.
	am.Update(tea.WindowSizeMsg{Width: 90, Height: 14})
	shortView := ansi.Strip(am.View())
	if !strings.Contains(shortView, "https://srv.example.com/?key=secret123") {
		t.Fatalf("short QR modal missing web_url:\n%s", shortView)
	}
	if strings.ContainsAny(shortView, "▀▄█") {
		t.Fatalf("short QR modal (h=14) should gracefully omit QR blocks:\n%s", shortView)
	}

	// Ambient tick advances motion without panic.
	am.Update(ambientTickMsg{at: time.Now()})

	// Esc closes QR modal back to list.
	am.Update(tea.KeyMsg{Type: tea.KeyEsc})
	if am.mode != accessModeList {
		t.Fatalf("expected accessModeList after Esc from QR modal, got %v", am.mode)
	}
}

func TestAccessModelMultiNodeSwitchAndPresets(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	api1 := newMockGrantAPI(t, "tok1", nodeclient.GrantView{ID: "worker1", Status: "active"})
	api2 := newMockGrantAPI(t, "tok2", nodeclient.GrantView{ID: "worker2", Status: "revoked"})

	cfg := config.Config{
		Theme: "auto",
		Servers: []config.Server{
			{Host: "ssh-box", Color: "#a6adc8"},
			{Host: "node-a", URL: api1.server.URL, Token: "tok1", Color: "#89b4fa"},
			{Host: "node-b", URL: api2.server.URL, Token: "tok2", Color: "#a6e3a1"},
		},
		Presets: []config.Preset{{Name: "Shell"}},
	}

	am, err := newAccessModel(cfg, "node-a", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	am.copyFn = func(string) error { return nil }
	runAccessCmd(am, am.Init())
	if !strings.Contains(ansi.Strip(am.View()), "worker1") {
		t.Fatal("missing worker1 from node-a")
	}

	// Switch to node-b with Tab.
	_, cmd := am.Update(tea.KeyMsg{Type: tea.KeyTab})
	runAccessCmd(am, cmd)
	viewB := ansi.Strip(am.View())
	if am.currentHost() != "node-b" || !strings.Contains(viewB, "worker2") || !strings.Contains(viewB, "✕ Отозван") {
		t.Fatalf("Tab did not switch to node-b:\n%s", viewB)
	}

	// Create with "Просмотр" preset on node-b.
	_, cmd = am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("n")})
	runAccessCmd(am, cmd)
	am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("viewer")})
	am.Update(tea.KeyMsg{Type: tea.KeyTab})
	am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("3")}) // Просмотр
	am.Update(tea.KeyMsg{Type: tea.KeyTab})
	am.Update(tea.KeyMsg{Type: tea.KeyTab})
	_, cmd = am.Update(tea.KeyMsg{Type: tea.KeyEnter})
	runAccessCmd(am, cmd)

	api2.mu.Lock()
	defer api2.mu.Unlock()
	if len(api2.created) != 1 {
		t.Fatalf("created count = %d, want 1", len(api2.created))
	}
	req := api2.created[0]
	if req.ReadOnly == nil || !*req.ReadOnly || req.AllowShell == nil || *req.AllowShell || req.AllowedAgents == nil || len(*req.AllowedAgents) != 0 {
		t.Fatalf("Просмотр preset payload wrong: %+v", req)
	}
}

func TestModelOpensAccessControlWithGKey(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	const tok = "modal-node-tok"
	api := newMockGrantAPI(t, tok, nodeclient.GrantView{
		ID:            "dana",
		Label:         "Dana",
		Status:        "active",
		AllowedAgents: []string{"claude"},
		Sessions:      1,
		MemoryMB:      1024,
		Stats:         &nodeclient.WorkerStats{MemoryBytes: 256 * 1024 * 1024, CPUUsec: 5_000_000},
	})

	cfg := config.Config{
		Theme: "tokyo-night",
		Servers: []config.Server{
			{Host: "ssh1", Color: "#a6adc8"},
			{Host: "node1", URL: api.server.URL, Token: tok, Color: "#89b4fa"},
		},
		Presets: []config.Preset{{Name: "Shell"}},
	}

	m := New(cfg, "")
	m.w, m.h = 110, 32

	// On serverStep, footer hints G Доступы when at least one IsNode() server exists.
	serverScreen := ansi.Strip(m.View())
	if !strings.Contains(serverScreen, "G Доступы") {
		t.Fatalf("serverStep footer missing G Доступы:\n%s", serverScreen)
	}

	// Press 'g' on serverStep -> opens Access Control modal.
	runModelCmd(&m, m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("g")}))
	if m.modal == nil || m.modal.kind != "access" || m.modal.access == nil {
		t.Fatalf("g did not open access modal on serverStep: %+v", m.modal)
	}
	modalView := ansi.Strip(m.View())
	if !strings.Contains(modalView, "dana (Dana)") || !strings.Contains(modalView, "● Активен") || !strings.Contains(modalView, "256 МБ/1 ГБ") {
		t.Fatalf("access modal missing grant details:\n%s", modalView)
	}

	// Pressing Esc closes modal cleanly without quitting Model.
	quitCmd := m.key(tea.KeyMsg{Type: tea.KeyEsc})
	if m.modal != nil {
		t.Fatal("Esc did not close access modal")
	}
	if quitCmd != nil {
		if _, isQuit := quitCmd().(tea.QuitMsg); isQuit {
			t.Fatal("Esc from access modal should not quit Model")
		}
	}

	// On folderStep for SSH server, G Доступы is not shown.
	m.selectHost("ssh1")
	m.step = folderStep
	if strings.Contains(ansi.Strip(m.View()), "G Доступы") {
		t.Fatal("folderStep for SSH server should not advertise G Доступы")
	}

	// On folderStep for IsNode() server, G Доступы is shown and 'G' opens modal.
	m.selectHost("node1")
	m.step = folderStep
	if !strings.Contains(ansi.Strip(m.View()), "G Доступы") {
		t.Fatal("folderStep for node server missing G Доступы")
	}
	runModelCmd(&m, m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("G")}))
	if m.modal == nil || m.modal.kind != "access" {
		t.Fatal("G on node folderStep did not open access modal")
	}
}

func TestRunAccessValidationErrors(t *testing.T) {
	sshOnly := config.Config{
		Servers: []config.Server{{Host: "ssh1", Color: "#a6adc8"}},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	if err := RunAccess(sshOnly, ""); err == nil || !strings.Contains(err.Error(), "HTTPS") {
		t.Fatalf("expected error without node servers, got %v", err)
	}

	withNode := config.Config{
		Servers: []config.Server{
			{Host: "ssh1", Color: "#a6adc8"},
			{Host: "node1", URL: "https://example.com", Token: "tok", Color: "#89b4fa"},
		},
		Presets: []config.Preset{{Name: "Shell"}},
	}
	if err := RunAccess(withNode, "missing"); err == nil {
		t.Fatal("expected error for unknown host")
	}
	if err := RunAccess(withNode, "ssh1"); err == nil {
		t.Fatal("expected error for non-node host")
	}
}

func TestAccessBrowseDirPicker(t *testing.T) {
	t.Setenv("NO_COLOR", "1")
	const tok = "owner-tok"
	api := newMockGrantAPI(t, tok)
	cfg := config.Config{
		Theme: "tokyo-night",
		Servers: []config.Server{
			{Host: "node1", URL: api.server.URL, Token: tok, Color: "#89b4fa"},
		},
	}
	am, err := newAccessModel(cfg, "node1", true)
	if err != nil {
		t.Fatalf("newAccessModel: %v", err)
	}
	runAccessCmd(am, am.loadGrants())

	// Open create form, press Ctrl+B to browse directories.
	am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("n")})
	if am.mode != accessModeCreate {
		t.Fatalf("expected accessModeCreate, got %v", am.mode)
	}
	_, cmd := am.Update(tea.KeyMsg{Type: tea.KeyCtrlB})
	runAccessCmd(am, cmd)
	if am.mode != accessModeBrowseDir || am.browsePath != "/" || len(am.browseDirs) != 2 {
		t.Fatalf("unexpected browse state: mode=%v path=%q dirs=%v", am.mode, am.browsePath, am.browseDirs)
	}

	// Enter into first dir ("/srv"), then Space to pick it.
	_, enterCmd := am.Update(tea.KeyMsg{Type: tea.KeyEnter})
	runAccessCmd(am, enterCmd)
	if am.browsePath != "/srv" {
		t.Fatalf("expected browsePath /srv, got %q", am.browsePath)
	}
	am.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(" ")})
	if am.mode != accessModeCreate {
		t.Fatalf("expected return to accessModeCreate, got %v", am.mode)
	}
	if am.form.dirs != "/srv" {
		t.Fatalf("form.dirs = %q, want /srv", am.form.dirs)
	}
}
