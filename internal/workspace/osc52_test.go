package workspace

import (
	"encoding/base64"
	"testing"

	"github.com/charmbracelet/x/vt"
)

// A child's OSC 52 write must be decoded and copied by srv, while queries (?)
// and background panes must not touch the clipboard.
func TestChildOSC52CopiesToClipboard(t *testing.T) {
	text := "плохо: line 1\n- Ослабить _EVERYDAY_ANCHOR\nШаг 4."
	seq := "\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte(text)) + "\x07"

	p := &pane{id: 1, area: rect{0, topBarHeight, 60, 12}, vt: vt.NewEmulator(60, 12), modes: map[int]bool{}}
	p.configureVT(func(any) {})
	m := &engine{
		width: 60, height: 12 + topBarHeight,
		tabs:         []*tab{{panes: []*pane{p}}},
		clipRequests: make(chan clipRequest, 4),
	}

	p.writeOutput([]byte("text"+seq+"more"), false)
	if got := p.takeCopy(); got != text {
		t.Fatalf("takeCopy() = %q, want %q", got, text)
	}
	if p.takeCopy() != "" {
		t.Fatal("takeCopy() did not clear pending copy")
	}

	// Copy button / Ctrl+Shift+C reuses the agent's latest OSC 52 copy.
	m.copySelection()
	select {
	case r := <-m.clipRequests:
		if r.text != text {
			t.Fatalf("copySelection() = %q, want %q", r.text, text)
		}
	default:
		t.Fatal("copySelection() did not queue the agent's OSC 52 text")
	}

	// Queries must be ignored and must not clear or trigger clipboard writes.
	p.writeOutput([]byte("\x1b]52;c;?\x07"), false)
	if got := p.takeCopy(); got != "" {
		t.Fatalf("OSC 52 query produced clipboard write %q", got)
	}
}
