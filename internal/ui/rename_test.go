package ui

import (
	"strings"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

func TestSessionNameShownInOptionsAndBoardAndRenameModal(t *testing.T) {
	cfg := config.Config{
		Theme:   "auto",
		Servers: []config.Server{{Host: "srv1", Color: "#89b4fa", Projects: []config.Project{{Name: "Home", Dir: "~"}}}},
		Presets: []config.Preset{{Name: "Claude Code", Command: []string{"claude"}}},
	}
	m := New(cfg, "")
	m.w, m.h = 110, 30
	m.sessions["srv1"] = serverSessions{
		rows: []sessionwire.Info{{
			ID:      "0123456789abcdef0123456789abcdef",
			Name:    "фикс оплаты",
			Host:    "local",
			Dir:     "/opt/app",
			Agent:   "claude",
			Started: time.Now().Add(-3 * time.Minute).UnixMilli(),
			Updated: time.Now().UnixMilli(),
		}},
	}

	opts := m.activeOptions()
	if len(opts) != 1 || !strings.Contains(opts[0].Label, "фикс оплаты") {
		t.Fatalf("activeOptions did not render session name: %+v", opts)
	}

	m.board = true
	view := m.View()
	if !strings.Contains(view, "фикс оплаты") {
		t.Fatalf("board view missing custom session name:\n%s", view)
	}

	// Pressing 'e' in board opens rename modal prefilled with current session name.
	m.boardKey(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'e'}})
	if m.modal == nil || m.modal.kind != "rename" || m.modal.input != "фикс оплаты" {
		t.Fatalf("expected rename modal prefilled, got %+v", m.modal)
	}
}
