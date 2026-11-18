package workspace

import (
	"fmt"
	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"github.com/rivo/uniseg"
	"image/color"
	"os"
	"srv.local/launcher/internal/command"
	"strings"
)

var (
	base     = color.RGBA{30, 30, 46, 255}
	surface  = color.RGBA{49, 50, 68, 255}
	border   = color.RGBA{69, 71, 90, 255}
	text     = color.RGBA{205, 214, 244, 255}
	lavender = color.RGBA{203, 166, 247, 255}
	gold     = color.RGBA{249, 226, 175, 255}
)

type frame []uv.Line

func (f frame) put(x, y int, s string, fg, bg color.Color) {
	if y < 0 || y >= len(f) {
		return
	}
	g := uniseg.NewGraphemes(s)
	for g.Next() {
		w := g.Width()
		if w < 1 {
			continue
		}
		if x+w > len(f[y]) {
			return
		}
		if x >= 0 {
			f[y][x] = uv.Cell{Content: g.Str(), Width: w, Style: uv.Style{Fg: fg, Bg: bg}}
			for j := 1; j < w; j++ {
				f[y][x+j] = uv.Cell{}
			}
		}
		x += w
	}
}

type target struct {
	x, end int
	action string
	index  int
}

func clean(s string) string { return strings.Join(strings.Fields(command.Clean(s)), " ") }
func (m *engine) bar(f frame) {
	width := m.width
	m.hit = nil
	f.put(0, 0, strings.Repeat(" ", width), text, base)
	button := func(x int, s, act string, i int, fg, bg color.Color) int {
		f.put(x, 0, s, fg, bg)
		end := x + ansi.StringWidth(s)
		m.hit = append(m.hit, target{x, end, act, i})
		return end
	}
	x := button(0, " ◆ SRV ", "wizard", 0, base, lavender) + 1
	status := m.stats
	if m.statsHost != "" && (m.activeTab().active() == nil || m.activeTab().active().spec.Host != m.statsHost) {
		status = ""
	}
	if m.message != "" {
		status = m.message
	}
	status = ansi.Truncate(clean(status), max(0, width/3), "…")
	end := width - ansi.StringWidth(status)
	f.put(end, 0, status, lavender, base)
	start := max(0, m.current-(max(1, (end-x-4)/15)-1))
	for i := start; i < len(m.tabs); i++ {
		t := m.tabs[i]
		bg, fg := surface, text
		if t == m.activeTab() && !m.showWizard {
			bg, fg = lavender, base
		}
		if t.id == m.highlight {
			bg, fg = gold, base
		}
		avail := min(25, end-x-6)
		if avail < 4 {
			break
		}
		label := ansi.Truncate(fmt.Sprintf(" %d %s", i+1, clean(t.title())), avail, "…")
		x = button(x, label, "tab", i, fg, bg)
		x = button(x, " × ", "close", i, fg, bg) + 1
	}
	if x+3 <= end {
		button(x, " + ", "new", 0, text, surface)
	}
}
func (p *pane) cell(x, y int) *uv.Cell {
	if y < p.scroll {
		return p.vt.ScrollbackCellAt(x, p.vt.ScrollbackLen()-p.scroll+y)
	}
	return p.vt.CellAt(x, y-p.scroll)
}

type selection struct {
	pane       int
	start, end int
	dragging   bool
}

func (m *engine) paint(f frame, p *pane) {
	a := p.area
	for y := 0; y < a.h && y+a.y < len(f); y++ {
		for x := 0; x < a.w && x+a.x < len(f[0]); x++ {
			c := p.cell(x, y)
			if c == nil {
				continue
			}
			v := *c
			v.Link = uv.Link{}
			if sel := m.selection; sel != nil && sel.pane == p.id && sel.start != sel.end && x+y*a.w >= min(sel.start, sel.end) && x+y*a.w <= max(sel.start, sel.end) {
				v.Style.Bg = surface
				v.Style.Fg = gold
			}
			f[y+a.y][x+a.x] = v
		}
	}
	if p.echo != "" && p.scroll == 0 {
		pos := p.vt.CursorPosition()
		f.put(a.x+pos.X, a.y+pos.Y, ansi.Truncate(p.echo, max(0, a.w-pos.X), ""), lavender, surface)
	}
}
func (m *engine) draw() {
	if m.width < 1 || m.height < 2 {
		return
	}
	f := make(frame, m.height)
	for y := range f {
		f[y] = make(uv.Line, m.width)
		for x := range f[y] {
			f[y][x] = uv.EmptyCell
		}
	}
	m.bar(f)
	p := m.visible()
	if m.showWizard && p != nil {
		m.paint(f, p)
	} else if t := m.activeTab(); t != nil {
		for _, v := range t.panes {
			if t.zoom && v != t.active() {
				continue
			}
			a := v.area
			fg := border
			if v == t.active() {
				fg = lavender
			}
			if a.x+a.w < m.width {
				for y := a.y; y < a.y+a.h; y++ {
					f.put(a.x+a.w, y, "│", fg, nil)
				}
			}
			if a.y+a.h < m.height {
				f.put(a.x, a.y+a.h, strings.Repeat("─", a.w), fg, nil)
			}
			if m.overlay != nil && v.id == m.overlayOwner {
				m.paint(f, m.overlay)
			} else {
				m.paint(f, v)
			}
		}
	} else {
		f.put(max(0, (m.width-25)/2), m.height/2, "◆ SRV   Alt+S · Проекты", lavender, nil)
	}
	if m.menu != nil {
		m.menu.paint(f)
	}
	var b strings.Builder
	title := "SRV"
	if t := m.activeTab(); t != nil && !m.showWizard {
		title = clean(t.title()) + " · SRV"
	}
	if title != m.title {
		fmt.Fprintf(&b, "\x1b]2;%s\x07", title)
		m.title = title
	}
	b.WriteString("\x1b[?25l")
	if len(m.previous) != len(f) {
		m.previous = make([]string, len(f))
		b.WriteString("\x1b[2J")
	}
	for y, l := range f {
		s := l.Render()
		if m.previous[y] != s {
			fmt.Fprintf(&b, "\x1b[%d;1H\x1b[0m\x1b[2K%s", y+1, s)
			m.previous[y] = s
		}
	}
	flags := 1
	if p != nil && m.menu == nil {
		flags |= p.keyboard
	}
	if m.outerFlags != flags {
		m.outerFlags = flags
		fmt.Fprintf(&b, "\x1b[=%du", flags)
	}
	if p != nil && m.menu == nil && p.scroll == 0 && !p.vt.CursorHidden() {
		pt := p.vt.CursorPosition()
		fmt.Fprintf(&b, "\x1b[%d;%dH\x1b[?25h", p.area.y+pt.Y+1, p.area.x+pt.X+1)
	}
	os.Stdout.WriteString(b.String())
}
