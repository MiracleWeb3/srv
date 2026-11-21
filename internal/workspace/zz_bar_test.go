package workspace

import (
	"strings"
	"testing"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
)

func TestBarRender(t *testing.T) {
	p := &pane{id: 1, vt: vt.NewEmulator(80, 10), modes: map[int]bool{}, stopped: true}
	m := &engine{width: 100, height: 12, tabs: []*tab{{panes: []*pane{p}, name: "parserx · claude"}, {panes: []*pane{p}, name: "second"}}}
	m.layout()
	m.renderFrame()
	for y := 0; y < topBarHeight; y++ {
		var b strings.Builder
		for _, c := range m.front[y] {
			b.WriteString(c.Content)
		}
		t.Logf("%d |%s|", y, ansi.Strip(b.String()))
	}
	for _, h := range m.hit {
		t.Logf("hit y=%d x=%d-%d %s %d", h.y, h.x, h.end, h.action, h.index)
	}
}
