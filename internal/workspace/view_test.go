package workspace

import (
	"fmt"
	"strings"
	"testing"

	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/ptyio"
)

func TestViewportRowsAndResize(t *testing.T) {
	m := &engine{width: 80, height: 24}
	for _, size := range []ptyio.Size{{Cols: 80, Rows: 24}, {Cols: 52, Rows: 13}, {Cols: 52, Rows: 7}, {Cols: 19, Rows: 1}} {
		m.resizeViewport(size)
		view := m.View()
		lines := strings.Split(view, "\n")
		if len(lines) != size.Rows || strings.HasSuffix(view, "\n") {
			t.Fatalf("%+v: got %d lines, trailing newline %v", size, len(lines), strings.HasSuffix(view, "\n"))
		}
		for i, line := range lines {
			if width := ansi.StringWidth(line); width > size.Cols {
				t.Fatalf("%+v row %d: rendered to %d columns", size, i, width)
			}
		}
		first := m.renderFrame()
		if !strings.Contains(first, "\x1b[H\x1b[2J") || strings.Contains(first, fmt.Sprintf("\x1b[%d;1H", size.Rows+1)) || strings.Contains(first, "\n") {
			t.Fatalf("%+v: invalid draw after resize", size)
		}
		if strings.Contains(m.renderFrame(), "\x1b[H\x1b[2J") {
			t.Fatalf("%+v: duplicate screen clear", size)
		}
	}
}

func TestFrameOnlyUpdatesChangedCells(t *testing.T) {
	m := &engine{width: 24, height: 5}
	screen := vt.NewEmulator(24, 5)
	p := &pane{vt: vt.NewEmulator(24, 4), area: rect{0, 1, 24, 4}}
	m.tabs = []*tab{{panes: []*pane{p}}}
	p.vt.WriteString("xx界untouched")
	screen.WriteString(m.renderFrame())
	if got := m.renderFrame(); got != "" {
		t.Fatalf("unchanged frame sent %q", got)
	}
	p.vt.SetCell(2, 0, uv.NewCell(ansi.GraphemeWidth, "z"))
	diff := m.renderFrame()
	if strings.Contains(diff, "untouched") {
		t.Fatalf("unchanged suffix was repainted: %q", diff)
	}
	screen.WriteString(diff)
	if got := screen.CellAt(2, 1).Content + screen.CellAt(3, 1).Content + screen.CellAt(4, 1).Content; got != "z u" {
		t.Fatalf("replacing a wide glyph produced %q", got)
	}
}

func TestIdleMouseMotionDoesNotScheduleRedraw(t *testing.T) {
	m := &engine{width: 100, height: 30}
	m.key([]byte("\x1b[<35;8;4M"), false)
	if m.dirty {
		t.Fatal("moving the mouse over an unchanged screen requested a frame")
	}
}
