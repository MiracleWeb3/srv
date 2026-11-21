package ui

import (
	"strings"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/sessionwire"
)

func TestBoardShowsLivePreviewAndOpensCard(t *testing.T) {
	m := fixture(t)
	m.board, m.w, m.h = true, 100, 25
	id := strings.Repeat("a", 32)
	m.sessions[m.host] = serverSessions{rows: []sessionwire.Info{{ID: id, Agent: "codex", Dir: "/opt/receiptbot", Started: time.Now().UnixMilli(), Waiting: true, Preview: []string{"latest output"}}}}
	screen := ansi.Strip(m.View())
	for _, value := range []string{"receiptbot · codex", "⚠ Ждёт ответа", "latest output"} {
		if !strings.Contains(screen, value) {
			t.Fatalf("missing %q in board", value)
		}
	}
	for _, hit := range m.scene().hits {
		if hit.ref.Key == id {
			cmd := m.mouse(tea.MouseMsg{X: hit.x + 1, Y: hit.y + 1, Action: tea.MouseActionPress, Button: tea.MouseButtonLeft})
			if cmd == nil || !m.busy {
				t.Fatal("card did not open its session")
			}
			return
		}
	}
	t.Fatal("no clickable session card")
}

func TestBoardFocusIsVisibleWithAutoTheme(t *testing.T) {
	m := fixture(t)
	m.board, m.w, m.h = true, 100, 25
	m.cfg.Theme = "auto"
	started := time.Now().UnixMilli()
	m.sessions[m.host] = serverSessions{rows: []sessionwire.Info{
		{ID: strings.Repeat("a", 32), Agent: "claude", Dir: "/opt/project", Started: started},
		{ID: strings.Repeat("b", 32), Agent: "claude", Dir: "/var/www/project", Started: started},
		{ID: strings.Repeat("c", 32), Agent: "expired", Dir: "/tmp/archive", Exited: true},
	}}
	if view := m.View(); !strings.Contains(view, "\x1b[1;7m▸ 1  project · claude") || strings.Contains(view, "expired") {
		t.Fatal("initial focus is missing, or a completed session appeared")
	}
	m.boardKey(tea.KeyMsg{Type: tea.KeyRight})
	if view := ansi.Strip(m.View()); !strings.Contains(view, "▸ 2  project · claude") || !strings.Contains(view, "/var/www/project") || strings.Contains(view, "▸ 1  project · claude") {
		t.Fatal("focus did not visibly move to the second same-named session")
	}
}

func TestBoardDigitOpens(t *testing.T) {
	m := fixture(t)
	m.board, m.w, m.h = true, 100, 25
	m.sessions[m.host] = serverSessions{rows: []sessionwire.Info{
		{ID: strings.Repeat("a", 32), Agent: "claude", Dir: "/opt/one", Started: time.Now().UnixMilli()},
		{ID: strings.Repeat("b", 32), Agent: "claude", Dir: "/opt/two", Started: time.Now().UnixMilli()},
	}}
	if cmd := m.boardKey(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("2")}); cmd == nil || !m.busy {
		t.Fatal("digit did not open the second card")
	}
	if m.serverSelection.Key != strings.Repeat("b", 32) {
		t.Fatalf("opened %q", m.serverSelection.Key)
	}
}

func TestEmptyBoardOffersNewSession(t *testing.T) {
	m := fixture(t)
	m.board, m.w, m.h = true, 80, 20
	if !strings.Contains(ansi.Strip(m.View()), "N Новая сессия") {
		t.Fatal("empty board offers no way out")
	}
	m.boardKey(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("n")})
	if m.board || m.step != serverStep {
		t.Fatal("N did not leave the board")
	}
}
