package workspace

import (
	"testing"

	"github.com/charmbracelet/x/vt"
)

// A child's OSC 52 write must reach the host terminal, not die inside the VT.
func TestChildOSC52ReachesHost(t *testing.T) {
	p := &pane{id: 1, vt: vt.NewEmulator(40, 4), modes: map[int]bool{}}
	var got []any
	p.configureVT(func(v any) { got = append(got, v) })
	p.vt.WriteString("text\x1b]52;c;QUJD\x07more")
	for _, v := range got {
		if s, ok := v.(osc52); ok {
			if string(s) != "\x1b]52;c;QUJD\x07" {
				t.Fatalf("forwarded %q", s)
			}
			return
		}
	}
	t.Fatalf("OSC 52 was swallowed; events=%v", got)
}
