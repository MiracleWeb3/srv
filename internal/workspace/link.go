package workspace

import (
	"fmt"
	"net/url"
	"os/exec"
	"regexp"
	"runtime"
	"strings"
	"unicode"

	uv "github.com/charmbracelet/ultraviolet"
)

var urlPattern = regexp.MustCompile(`https?://[^\s<>"\{\}\|\\\^\x60\[\]]+`)

func validWebURL(raw string) (string, bool) {
	s := strings.TrimSpace(raw)
	if s == "" || strings.IndexFunc(s, unicode.IsControl) >= 0 {
		return "", false
	}
	u, err := url.Parse(s)
	if err != nil || u.Host == "" || (u.Scheme != "http" && u.Scheme != "https") {
		return "", false
	}
	return s, true
}

func trimURLTail(s string) string {
	for len(s) > 0 {
		last := s[len(s)-1]
		switch last {
		case '.', ',', ';', ':', '!', '?', '\'', '"':
			s = s[:len(s)-1]
		case ')':
			if strings.Count(s, "(") < strings.Count(s, ")") {
				s = s[:len(s)-1]
			} else {
				return s
			}
		case ']':
			if strings.Count(s, "[") < strings.Count(s, "]") {
				s = s[:len(s)-1]
			} else {
				return s
			}
		case '}':
			if strings.Count(s, "{") < strings.Count(s, "}") {
				s = s[:len(s)-1]
			} else {
				return s
			}
		default:
			return s
		}
	}
	return s
}

func (p *pane) rowTextFull(row int) (string, []int, bool) {
	w := p.area.w
	if w < 1 {
		return "", nil, false
	}
	offsets := make([]int, w)
	var b strings.Builder
	lastNonSpace := -1
	for x := 0; x < w; x++ {
		offsets[x] = b.Len()
		c := p.selectionCell(x, row)
		if c == nil {
			b.WriteByte(' ')
			continue
		}
		if c.Width > 0 {
			if c.Content == "" {
				b.WriteByte(' ')
			} else {
				b.WriteString(c.Content)
				if strings.TrimSpace(c.Content) != "" {
					lastNonSpace = x
				}
			}
		}
	}
	// A row whose last visible column is non-space likely soft-wrapped onto the next row.
	fullWidth := lastNonSpace >= w-1
	return b.String(), offsets, fullWidth
}

// linkAt returns an http(s) URL at screen coordinates (x, y) in pane p,
// checking OSC 8 cell hyperlinks first and falling back to plain-text URLs
// (including URLs soft-wrapped across adjacent rows).
func (p *pane) linkAt(x, y int) string {
	if p == nil || p.vt == nil || p.area.w < 1 {
		return ""
	}
	pos := p.selectionPoint(x, y)
	if c := p.selectionCell(pos.X, pos.Y); c != nil && c.Link.URL != "" {
		if u, ok := validWebURL(c.Link.URL); ok {
			return u
		}
	}

	minRow := max(p.historyBase, pos.Y-4)
	maxRow := min(pos.Y+4, max(p.screenStart()+p.vt.Height(), p.viewportStart()+p.area.h)-1)

	startRow := pos.Y
	for startRow > minRow {
		_, _, prevFull := p.rowTextFull(startRow - 1)
		if !prevFull {
			break
		}
		startRow--
	}
	endRow := pos.Y
	for endRow < maxRow {
		_, _, curFull := p.rowTextFull(endRow)
		if !curFull {
			break
		}
		endRow++
	}

	var joined strings.Builder
	clickByte := -1
	for row := startRow; row <= endRow; row++ {
		text, offsets, _ := p.rowTextFull(row)
		base := joined.Len()
		if row == pos.Y && pos.X >= 0 && pos.X < len(offsets) {
			clickByte = base + offsets[pos.X]
		}
		if row == endRow {
			joined.WriteString(strings.TrimRight(text, " "))
		} else {
			joined.WriteString(text)
		}
	}
	if clickByte < 0 {
		return ""
	}
	full := joined.String()
	for _, span := range urlPattern.FindAllStringIndex(full, -1) {
		trimmed := trimURLTail(full[span[0]:span[1]])
		if trimmed == "" {
			continue
		}
		if clickByte >= span[0] && clickByte < span[0]+len(trimmed) {
			if u, ok := validWebURL(trimmed); ok {
				return u
			}
		}
	}
	return ""
}

func openBrowserURL(rawURL string) error {
	u, ok := validWebURL(rawURL)
	if !ok {
		return fmt.Errorf("некорректная ссылка")
	}
	var cmd *exec.Cmd
	switch runtime.GOOS {
	case "darwin":
		cmd = exec.Command("open", u)
	case "windows":
		cmd = exec.Command("rundll32", "url.dll,FileProtocolHandler", u)
	default:
		cmd = exec.Command("xdg-open", u)
	}
	cmd.Stdin = nil
	cmd.Stdout = nil
	cmd.Stderr = nil
	return cmd.Start()
}

func (m *engine) openLink(rawURL string) {
	u, ok := validWebURL(rawURL)
	if !ok {
		return
	}
	m.notice("↗ " + u)
	fn := openBrowserURL
	if m.openURLFn != nil {
		fn = m.openURLFn
	}
	go func() {
		if err := fn(u); err != nil {
			m.emit(note("Не удалось открыть ссылку: " + err.Error()))
		}
	}()
}

// Keep uv import used across builds if needed.
var _ uv.Cell
