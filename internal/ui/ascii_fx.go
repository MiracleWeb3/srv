package ui

import (
	"math"
	"os"
	"strconv"
	"strings"

	"github.com/charmbracelet/x/ansi"
	qrcode "github.com/skip2/go-qrcode"
	"srv.local/launcher/internal/ui/theme"
)

var (
	brailleSpinnerFrames = []rune("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
	activityBarGlyphs    = []rune("▁▂▃▄▅▆▇█")
	sparklineGlyphs      = []rune("⣀⣤⣶⣿")
	crestGlyphs          = []rune{'◇', '◆', '◈'}
)

// AnimDisabled reports whether terminal animations should be suppressed.
func AnimDisabled() bool {
	return os.Getenv("SRV_NO_ANIM") == "1" || os.Getenv("NO_COLOR") != ""
}

// AnimatedCrest renders an animated diamond crest and title with a traveling
// TrueColor specular sheen. Falls back to a static crest when animations are
// disabled or the palette has no accent color.
func AnimatedCrest(title string, phase float64, p theme.Palette) string {
	if AnimDisabled() || p.Accent == "" {
		return theme.Bold("◆ "+title, p.Accent)
	}

	idx := int(math.Floor(math.Mod(phase, float64(len(crestGlyphs)))))
	if idx < 0 {
		idx += len(crestGlyphs)
	}
	full := string(crestGlyphs[idx]) + " " + title

	base := parseHexRGB(p.Accent, 0xcba6f7)
	mid := parseHexRGB(p.Secondary, base)
	spec := parseHexRGB(p.Text, 0xffffff)

	runes := []rune(full)
	var b strings.Builder
	for i, r := range runes {
		if r == ' ' {
			b.WriteRune(' ')
			continue
		}
		wave := 0.5 + 0.5*math.Sin(phase*2*math.Pi-float64(i)*0.45)
		var col string
		if wave > 0.72 {
			t := (wave - 0.72) / 0.28
			col = blend(mid, spec, t)
		} else {
			t := wave / 0.72
			col = blend(base, mid, t)
		}
		b.WriteString(theme.Bold(string(r), col))
	}
	return b.String()
}

// BrailleSpinner returns a 10-frame Braille spinner glyph, or a static dot when
// animations are disabled.
func BrailleSpinner(tick int) string {
	if AnimDisabled() {
		return "●"
	}
	n := len(brailleSpinnerFrames)
	idx := ((tick % n) + n) % n
	return string(brailleSpinnerFrames[idx])
}

// ActivityBars renders a 5-column Unicode equalizer that pulses smoothly when
// busy and animations are enabled, or rests as a calm baseline otherwise.
func ActivityBars(seed, tick int, busy bool, p theme.Palette) string {
	if !busy || AnimDisabled() {
		return theme.Paint("▁▁▁▁▁", p.Muted)
	}
	var b strings.Builder
	for col := 0; col < 5; col++ {
		v := 0.5 + 0.5*math.Sin(float64(tick)*0.55+float64(col)*1.15+float64(seed)*0.73)
		level := int(math.Round(v * float64(len(activityBarGlyphs)-1)))
		if level < 0 {
			level = 0
		}
		if level >= len(activityBarGlyphs) {
			level = len(activityBarGlyphs) - 1
		}
		color := p.Secondary
		switch {
		case level >= 6:
			color = p.Good
		case level >= 3:
			color = p.Accent
		}
		if color == "" {
			color = p.Accent
		}
		b.WriteString(theme.Paint(string(activityBarGlyphs[level]), color))
	}
	return b.String()
}

// MeterBar renders a shaded progress bar (`█▓▒░`) whose fill color shifts from
// Good to Warn (>65%) to Danger (>85%).
func MeterBar(used, total float64, width int, p theme.Palette) string {
	if width <= 0 {
		return ""
	}
	ratio := 0.0
	if total > 0 && !math.IsNaN(used) && !math.IsInf(used, 0) && !math.IsNaN(total) && !math.IsInf(total, 0) {
		ratio = used / total
	}
	if ratio < 0 {
		ratio = 0
	}
	if ratio > 1 {
		ratio = 1
	}

	color := p.Good
	switch {
	case ratio > 0.85:
		color = p.Danger
		if color == "" {
			color = p.Warn
		}
	case ratio > 0.65:
		color = p.Warn
	}

	filled := ratio * float64(width)
	full := int(math.Floor(filled))
	if full > width {
		full = width
	}
	frac := filled - float64(full)

	var b strings.Builder
	if full > 0 {
		b.WriteString(theme.Paint(strings.Repeat("█", full), color))
	}
	rem := width - full
	if rem > 0 {
		switch {
		case frac >= 0.66:
			b.WriteString(theme.Paint("▓", color))
			rem--
		case frac >= 0.33:
			b.WriteString(theme.Paint("▒", color))
			rem--
		}
	}
	if rem > 0 {
		b.WriteString(theme.Paint(strings.Repeat("░", rem), p.Line))
	}
	return b.String()
}

// BrailleSparkline renders a 1-row Unicode sparkline (`⣀⣤⣶⣿`) of width cells.
func BrailleSparkline(values []float64, width int, color string) string {
	if width <= 0 {
		return ""
	}
	if len(values) == 0 {
		return theme.Paint(strings.Repeat("⣀", width), color)
	}
	window := values
	if len(window) > width {
		window = window[len(window)-width:]
	}

	minV, maxV := window[0], window[0]
	for _, v := range window[1:] {
		if math.IsNaN(v) || math.IsInf(v, 0) {
			continue
		}
		if v < minV {
			minV = v
		}
		if v > maxV {
			maxV = v
		}
	}

	var b strings.Builder
	for pad := width - len(window); pad > 0; pad-- {
		b.WriteRune(sparklineGlyphs[0])
	}
	span := maxV - minV
	for _, v := range window {
		idx := 0
		if !math.IsNaN(v) && !math.IsInf(v, 0) {
			if span <= 0 {
				if v > 0 {
					idx = 2
				}
			} else {
				norm := (v - minV) / span
				idx = int(math.Round(norm * float64(len(sparklineGlyphs)-1)))
				if idx < 0 {
					idx = 0
				}
				if idx >= len(sparklineGlyphs) {
					idx = len(sparklineGlyphs) - 1
				}
			}
		}
		b.WriteRune(sparklineGlyphs[idx])
	}
	return theme.Paint(b.String(), color)
}

var quadrantGlyphs = [16]rune{
	' ', '▘', '▝', '▀',
	'▖', '▌', '▞', '▛',
	'▗', '▚', '▐', '▜',
	'▄', '▙', '▟', '█',
}

// RenderHalfBlockQR encodes content as a compact terminal QR code (1-module
// quiet zone, Low ECC) compensated for the terminal's cell aspect ratio.
func RenderHalfBlockQR(content string) []string {
	return renderQRForAspect(content, terminalCellAspect(), 0)
}

func renderQRForAspect(content string, cellAspect float64, maxWidth int) []string {
	if strings.TrimSpace(content) == "" {
		return nil
	}
	q, err := qrcode.New(content, qrcode.Low)
	if err != nil {
		return nil
	}
	q.DisableBorder = true
	bm := q.Bitmap()
	n := len(bm)
	if n == 0 {
		return nil
	}
	const quiet = 1
	size := n + quiet*2
	dark := func(r, c int) bool {
		br, bc := r-quiet, c-quiet
		if br < 0 || br >= n || bc < 0 || bc >= len(bm[br]) {
			return false
		}
		return bm[br][bc]
	}

	// Pick horizontal sub-cells per QR module (each terminal cell is 2x2 sub-cells,
	// and each module is 1 sub-cell tall = 0.5 row):
	//   sx=2 -> 1.0 col/module (best for cellAspect < 2.45)
	//   sx=3 -> 1.5 col/module via quadrant blocks (best for 2.45..3.46, e.g. 125% line-height)
	//   sx=4 -> 2.0 col/module (best for cellAspect >= 3.46)
	sx := 2
	switch {
	case cellAspect >= 3.46:
		sx = 4
	case cellAspect >= 2.45:
		sx = 3
	}
	if maxWidth > 0 {
		for sx > 2 && (size*sx+1)/2 > maxWidth {
			sx--
		}
	}

	fgBlackBgWhite := "\x1b[38;2;17;17;24;48;2;255;255;255m"
	reset := "\x1b[0m"
	if os.Getenv("NO_COLOR") != "" {
		fgBlackBgWhite = "\x1b[30;47m"
	}

	totalSubX := size * sx
	cols := (totalSubX + 1) / 2
	lines := make([]string, 0, (size+1)/2)
	for r := 0; r < size; r += 2 {
		var b strings.Builder
		b.WriteString(fgBlackBgWhite)
		for col := 0; col < cols; col++ {
			xL := col * 2
			xR := xL + 1
			cL := xL / sx
			cR := xR / sx
			mask := 0
			if dark(r, cL) {
				mask |= 1
			}
			if xR < totalSubX && dark(r, cR) {
				mask |= 2
			}
			if r+1 < size && dark(r+1, cL) {
				mask |= 4
			}
			if r+1 < size && xR < totalSubX && dark(r+1, cR) {
				mask |= 8
			}
			b.WriteRune(quadrantGlyphs[mask])
		}
		b.WriteString(reset)
		lines = append(lines, b.String())
	}
	return lines
}

// ToastBar renders a notification bar with a decaying progress underline
// (`━━━░░░`), using Danger when isErr is true and Good otherwise.
func ToastBar(msg string, progress float64, isErr bool, p theme.Palette) string {
	if math.IsNaN(progress) || math.IsInf(progress, 0) || progress < 0 {
		progress = 0
	}
	if progress > 1 {
		progress = 1
	}

	accent := p.Good
	prefix := "✓ "
	if isErr {
		prefix = "✗ "
		accent = p.Danger
		if accent == "" {
			accent = p.Warn
		}
	}

	header := prefix + msg
	barW := ansi.StringWidth(header)
	if barW < 8 {
		barW = 8
	}
	if barW > 48 {
		barW = 48
	}

	filled := int(math.Round(progress * float64(barW)))
	if filled < 0 {
		filled = 0
	}
	if filled > barW {
		filled = barW
	}

	underline := theme.Paint(strings.Repeat("━", filled), accent) +
		theme.Paint(strings.Repeat("░", barW-filled), p.Line)
	return theme.Bold(header, accent) + "\n" + underline
}

func parseHexRGB(hex string, fallback uint32) uint32 {
	s := strings.TrimPrefix(strings.TrimSpace(hex), "#")
	if len(s) != 6 {
		return fallback
	}
	v, err := strconv.ParseUint(s, 16, 32)
	if err != nil {
		return fallback
	}
	return uint32(v)
}
