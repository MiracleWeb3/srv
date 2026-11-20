package workspace

import (
	"cmp"
	"strings"
	"time"

	uv "github.com/charmbracelet/ultraviolet"
	"srv.local/launcher/internal/command"
)

const (
	scrollbackLines    = 5000
	selectionScrollGap = 60 * time.Millisecond
)

// Positions are ordered on the output timeline. Scrolling the viewport does
// not move either endpoint.
type selection struct {
	pane       int
	start, end uv.Position
	dragging   bool
	text       string
	x, y       int
	nextScroll time.Time
}

func outputOrder(a, b uv.Position) int {
	if a.Y == b.Y {
		return cmp.Compare(a.X, b.X)
	}
	return cmp.Compare(a.Y, b.Y)
}

func (s *selection) bounds() (uv.Position, uv.Position) {
	if outputOrder(s.start, s.end) > 0 {
		return s.end, s.start
	}
	return s.start, s.end
}

func (p *pane) screenStart() int {
	return p.historyBase + p.vt.ScrollbackLen()
}

func (p *pane) viewportStart() int {
	if f := p.syncFrame; f != nil && f.live && p.scroll == 0 {
		return f.top
	}
	return p.screenStart() - p.scroll
}

func (p *pane) outputCell(x, row int) *uv.Cell {
	if start := p.screenStart(); row >= start {
		return p.vt.CellAt(x, row-start)
	}
	return p.vt.ScrollbackCellAt(x, row-p.historyBase)
}

func (p *pane) selectionCell(x, row int) *uv.Cell {
	if f := p.syncFrame; f != nil && row >= f.top && row < f.top+f.height && x < f.width {
		return &f.cells[(row-f.top)*f.width+x]
	}
	return p.outputCell(x, row)
}

func (p *pane) cell(x, y int) *uv.Cell {
	return p.selectionCell(x, p.viewportStart()+y)
}

func (p *pane) selectionPoint(x, y int) uv.Position {
	a := p.area
	x, y = max(0, min(a.w-1, x-a.x)), max(0, min(a.h-1, y-a.y))
	y += p.viewportStart()
	for x > 0 {
		c := p.selectionCell(x, y)
		if c == nil || c.Width != 0 {
			break
		}
		x--
	}
	return uv.Pos(x, y)
}

func (p *pane) scrollBy(lines int) bool {
	old := p.scroll
	p.scroll = max(0, min(p.vt.ScrollbackLen(), old+lines))
	return old != p.scroll
}

func (s *selection) scrollStep(p *pane) int {
	a := p.area
	if s.y <= a.y && p.scroll < p.vt.ScrollbackLen() {
		return min(8, 1+a.y-s.y)
	}
	bottom := a.y + a.h - 1
	if s.y >= bottom && p.scroll > 0 {
		return -min(8, 1+s.y-bottom)
	}
	return 0
}

func (m *engine) scrollSelection(now time.Time) {
	s := m.selection
	if s == nil || !s.dragging || s.nextScroll.IsZero() || now.Before(s.nextScroll) {
		return
	}
	p := m.visible()
	if p == nil || p.id != s.pane {
		m.selection = nil
		return
	}
	s.nextScroll = time.Time{}
	if step := s.scrollStep(p); step != 0 && p.scrollBy(step) {
		s.end = p.selectionPoint(s.x, s.y)
		m.dirty = true
		if s.scrollStep(p) != 0 {
			s.nextScroll = now.Add(selectionScrollGap)
		}
	}
}

func (m *engine) selected() string {
	s := m.selection
	p := m.visible()
	if s == nil || s.start == s.end || p == nil || p.id != s.pane || p.area.w < 1 {
		return ""
	}
	if s.text != "" {
		return s.text
	}
	first, last := s.bounds()
	firstRow := max(p.historyBase, first.Y)
	lastRow := min(last.Y, max(p.screenStart()+p.vt.Height(), p.viewportStart()+p.area.h)-1)
	var lines []string
	for row := firstRow; row <= lastRow; row++ {
		start, end := 0, p.area.w
		if row == first.Y {
			start = first.X
		}
		if row == last.Y {
			end = min(end, last.X+1)
		}
		lines = append(lines, cellsText(start, end, func(x int) *uv.Cell { return p.selectionCell(x, row) }))
	}
	return strings.Join(lines, "\n")
}

func cellsText(start, end int, cell func(int) *uv.Cell) string {
	var line strings.Builder
	for x := start; x < end; x++ {
		if c := cell(x); c == nil {
			line.WriteByte(' ')
		} else if c.Width > 0 {
			line.WriteString(c.Content)
		}
	}
	return strings.TrimRight(line.String(), " ")
}

func (p *pane) outputText() string {
	history := p.vt.Scrollback().Lines()
	lines := make([]string, 0, len(history)+p.vt.Height())
	appendLine := func(raw string) {
		raw = command.Clean(raw)
		frame := false
		s := strings.Map(func(r rune) rune {
			if r >= '─' && r <= '╿' {
				frame = true
				return -1
			}
			return r
		}, raw)
		s = strings.TrimRight(s, " ")
		if !frame || s != "" {
			lines = append(lines, s)
		}
	}
	for _, line := range history {
		appendLine(line.String())
	}
	for y := 0; y < p.vt.Height(); y++ {
		appendLine(cellsText(0, p.vt.Width(), func(x int) *uv.Cell { return p.vt.CellAt(x, y) }))
	}
	return strings.Trim(strings.Join(lines, "\n"), "\n")
}
