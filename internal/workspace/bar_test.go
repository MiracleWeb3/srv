package workspace

import (
	"fmt"
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

// Each tab and its close button need their own hit slot, or the strip is
// unclickable; the controls live on row 0 and the tabs on row 1.
func TestBarGivesEveryTabAClickableSlot(t *testing.T) {
	p := &pane{id: 1, vt: vt.NewEmulator(80, 10), modes: map[int]bool{}, stopped: true}
	m := &engine{width: 100, height: 12, tabs: []*tab{
		{panes: []*pane{p}, name: "parserx · claude"},
		{panes: []*pane{p}, name: "second"},
	}}
	m.layout()
	m.renderFrame()
	for i := range m.tabs {
		var tab, close bool
		for _, h := range m.hit {
			if h.index != i || h.y != 1 {
				continue
			}
			tab = tab || h.action == "tab"
			close = close || h.action == "close"
		}
		if !tab || !close {
			t.Fatalf("tab %d: tab=%v close=%v in %+v", i, tab, close, m.hit)
		}
	}
	if len(m.hit) > 0 && m.hit[0].y != 0 {
		t.Fatal("the first control moved off row 0")
	}
}

// Ctrl+Shift+W closes the pane under focus; the agent's own Ctrl+Shift+W only
// reaches it when srv lets the key through.
func TestCtrlShiftWClosesPane(t *testing.T) {
	p := &pane{id: 1, area: rect{0, topBarHeight, 20, 3}, vt: vt.NewEmulator(20, 3), input: make(chan []byte, 8), modes: map[int]bool{}, halted: make(chan struct{}), file: &lingeringPane{closed: make(chan struct{})}}
	m := &engine{width: 20, height: 6, tabs: []*tab{{panes: []*pane{p}}}, clipRequests: make(chan clipRequest, 4)}
	m.layout()
	m.key([]byte("\x1b[87;6u"), false)
	if !p.stopped {
		t.Fatal("Ctrl+Shift+W did not close the pane")
	}
}

func TestNewTabButtonForcesNewTabAndWorksAcrossWizardModes(t *testing.T) {
	p1 := &pane{id: 1, stopped: true, vt: vt.NewEmulator(80, 10), modes: map[int]bool{}, spec: terminal.Spec{SessionID: "sess-1", Title: "srv1 · Agy"}}
	m := &engine{
		width:  100,
		height: 12,
		bin:    "/bin/true",
		events: make(chan any, 16),
		done:   make(chan struct{}),
		tabs:   []*tab{{id: 1, panes: []*pane{p1}}},
	}
	defer close(m.done)
	m.layout()
	m.renderFrame()

	var plus *target
	for i := range m.hit {
		if m.hit[i].action == "new" {
			plus = &m.hit[i]
			break
		}
	}
	if plus == nil {
		t.Fatalf("missing new-tab button in %+v", m.hit)
	}
	click := func(x, y int) {
		m.key([]byte(fmt.Sprintf("\x1b[<0;%d;%dM", x+1, y+1)), false)
	}

	// Simulate an already-open grid/wizard before clicking ＋.
	m.wizard = &pane{id: 9, stopped: true, vt: vt.NewEmulator(80, 10), modes: map[int]bool{}, area: rect{0, 1, 80, 10}}
	m.showWizard = true
	m.gridWizard = true

	// Clicking ＋ while another wizard is open switches into new-tab mode
	// instead of being ignored.
	click(plus.x, plus.y)
	if !m.showWizard || !m.newTab || m.gridWizard {
		t.Fatalf("expected new-tab wizard, got show=%v newTab=%v grid=%v", m.showWizard, m.newTab, m.gridWizard)
	}
	if m.wizard != nil {
		defer m.wizard.stop()
	}

	// A launch arriving from that wizard must open a second tab even when the
	// caller asks for Replace/Split (e.g. selecting a managed session).
	reply := m.handle(terminal.Request{
		Op:      "launch",
		Replace: true,
		Split:   true,
		Specs:   []terminal.Spec{{Title: "srv1 · Shell", Args: []string{"/bin/sh", "-c", "sleep 1"}}},
	})
	if reply.Error != "" {
		t.Fatalf("launch failed: %s", reply.Error)
	}
	if len(m.tabs) != 2 || m.current != 1 || len(m.tabs[0].panes) != 1 || m.newTab || m.showWizard {
		t.Fatalf("expected 2 tabs and reset state, got tabs=%d current=%d tab0Panes=%d newTab=%v show=%v",
			len(m.tabs), m.current, len(m.tabs[0].panes), m.newTab, m.showWizard)
	}
	m.tabs[1].panes[0].stop()
}
