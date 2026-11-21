package workspace

import (
	"image/color"
	"math"
	"strings"

	"github.com/charmbracelet/x/ansi"
)

type palette struct{ fg, bg color.Color }

// Consume color reports from the host without writing them to the focused PTY.
func (p *palette) report(s string) bool {
	code, value, ok := strings.Cut(strings.TrimPrefix(s, "\x1b]"), ";")
	if !strings.HasPrefix(s, "\x1b]") || !ok || (code != "10" && code != "11") {
		return false
	}
	value = strings.TrimSuffix(strings.TrimSuffix(value, "\x07"), "\x1b\\")
	if c := ansi.XParseColor(value); c != nil {
		if code == "10" {
			p.fg = c
		} else {
			p.bg = c
		}
	}
	return true
}

// dim pulls a colour towards the background, so a text cell can be faded
// without relying on the faint attribute, which some terminals ignore.
func (p palette) dim(c color.Color) color.Color {
	if c == nil || p.bg == nil {
		return c
	}
	r, g, b, _ := c.RGBA()
	br, bg, bb, _ := p.bg.RGBA()
	mix := func(v, back uint32) uint8 { return uint8((float64(v>>8)*.35 + float64(back>>8)*.65)) }
	return color.RGBA{R: mix(r, br), G: mix(g, bg), B: mix(b, bb), A: 255}
}

func (p palette) shade(amount float64) color.Color {
	if p.bg == nil {
		return nil
	}
	r, g, b, _ := p.bg.RGBA()
	target := 255.
	if .2126*float64(r>>8)+.7152*float64(g>>8)+.0722*float64(b>>8) > 160 {
		target = 0
	}
	shift := func(c uint32) uint8 {
		v := float64(c >> 8)
		return uint8(math.Round(v + (target-v)*amount))
	}
	return color.RGBA{R: shift(r), G: shift(g), B: shift(b), A: 255}
}
