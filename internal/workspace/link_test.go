package workspace

import (
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
)

func TestPaneLinkAtPlainWrappedAndOSC8(t *testing.T) {
	w, h := 30, 8
	p := &pane{
		id:    1,
		area:  rect{x: 0, y: topBarHeight, w: w, h: h},
		vt:    vt.NewEmulator(w, h),
		modes: map[int]bool{1002: true, 1006: true},
	}
	defer p.vt.Close()

	// Line 0: plain URL with trailing punctuation.
	// Line 1-2: soft-wrapped URL across 30-column boundary.
	// Line 3: OSC 8 hyperlink with custom label.
	// Line 4: unsafe file:// OSC 8 hyperlink.
	p.vt.WriteString(
		"see https://example.com/a(1).\r\n" +
			"go https://very-long-domain.example.com/path/to/page\r\n" +
			"\x1b]8;;https://docs.example.org/guide\x07Open Docs\x1b]8;;\x07\r\n" +
			"\x1b]8;;file:///etc/passwd\x07secret\x1b]8;;\x07",
	)

	// Click inside plain URL on line 0.
	if got := p.linkAt(8, topBarHeight+0); got != "https://example.com/a(1)" {
		t.Fatalf("plain linkAt = %q, want https://example.com/a(1)", got)
	}
	// Click outside URL on line 0.
	if got := p.linkAt(0, topBarHeight+0); got != "" {
		t.Fatalf("non-link plain = %q, want empty", got)
	}

	// Click on first half and wrapped second half of long URL (lines 1 and 2).
	wantWrapped := "https://very-long-domain.example.com/path/to/page"
	if got := p.linkAt(10, topBarHeight+1); got != wantWrapped {
		t.Fatalf("wrapped line1 linkAt = %q, want %q", got, wantWrapped)
	}
	if got := p.linkAt(5, topBarHeight+2); got != wantWrapped {
		t.Fatalf("wrapped line2 linkAt = %q, want %q", got, wantWrapped)
	}

	// Click on OSC 8 link label on line 3.
	if got := p.linkAt(2, topBarHeight+3); got != "https://docs.example.org/guide" {
		t.Fatalf("osc8 linkAt = %q, want https://docs.example.org/guide", got)
	}

	// Unsafe file:// scheme must be rejected.
	if got := p.linkAt(2, topBarHeight+4); got != "" {
		t.Fatalf("file:// linkAt = %q, want empty", got)
	}

	// Ctrl+Click in engine.mouse must open link even with agent mouse tracking enabled.
	opened := make(chan string, 1)
	m := &engine{
		width:  w,
		height: h + topBarHeight,
		tabs:   []*tab{{id: 1, panes: []*pane{p}}},
		events: make(chan any, 4),
		done:   make(chan struct{}),
		openURLFn: func(u string) error {
			opened <- u
			return nil
		},
	}
	defer close(m.done)

	// SGR button 16 = Ctrl + Left button press.
	m.mouse(16, 8, topBarHeight+0, false)
	m.mouse(16, 8, topBarHeight+0, true)

	select {
	case got := <-opened:
		if got != "https://example.com/a(1)" {
			t.Fatalf("Ctrl+Click opened %q, want https://example.com/a(1)", got)
		}
	case <-time.After(time.Second):
		t.Fatal("timed out waiting for Ctrl+Click openURLFn")
	}
	if m.selection != nil {
		t.Fatal("Ctrl+Click should not start a selection")
	}
}
