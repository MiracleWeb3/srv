package workspace

import (
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

// A split must show which pane has focus: the focus side of the divider keeps
// its host colour, the other side fades.
func TestActivePaneDividerFollowsFocus(t *testing.T) {
	panes := make([]*pane, 2)
	for i := range panes {
		panes[i] = &pane{id: i + 1, stopped: true, vt: vt.NewEmulator(20, 4), spec: terminal.Spec{Color: "#b4befe"}}
	}
	m := &engine{width: 41, height: 6, tabs: []*tab{{panes: panes}}}
	divider := func() (fg any, faint bool) {
		m.layout()
		m.renderFrame()
		c := m.front[topBarHeight][20]
		if c.Content != "│" {
			t.Fatalf("no divider at 20: %q", c.Content)
		}
		return c.Style.Fg, c.Style.Attrs&2 != 0
	}
	if fg, faint := divider(); fg == nil || faint {
		t.Fatalf("active pane's divider is not highlighted: fg=%v faint=%v", fg, faint)
	}
	m.tabs[0].selected = 1
	if fg, faint := divider(); fg != nil || !faint {
		t.Fatalf("inactive pane's divider is still highlighted: fg=%v faint=%v", fg, faint)
	}
}
