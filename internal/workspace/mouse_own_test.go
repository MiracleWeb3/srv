package workspace

import (
	"encoding/base64"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
)

func mousePane(t *testing.T) (*engine, *pane) {
	t.Helper()
	const w, h = 60, 12
	p := &pane{id: 1, area: rect{0, topBarHeight, w, h}, vt: vt.NewEmulator(w, h), modes: map[int]bool{1002: true, 1006: true}, input: make(chan []byte, 64)}
	p.configureVT(func(any) {})
	var sb strings.Builder
	for i := 0; i < 40; i++ {
		fmt.Fprintf(&sb, "row %03d\r\n", i)
	}
	p.writeOutput([]byte(sb.String()), false)
	m := &engine{width: w, height: h + topBarHeight, tabs: []*tab{{panes: []*pane{p}}}, clipRequests: make(chan clipRequest, 4), copyOnSelect: true}
	m.layout()
	return m, p
}

// An agent that reads the mouse (Claude Code, Agy) owns plain drags: srv must
// forward press, motion (even into the top bar for edge autoscroll), wheel,
// and release without painting a conflicting local selection or overwriting
// the agent's OSC 52 copy with a truncated screen slice.
func TestDragGoesToAgentWithoutConflictingLocalSelection(t *testing.T) {
	m, p := mousePane(t)
	m.mouse(0, 2, 5+topBarHeight, false)
	// Drag up into row 1 of the two-row tab bar (y < topBarHeight) and wheel-scroll.
	m.mouse(32, 10, 1, false)
	m.mouse(64, 10, 1, false)
	m.mouse(0, 10, 1, true)

	if m.selection != nil {
		t.Fatalf("srv created a conflicting local selection %+v during an agent drag", m.selection)
	}
	if m.agentDrag != 0 {
		t.Fatalf("agentDrag did not clear on release: %d", m.agentDrag)
	}
	got := string(collect(p))
	for _, want := range []string{"\x1b[<0;3;6M", "\x1b[<32;11;1M", "\x1b[<64;11;1M", "\x1b[<0;11;1m"} {
		if !strings.Contains(got, want) {
			t.Fatalf("missing %q in forwarded agent mouse stream %q", want, got)
		}
	}
	select {
	case r := <-m.clipRequests:
		t.Fatalf("srv copied a local screen slice %q instead of waiting for agent OSC 52", r.text)
	default:
	}

	// When the agent emits OSC 52 for the full scrolled selection, srv copies it
	// and keeps it available for the copy button / Ctrl+Shift+C.
	full := "плохо: scrolled off top\nШаг 6.\n- Ослабить\nШаг 4."
	p.writeOutput([]byte("\x1b]52;c;"+base64.StdEncoding.EncodeToString([]byte(full))+"\x07"), false)
	if text := p.takeCopy(); text != full {
		t.Fatalf("agent OSC 52 = %q, want %q", text, full)
	}
	m.copySelection()
	select {
	case r := <-m.clipRequests:
		if r.text != full {
			t.Fatalf("copySelection() = %q, want %q", r.text, full)
		}
	default:
		t.Fatal("copySelection() did not copy agent's OSC 52 selection")
	}
}

func TestShiftDragSelectsLocally(t *testing.T) {
	m, _ := mousePane(t)
	m.mouse(4, 1, 3+topBarHeight-1, false)
	m.mouse(36, 50, 6+topBarHeight-1, false)
	m.mouse(4, 50, 6+topBarHeight-1, true)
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

// A local (Shift+drag) selection must survive ED 3 scrollback clears.
func TestLocalShiftDragSurvivesScrollbackClear(t *testing.T) {
	m, p := mousePane(t)
	draw := func() {
		shift := p.writeOutput([]byte("\x1b[?2026h\x1b[H\x1b[2J\x1b[3JSelectThis line\r\nSecond line here\r\n\x1b[?2026l"), m.selection != nil && m.selection.dragging)
		if m.selection != nil && shift != 0 {
			m.selection.start.Y += shift
			m.selection.end.Y += shift
		}
	}
	draw()
	m.mouse(4, 1, topBarHeight, false)
	draw()
	m.mouse(36, 30, topBarHeight+1, false)
	if m.selection == nil {
		t.Fatal("clear dropped the local drag")
	}
	draw()
	m.mouse(4, 30, topBarHeight+1, true)
	if got := m.selected(); !strings.Contains(got, "Second line here") {
		t.Fatalf("selected %q, want the dragged text", got)
	}
}

// Rapid wheel bursts on a remote mouse-tracked pane send the first tick
// immediately and coalesce subsequent ticks into a single write so the remote
// agent renders one scroll jump instead of one full-screen frame per tick.
func TestRemoteWheelBurstCoalescesIntoSingleWrite(t *testing.T) {
	m, p := mousePane(t)
	p.spec.Host = "srv1"

	m.mouse(64, 10, topBarHeight+2, false)
	first := string(collect(p))
	if first != "\x1b[<64;11;3M" {
		t.Fatalf("first wheel tick = %q, want immediate single sequence", first)
	}

	// Next 5 ticks within the coalesce window buffer without writing yet.
	for range 5 {
		m.mouse(64, 10, topBarHeight+2, false)
	}
	if got := string(collect(p)); got != "" {
		t.Fatalf("coalesced ticks leaked early: %q", got)
	}
	if m.wheel.count != 5 {
		t.Fatalf("wheel.count = %d, want 5", m.wheel.count)
	}

	// Flush emits all 5 ticks in a single PTY write.
	m.flushWheel(time.Now().Add(wheelCoalesceGap))
	var chunks []string
	for {
		select {
		case b := <-p.input:
			chunks = append(chunks, string(b))
		default:
			goto done
		}
	}
done:
	if len(chunks) != 1 || chunks[0] != strings.Repeat("\x1b[<64;11;3M", 5) {
		t.Fatalf("flushed chunks = %q, want 1 coalesced write of 5 ticks", chunks)
	}
}
