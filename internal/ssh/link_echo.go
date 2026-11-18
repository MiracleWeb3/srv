package ssh

import (
	"bytes"
	"encoding/base64"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"image/png"
	"io"
	"srv.local/launcher/internal/terminal"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/charmbracelet/x/ansi"
	"golang.org/x/image/font"
	"golang.org/x/image/font/gofont/gomono"
	"golang.org/x/image/font/opentype"
	"golang.org/x/image/math/fixed"
)

const echoThreshold = 35 * time.Millisecond

type prediction struct {
	pending          []byte
	first, confirmed time.Time
	delay            time.Duration
	imageID          uint32
	visible          string
	face             font.Face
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
func (p *prediction) clear(out io.Writer) {
	if p.visible != "" {
		if terminal.Socket() != "" {
			_, _ = terminal.Call(terminal.Request{Op: "echo", ID: terminal.PaneID()})
			p.visible = ""
			return
		}
		fmt.Fprintf(out, "\x1b_Ga=d,d=I,i=%d,q=2\x1b\\", p.imageID)
		p.visible = ""
	}
}

// Kitty places this transparent image at the real cursor without advancing it.
// Removing it exposes the original cells and attributes, even after a mismatch.
func (p *prediction) render(out io.Writer, s string) {
	if s == p.visible {
		return
	}
	if terminal.Socket() != "" {
		_, _ = terminal.Call(terminal.Request{Op: "echo", ID: terminal.PaneID(), Text: s})
		p.visible = s
		return
	}
	p.clear(out)
	cells := ansi.StringWidth(s)
	if cells == 0 {
		return
	}
	if p.face == nil {
		f, e := opentype.Parse(gomono.TTF)
		if e != nil {
			return
		}
		p.face, e = opentype.NewFace(f, &opentype.FaceOptions{Size: 14, DPI: 72})
		if e != nil {
			return
		}
	}
	img := image.NewRGBA(image.Rect(0, 0, cells*9, 18))
	ink := image.NewUniform(color.RGBA{173, 185, 210, 255})
	d := font.Drawer{Dst: img, Src: ink, Face: p.face}
	col := 0
	for _, r := range s {
		if _, ok := p.face.GlyphAdvance(r); !ok {
			return
		}
		d.Dot = fixed.P(col*9, 14)
		d.DrawString(string(r))
		col += ansi.StringWidth(string(r))
	}
	draw.Draw(img, image.Rect(0, 16, img.Bounds().Dx(), 17), ink, image.Point{}, draw.Src)
	var buf bytes.Buffer
	if png.Encode(&buf, img) != nil {
		return
	}
	data := base64.StdEncoding.EncodeToString(buf.Bytes())
	var cmd strings.Builder
	for offset := 0; offset < len(data); offset += 4096 {
		end := min(len(data), offset+4096)
		more := 0
		if end < len(data) {
			more = 1
		}
		if offset == 0 {
			fmt.Fprintf(&cmd, "\x1b_Ga=T,f=100,i=%d,c=%d,r=1,C=1,z=2,q=2,m=%d;", p.imageID, cells, more)
		} else {
			fmt.Fprintf(&cmd, "\x1b_Gm=%d;", more)
		}
		cmd.WriteString(data[offset:end])
		cmd.WriteString("\x1b\\")
	}
	io.WriteString(out, cmd.String())
	p.visible = s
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
