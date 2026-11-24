package workspace

import (
	"fmt"
	"testing"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/terminal"
)

func TestSplitKeys(t *testing.T) {
	p := &pane{input: make(chan []byte, 8), spec: terminal.Spec{Agent: "JCode"}}
	m := &engine{tabs: []*tab{{panes: []*pane{p}}}}
	for _, tc := range []struct{ input, want string }{
		{"\x03", "\x03"}, {"\x1b[99;5u", "\x03"}, {"\x1b[27;5;67~", "\x03"},
		{"\x1b[13;2u", "\x1b\r"}, {"\x1b[13;5u", "\x1b\r"}, {"\x1b[27;2;13~", "\x1b\r"}, {"\x1b[27;5;13~", "\x1b\r"},
		{"\x1b[13;5:3u", ""}, {"\x1b[99;5:3u", ""},
		{"\x1b[67;6u", ""}, {"\x1b[99;6u", ""}, {"\x1b[27;6;67~", ""}, {"\x1b[27;6;99~", ""},
		{"\x1b[97;2u", "\x1b[97;2u"}, {"C", "C"},
		{"\x1b[200~\x1b[13;2u\x1b[201~", "\x1b[13;2u"},
	} {
		t.Run(fmt.Sprintf("%q", tc.input), func(t *testing.T) {
			for i := range len(tc.input) {
				m.keys.Feed([]byte(tc.input[i:i+1]), m.key)
			}
			var got string
			for len(p.input) > 0 {
				got += string(<-p.input)
			}
			if got != tc.want {
				t.Fatalf("sent %q, want %q", got, tc.want)
			}
		})
	}
}

func TestClientDetachKeysDoNotReachPane(t *testing.T) {
	for _, sequence := range []string{"\x11", "\x1bd", "\x1b[113;5u", "\x1b[27;5;81~"} {
		p := &pane{input: make(chan []byte, 1)}
		m := &engine{tabs: []*tab{{panes: []*pane{p}}}}
		m.keys.Feed([]byte(sequence), m.key)
		if !m.quit || len(p.input) != 0 {
			t.Fatalf("%q did not detach the client independently of its pane", sequence)
		}
	}
}

func TestPasteKeysRouteThroughSystemClipboard(t *testing.T) {
	for _, key := range []string{"\x16", "\x1b[118;5u", "\x1b[86;6u", "\x1b[1084;5u", "\x1b[27;6;118~"} {
		p := &pane{id: 8, input: make(chan []byte, 1)}
		m := &engine{tabs: []*tab{{panes: []*pane{p}}}, clipRequests: make(chan clipRequest, 1)}
		m.keys.Feed([]byte(key), m.key)
		select {
		case request := <-m.clipRequests:
			if request.pane != p.id || len(p.input) != 0 {
				t.Fatalf("%q did not target the focused pane", key)
			}
		default:
			t.Fatalf("%q was not handled as paste", key)
		}
	}
}

func TestOSCColorsAndScreenSelection(t *testing.T) {
	p := &pane{id: 1, area: rect{w: 12, h: 3, y: 1}, vt: vt.NewEmulator(12, 3)}
	m := &engine{tabs: []*tab{{panes: []*pane{p}}}}
	m.key([]byte("\x1b]11;rgb:2000/3000/4000\x07"), false)
	m.key([]byte("\x1b]10;rgb:ffff/ffff/ffff\x1b\\"), false)
	if m.palette.bg == nil || m.palette.fg == nil || m.palette.shade(.06) == nil {
		t.Fatal("missing terminal palette")
	}
	p.vt.WriteString("界x\r\nalpha")
	m.selection = &selection{pane: 1, start: p.selectionPoint(1, 1), end: p.selectionPoint(4, 2)}
	if text := m.selected(); text != "界x\nalpha" {
		t.Fatalf("selection: %q", text)
	}
}

func TestWizardToggleAltPAndPassThroughAltS(t *testing.T) {
	newEngine := func() (*engine, *pane) {
		p := &pane{id: 1, input: make(chan []byte, 8), halted: make(chan struct{}), vt: vt.NewEmulator(80, 20), modes: map[int]bool{}}
		w := &pane{id: 9, vt: vt.NewEmulator(80, 20), modes: map[int]bool{}, stopped: true, halted: make(chan struct{}), area: rect{0, 1, 80, 20}}
		m := &engine{width: 100, height: 28, tabs: []*tab{{panes: []*pane{p}}}, wizard: w}
		return m, p
	}

	// Alt+S must pass straight through to the active pane (for agy swarm board) and NOT toggle wizard.
	for _, seq := range []string{"\x1bs", "\x1b[115;3u"} {
		m, p := newEngine()
		m.keys.Feed([]byte(seq), m.key)
		if m.showWizard {
			t.Fatalf("%q toggled wizard; Alt+S must pass through to pane", seq)
		}
		if len(p.input) != 1 {
			t.Fatalf("%q did not reach active pane (queue=%d)", seq, len(p.input))
		}
		if got := string(<-p.input); got != seq {
			t.Fatalf("pane received %q, want %q", got, seq)
		}
	}

	// Alt+P must toggle the wizard open and closed without leaking bytes to the active pane.
	for _, seq := range []string{"\x1bp", "\x1b[112;3u"} {
		m, p := newEngine()
		m.keys.Feed([]byte(seq), m.key)
		if !m.showWizard {
			t.Fatalf("%q did not open wizard", seq)
		}
		if len(p.input) != 0 {
			t.Fatalf("%q leaked input to active pane", seq)
		}
		m.keys.Feed([]byte(seq), m.key)
		if m.showWizard {
			t.Fatalf("second %q did not close wizard", seq)
		}
	}
}
