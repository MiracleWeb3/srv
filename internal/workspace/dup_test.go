package workspace

import (
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

// Attaching the session a pane already shows must not spawn a second viewer.
func TestReplaceSameSessionIsNoop(t *testing.T) {
	const id = "0123456789abcdef0123456789abcdef"
	p := &pane{id: 7, stopped: true, vt: vt.NewEmulator(20, 4), spec: terminal.Spec{SessionID: id}}
	m := &engine{width: 20, height: 5, tabs: []*tab{{panes: []*pane{p}}}}
	got, err := m.open([]terminal.Spec{{SessionID: id}}, false, true, 0)
	if err != nil || got != 7 || len(m.tabs[0].panes) != 1 {
		t.Fatalf("open = %d, %v; panes=%d", got, err, len(m.tabs[0].panes))
	}
}
