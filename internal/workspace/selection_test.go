package workspace

import (
	"fmt"
	"strings"
	"testing"
	"time"

	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/vt"
)

func TestTypingReleasesSelectionAndReturnsToLatestOutput(t *testing.T) {
	p := &pane{id: 1, scroll: 12}
	m := &engine{selection: &selection{pane: p.id, text: "copied"}}
	m.scrollToInput(p)
	if p.scroll != 0 || m.selection != nil || !m.dirty {
		t.Fatal("selected history still pins the viewport after typing")
	}
}

func TestCopyOutputUsesWholeRetainedHistory(t *testing.T) {
	p := &pane{vt: vt.NewEmulator(40, 4)}
	p.vt.SetScrollbackSize(scrollbackLines)
	var input strings.Builder
	for i := 0; i < 5100; i++ {
		fmt.Fprintf(&input, "│ \x1b[32mrow %04d 界\x1b[0m │\r\n", i)
	}
	input.WriteString("╰────────╯\r\n    echo 'last line'\r\n")
	p.writeOutput([]byte(input.String()), false)
	if n := p.vt.ScrollbackLen(); n != scrollbackLines {
		t.Fatalf("kept %d history rows", n)
	}
	out := p.outputText()
	if !strings.Contains(out, "row 0100 界") || !strings.HasSuffix(out, "    echo 'last line'") ||
		strings.ContainsAny(out, "\x1b│╰─╯") || strings.Contains(out, "row 0000") {
		t.Fatalf("copy lost history, Unicode or indentation, or included framing")
	}
}

func TestCopyButtonOnlyCopiesSelection(t *testing.T) {
	p := &pane{id: 1, area: rect{0, 1, 100, 5}, vt: vt.NewEmulator(100, 5)}
	p.vt.WriteString("selected fragment\r\nother output")
	m := &engine{
		width: 100, height: 6,
		tabs:         []*tab{{panes: []*pane{p}}},
		clipRequests: make(chan clipRequest, 1),
	}
	m.renderFrame()
	for _, hit := range m.hit {
		if hit.action != "copy-selection" {
			continue
		}
		m.mouse(0, hit.x, 0, false)
		if len(m.clipRequests) != 0 || m.message != "Select text with the mouse first" {
			t.Fatal("the copy button sent text without a selection")
		}
		m.selection = &selection{pane: p.id, start: uv.Pos(0, 0), end: uv.Pos(7, 0)}
		m.mouse(0, hit.x, 0, false)
		select {
		case r := <-m.clipRequests:
			if r.text != "selected" {
				t.Fatalf("copied %q instead of the selected text", r.text)
			}
		default:
			t.Fatal("the copy button did not send the selection")
		}
		return
	}
	t.Fatal("the copy button is missing")
}

func TestDragSelectionScrollsAcrossViewport(t *testing.T) {
	p := &pane{id: 1, area: rect{4, 3, 20, 4}, vt: vt.NewEmulator(20, 4)}
	for i := 0; i < 21; i++ {
		p.writeOutput([]byte(fmt.Sprintf("row %02d\r\n", i)), false)
	}
	m := &engine{width: 100, height: 24, tabs: []*tab{{panes: []*pane{p}}}}
	m.mouse(0, 9, 5, false)
	s := m.selection
	start := s.start
	m.mouse(32, 4, 2, false)
	for i := 0; i < 4; i++ {
		m.scrollSelection(s.nextScroll)
	}
	if p.scroll != 8 || s.end.Y >= start.Y || s.start != start {
		t.Fatalf("upward scroll=%d start=%+v end=%+v", p.scroll, s.start, s.end)
	}
	if got := m.selected(); !strings.HasPrefix(got, "row 10\n") || !strings.HasSuffix(got, "row 20") || strings.Count(got, "\n") <= p.area.h {
		t.Fatalf("selection did not cross the viewport: %q", got)
	}
	top := p.viewportStart()
	p.writeOutput([]byte("while dragging\r\n"), true)
	m.View()
	if p.viewportStart() != top || s.start != start {
		t.Fatal("output/redraw moved the selection")
	}

	m.mouse(32, 9, 7, false)
	m.scrollSelection(s.nextScroll)
	if p.scroll != 7 || s.end.Y < top+p.area.h {
		t.Fatalf("downward scroll=%d end=%+v", p.scroll, s.end)
	}
	m.mouse(0, 9, 7, true)
	scroll := p.scroll
	m.scrollSelection(time.Now().Add(time.Second))
	if s.dragging || p.scroll != scroll {
		t.Fatal("release did not stop autoscroll")
	}
}

func TestScrolledViewportWhenHistoryIsFull(t *testing.T) {
	p := &pane{vt: vt.NewEmulator(20, 2), scroll: 10}
	p.vt.SetScrollbackSize(scrollbackLines)
	for i := 0; i < scrollbackLines; i++ {
		p.vt.Scrollback().Push(nil)
	}
	top := p.viewportStart()
	p.writeOutput([]byte("1\r\n2\r\n3\r\n"), false)
	if p.historyBase != 2 || p.scroll != 12 || p.viewportStart() != top {
		t.Fatalf("viewport jumped when the ring wrapped: base=%d scroll=%d", p.historyBase, p.scroll)
	}
}

func TestCtrlWheelIsNotSentToPTYOrUsedForHistory(t *testing.T) {
	p := &pane{area: rect{0, topBarHeight, 20, 3}, vt: vt.NewEmulator(20, 3), input: make(chan []byte, 2), modes: map[int]bool{1000: true, 1006: true}}
	m := &engine{tabs: []*tab{{panes: []*pane{p}}}}
	p.writeOutput([]byte("1\r\n2\r\n3\r\n"), false)
	m.key([]byte("\x1b[<80;2;4M"), false)
	if len(p.input) != 0 {
		t.Fatal("Ctrl+wheel reached the child")
	}
	p.modes = nil
	m.key([]byte("\x1b[<80;2;4M"), false)
	if p.scroll != 0 {
		t.Fatal("Ctrl+wheel scrolled the mux")
	}
	m.key([]byte("\x1b[<64;2;4M"), false)
	if p.scroll == 0 {
		t.Fatal("ordinary wheel was ignored")
	}
}
