package workspace

import (
	"testing"

	"github.com/charmbracelet/x/vt"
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
