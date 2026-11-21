package workspace

import (
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

// A split must show which pane has focus. The focused pane keeps a bright
// edge and full-brightness text; the other one is dimmed whole, which reads
// even where the terminal has no colour.
func TestActivePaneDividerFollowsFocus(t *testing.T) {
	panes := make([]*pane, 2)
	for i := range panes {
		panes[i] = &pane{id: i + 1, stopped: true, vt: vt.NewEmulator(20, 4), spec: terminal.Spec{Color: "#b4befe"}}
		panes[i].vt.WriteString("mark")
	}
	m := &engine{width: 41, height: 6, tabs: []*tab{{panes: panes}}}
	focus := func() (dimFirst, dimSecond, edge bool) {
		m.layout()
		m.renderFrame()
		if c := m.front[topBarHeight][20]; c.Content != "│" {
			t.Fatalf("no divider at 20: %q", c.Content)
		}
		edge = m.front[topBarHeight][20].Style.Fg != nil
		return m.front[topBarHeight][0].Style.Attrs&2 != 0, m.front[topBarHeight][22].Style.Attrs&2 != 0, edge
	}
	if first, second, edge := focus(); first || !second || !edge {
		t.Fatalf("first pane is not the clear focus: dimmed=%v/%v edge=%v", first, second, edge)
	}
	m.tabs[0].selected = 1
	if first, second, edge := focus(); !first || second || !edge {
		t.Fatalf("focus did not follow to the second pane: dimmed=%v/%v edge=%v", first, second, edge)
	}
}
