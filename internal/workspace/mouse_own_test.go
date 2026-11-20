package workspace

import (
	"fmt"
	"strings"
	"testing"

	"github.com/charmbracelet/x/vt"
)

func mousePane(t *testing.T) (*engine, *pane) {
	t.Helper()
	const w, h = 60, 12
	p := &pane{id: 1, area: rect{0, 1, w, h}, vt: vt.NewEmulator(w, h), modes: map[int]bool{1002: true, 1006: true}, input: make(chan []byte, 64)}
	var sb strings.Builder
	for i := 0; i < 40; i++ {
		fmt.Fprintf(&sb, "row %03d\r\n", i)
	}
	p.writeOutput([]byte(sb.String()), false)
	m := &engine{width: w, height: h + 1, tabs: []*tab{{panes: []*pane{p}}}, clipRequests: make(chan clipRequest, 4), copyOnSelect: true}
	m.layout()
	return m, p
}

// An agent that reads the mouse (Claude Code) keeps its drag, and srv copies
// the same range so its own copy button and selection work.
func TestDragIsForwardedAndCopiedLocally(t *testing.T) {
	m, p := mousePane(t)
	m.mouse(0, 1, 3, false)
	m.mouse(32, 30, 6, false)
	m.mouse(0, 30, 6, true)
	if got := string(collect(p)); !strings.Contains(got, "\x1b[<0;2;3M") {
		t.Fatalf("drag was not forwarded: %q", got)
	}
	select {
	case r := <-m.clipRequests:
		if r.text == "" {
			t.Fatal("copied empty text")
		}
	default:
		t.Fatalf("nothing copied; sel=%+v", m.selection)
	}
}

func TestShiftDragSelectsLocally(t *testing.T) {
	m, _ := mousePane(t)
	m.mouse(4, 1, 3, false)
	m.mouse(36, 50, 6, false)
	m.mouse(4, 50, 6, true)
	select {
	case r := <-m.clipRequests:
		if r.text == "" {
			t.Fatal("copied empty text")
		}
	default:
		t.Fatalf("shift+drag copied nothing; sel=%+v", m.selection)
	}
}

func collect(p *pane) []byte {
	var out []byte
	for {
		select {
		case b := <-p.input:
			out = append(out, b...)
		default:
			return out
		}
	}
}
