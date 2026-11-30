package workspace

import (
	"fmt"
	"strings"
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

func BenchmarkWorkspaceTyping(b *testing.B) {
	for _, count := range []int{1, 4, 6} {
		b.Run(fmt.Sprintf("%d-panes", count), func(b *testing.B) {
			m := &engine{width: 267, height: 49}
			t := &tab{panes: make([]*pane, count)}
			m.tabs = []*tab{t}
			for i := range t.panes {
				p := &pane{id: i + 1, stopped: true, spec: terminal.Spec{Title: "project · claude"}, vt: vt.NewEmulator(267, 48)}
				t.panes[i] = p
			}
			m.layout()
			for _, p := range t.panes {
				line := "\x1b[38;2;204;190;155m" + strings.Repeat("code · build result  ", p.area.w/20) + "\x1b[0m\r\n"
				p.vt.WriteString(strings.Repeat(line, p.area.h-1))
			}
			m.renderFrame()
			p := t.active()
			b.ReportAllocs()
			b.ResetTimer()
			for i := 0; i < b.N; i++ {
				p.vt.SetCell(0, p.area.h-1, nil)
				p.vt.WriteString("\x1b[999;1H" + string(rune('a'+i%26)))
				m.renderFrame()
			}
		})
	}
}
