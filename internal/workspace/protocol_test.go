package workspace

import (
	"bytes"
	"fmt"
	"io"
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
)

// Feed the same stream in single-byte chunks as well as complete PTY reads.
// A query reply is read through the emulator pipe used by the real child.
func TestTerminalModes(t *testing.T) {
	for _, chunk := range []int{1, 4096} {
		t.Run(fmt.Sprint(chunk), func(t *testing.T) {
			p := &pane{vt: vt.NewEmulator(24, 3), modes: map[int]bool{}, input: make(chan []byte, 4), area: rect{w: 24, h: 3}}
			p.configureVT(func(any) {})
			defer p.endFrame()
			write := func(s string) {
				for len(s) > 0 {
					n := min(chunk, len(s))
					p.vt.WriteString(s[:n])
					s = s[n:]
				}
			}
			reply := func(q, want string) {
				t.Helper()
				done := make(chan string, 1)
				go func() {
					buf := make([]byte, len(want))
					_, e := io.ReadFull(p.vt, buf)
					if e != nil {
						done <- e.Error()
					} else {
						done <- string(buf)
					}
				}()
				write(q)
				select {
				case got := <-done:
					if got != want {
						t.Fatalf("%q: got %q, want %q", q, got, want)
					}
				case <-time.After(time.Second):
					t.Fatalf("no reply to %q", q)
				}
			}
			write("PRIMARY\x1b[>2u\x1b[?1049h")
			if !p.vt.IsAltScreen() {
				t.Fatal("alternate screen not selected")
			}
			reply("\x1b[?u", "\x1b[?0u")
			write("\x1b[>u\x1b[>1u")
			reply("\x1b[?u", "\x1b[?1u")
			write("\x1b[<u")
			reply("\x1b[?u", "\x1b[?0u")
			reply("\x1b[?2026$p", "\x1b[?2026;2$y")
			write("OLD\x1b[?2026h\rNEW")
			reply("\x1b[?2026$p", "\x1b[?2026;1$y")
			if got := p.cell(0, 0).Content; got != "O" || p.vt.CellAt(0, 0).Content != "N" {
				t.Fatalf("partial synchronized frame leaked: %q", got)
			}
			write("\x1b[?2026l")
			if p.cell(0, 0).Content != "N" {
				t.Fatal("frame was not published")
			}
			for _, tc := range []struct{ mode, want string }{{"h", "\x1b[200~a\nb\x1b[201~"}, {"l", "a\nb"}} {
				write("\x1b[?2004" + tc.mode)
				if err := p.bracket("a\nb"); err != nil {
					t.Fatal(err)
				}
				if b := <-p.input; !bytes.Equal(b, []byte(tc.want)) {
					t.Fatalf("paste: %q", b)
				}
			}
			write("\x1b[?1049l")
			if p.vt.IsAltScreen() || !strings.HasPrefix(p.vt.String(), "PRIMARY") {
				t.Fatalf("lost primary screen: %q", p.vt.String())
			}
			reply("\x1b[?u", "\x1b[?2u")
			write("\x1b[<10u")
			reply("\x1b[?u", "\x1b[?0u")
		})
	}
}
