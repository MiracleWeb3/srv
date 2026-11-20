package ssh

import (
	"bytes"
	"srv.local/launcher/internal/terminal"
	"time"
	"unicode/utf8"

	"github.com/charmbracelet/x/ansi"
)

const echoThreshold = 35 * time.Millisecond

type prediction struct {
	pending          []byte
	first, confirmed time.Time
	delay            time.Duration
	visible          string
}

func (p *prediction) reset() { p.pending = nil; p.confirmed = time.Time{} }
func (p *prediction) typed(b []byte, now time.Time) {
	if !printable(b) || len(p.pending)+len(b) > 256 {
		p.reset()
		return
	}
	if now.Sub(p.confirmed) > 2*time.Second && len(p.pending) > 0 && now.Sub(p.first) > 2*time.Second {
		p.reset()
	}
	if len(p.pending) == 0 {
		p.first = now
	}
	p.pending = append(p.pending, b...)
}
func (p *prediction) output(b []byte, now time.Time) {
	if len(p.pending) == 0 || len(b) > len(p.pending) || !bytes.HasPrefix(p.pending, b) {
		p.reset()
		return
	}
	p.delay = now.Sub(p.first)
	p.confirmed = now
	p.pending = p.pending[len(b):]
}
func (p *prediction) desired(now time.Time) string {
	if p.confirmed.IsZero() || now.Sub(p.confirmed) > 2*time.Second || !utf8.Valid(p.pending) || (p.delay < echoThreshold && now.Sub(p.first) < echoThreshold) {
		return ""
	}
	return ansi.Truncate(string(p.pending), 48, "")
}
func (p *prediction) clear() { p.render("") }

func (p *prediction) render(s string) {
	if terminal.Socket() == "" || s == p.visible {
		return
	}
	if _, err := terminal.Call(terminal.Request{Op: "echo", ID: terminal.PaneID(), Text: s}); err == nil {
		p.visible = s
	}
}

// Markers may be fragmented across arbitrary PTY reads. Ordinary OSC, graphics,
// clipboard and SSH bootstrap sequences are forwarded byte for byte.
type wireMarkers struct{ prefix, tail []byte }

func (m *wireMarkers) feed(data []byte, output func([]byte), mark func(string)) {
	b := append(m.tail, data...)
	m.tail = nil
	for len(b) > 0 {
		at := bytes.Index(b, m.prefix)
		if at < 0 {
			keep := 0
			for n := min(len(m.prefix)-1, len(b)); n > 0; n-- {
				if bytes.Equal(b[len(b)-n:], m.prefix[:n]) {
					keep = n
					break
				}
			}
			if len(b) > keep {
				output(b[:len(b)-keep])
			}
			m.tail = bytesCopy(b[len(b)-keep:])
			return
		}
		if at > 0 {
			output(b[:at])
		}
		b = b[at:]
		end := bytes.IndexByte(b[len(m.prefix):], 7)
		if end < 0 && len(b) < len(m.prefix)+96 {
			m.tail = bytesCopy(b)
			return
		}
		if end < 0 || end > 95 {
			output(b[:1])
			b = b[1:]
			continue
		}
		mark(string(b[len(m.prefix) : len(m.prefix)+end]))
		b = b[len(m.prefix)+end+1:]
	}
}
func bytesCopy(b []byte) []byte { return append([]byte(nil), b...) }
