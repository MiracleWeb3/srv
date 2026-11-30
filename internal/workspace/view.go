package workspace

import (
	"fmt"
	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"github.com/rivo/uniseg"
	"image/color"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/terminal"
	"strings"
)

const topBarHeight = 3 // controls, tabs, then a blank gap above the panes

type frame []uv.Line

func (f frame) put(x, y int, s string, fg, bg color.Color) {
	f.styled(x, y, s, uv.Style{Fg: fg, Bg: bg})
}
func (f frame) styled(x, y int, s string, style uv.Style) {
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
			f[y][x] = uv.Cell{Content: g.Str(), Width: w, Style: style}
			for j := 1; j < w; j++ {
				f[y][x+j] = uv.Cell{}
			}
		}
		x += w
	}
}

type target struct {
	x, end, y int
	action    string
	index     int
}

func clean(s string) string { return strings.Join(strings.Fields(command.Clean(s)), " ") }

// hostColor is the server colour an agent pane was launched with.
func hostColor(p *pane) color.Color { return ansi.XParseColor(p.spec.Color) }
func (m *engine) bar(f frame) {
	width := m.width
	m.hit = m.hit[:0]
	chrome := m.palette
	normal := uv.Style{}
	control := uv.Style{Fg: chrome.fg, Bg: chrome.shade(.06), Attrs: uv.AttrBold}
	selected := uv.Style{Fg: chrome.fg, Bg: chrome.shade(.20), Attrs: uv.AttrBold}
	if selected.Bg == nil {
		selected.Attrs |= uv.AttrReverse
	}
	button := func(x int, s, act string, i int, style uv.Style) int {
		f.styled(x, 0, s, style)
		end := x + ansi.StringWidth(s)
		m.hit = append(m.hit, target{x, end, 0, act, i})
		return end
	}
	// One row for the global controls, a second for the tabs: tabs squeeze
	// against the bar otherwise, and a two-row strip stays clickable.
	barButton := func(x int, s, act string, i int, style uv.Style) int {
		f.styled(x, 1, s, style)
		end := x + ansi.StringWidth(s)
		m.hit = append(m.hit, target{x, end, 1, act, i})
		return end
	}
	x := button(0, " ◆ SRV ", "wizard", 0, control) + 1
	if width >= 34 {
		label := " ⊞ "
		if width >= 68 {
			label = " ⊞ Сетка "
		}
		x = button(x, label, "grid", 0, control) + 1
	}
	status := m.stats
	if m.statsHost != "" && (m.activeTab().active() == nil || m.activeTab().active().spec.Host != m.statsHost) {
		status = ""
	}
	if m.message != "" {
		status = m.message
	}
	if m.rename != nil {
		status = "✎ Имя: " + string(m.rename.text) + "▏ (Enter / Esc)"
	}
	end := width
	if m.activeTab().active() != nil && !m.showWizard && m.rename == nil {
		label := " [📋 Копировать] "
		if end-x < ansi.StringWidth(label)+14 {
			label = " [📋] "
		}
		if w := ansi.StringWidth(label); end-x >= w+12 {
			end -= w + 1
			button(end+1, label, "copy-selection", 0, control)
		}
	}
	status = ansi.Truncate(clean(status), max(0, min(width/3, end-x)), "…")
	end -= ansi.StringWidth(status)
	f.styled(end, 0, status, uv.Style{Fg: chrome.fg})
	// Tabs get their own row, from the left edge, over a filled strip so the
	// row reads as a bar instead of trailing off into blank space.
	tabEnd, x := width, 0
	f.styled(0, 1, strings.Repeat(" ", max(0, width-1)), uv.Style{Bg: chrome.shade(.03)})
	start := max(0, m.current-(max(1, (tabEnd-4)/16)-1))
	for i := start; i < len(m.tabs); i++ {
		t := m.tabs[i]
		style, marker := normal, " "
		// The current tab keeps its marker even while the wizard covers the
		// panes, so the bar always says which one is active.
		if t == m.activeTab() {
			style, marker = selected, "▌"
		}
		if t.id == m.highlight {
			style = selected
			style.Underline = uv.UnderlineSingle
		}
		avail := min(26, tabEnd-x-6)
		if avail < 4 {
			break
		}
		label := ansi.Truncate(fmt.Sprintf("%s%d %s ", marker, i+1, clean(t.title())), avail-1, "…")
		x = barButton(x, label, "tab", i, style)
		x = barButton(x, "× ", "close", i, style)
		if x < tabEnd {
			x = barButton(x, "│", "none", 0, uv.Style{Fg: chrome.shade(.12)}) + 1
		}
	}
	if x+3 <= tabEnd {
		barButton(x, "＋", "new", 0, control)
	}
}
func (m *engine) paint(f frame, p *pane) {
	a := p.area
	top := p.viewportStart()
	screenStart := p.screenStart()
	history := p.vt.Scrollback()
	var first, last uv.Position
	selected := m.selection != nil && m.selection.pane == p.id && m.selection.start != m.selection.end
	if selected {
		first, last = m.selection.bounds()
	}
	for y := 0; y < a.h && y+a.y < len(f); y++ {
		row := top + y
		line := f[y+a.y][min(a.x, m.width):min(a.x+a.w, m.width)]
		read := 0
		if snap := p.syncFrame; snap != nil && row >= snap.top && row < snap.top+snap.height {
			read = copy(line, snap.cells[(row-snap.top)*snap.width:][:snap.width])
		}
		if read < len(line) {
			if row < screenStart {
				source := history.Line(row - p.historyBase)
				copy(line[read:], source[min(read, len(source)):])
			} else {
				for x := read; x < len(line); x++ {
					if cell := p.vt.CellAt(x, row-screenStart); cell != nil {
						line[x] = *cell
					}
				}
			}
		}
		for x := range line {
			line[x].Link = uv.Link{}
		}
		if selected && row >= first.Y && row <= last.Y {
			from, to := 0, len(line)
			if row == first.Y {
				from = min(first.X, to)
			}
			if row == last.Y {
				to = min(to, last.X+1)
			}
			for x := from; x < to; x++ {
				if line[x].Width > 0 {
					line[x].Style.Attrs ^= uv.AttrReverse
				}
			}
		}
	}
	if p.echo != "" && p.scroll == 0 && p.syncFrame == nil {
		pos := p.vt.CursorPosition()
		f.put(a.x+pos.X, a.y+pos.Y, ansi.Truncate(p.echo, max(0, a.w-pos.X), ""), m.palette.fg, m.palette.shade(.12))
	}
}

// Composite the wizard last. Empty modal cells are opaque; dimming only
// touches the composed frame, never a child's terminal or scrollback.
func (m *engine) paintWizard(f frame) {
	a := m.wizard.area
	for y := 1; y < len(f); y++ {
		for x := range f[y] {
			if f[y][x].Width > 0 {
				cell := &f[y][x]
				cell.Style.Attrs |= uv.AttrFaint
				if bg, base := cell.Style.Bg, m.palette.bg; bg != nil {
					r, g, b, _ := bg.RGBA()
					var br, bg, bb uint32
					if base != nil {
						br, bg, bb, _ = base.RGBA()
					}
					cell.Style.Bg = color.RGBA{uint8((r + br) >> 9), uint8((g + bg) >> 9), uint8((b + bb) >> 9), 255}
				}
			}
		}
	}
	left, right := a.x-1, a.x+a.w
	for y := max(1, a.y-1); y < min(len(f), a.y+a.h+1); y++ {
		// A wide glyph crossing the modal boundary must be erased as a unit.
		if left > 0 && f[y][left].Width == 0 {
			f[y][left-1] = uv.EmptyCell
		}
		if right+1 < len(f[y]) && f[y][right].Width > 1 {
			f[y][right+1] = uv.EmptyCell
		}
		if y == a.y-1 {
			f.put(left, y, "╭"+strings.Repeat("─", a.w)+"╮", m.palette.fg, m.palette.shade(.06))
			continue
		}
		if y == a.y+a.h {
			f.put(left, y, "╰"+strings.Repeat("─", a.w)+"╯", m.palette.fg, m.palette.shade(.06))
			continue
		}
		f.put(left, y, "│", m.palette.fg, m.palette.shade(.06))
		f.put(right, y, "│", m.palette.fg, m.palette.shade(.06))
		for x := a.x; x < a.x+a.w && x < len(f[y]); x++ {
			f[y][x] = uv.EmptyCell
		}
	}
	m.paint(f, m.wizard)
	for y := a.y; y < a.y+a.h && y < len(f); y++ {
		for x := a.x; x < a.x+a.w && x < len(f[y]); x++ {
			cell := &f[y][x]
			if cell.Width > 0 && cell.Style.Bg == nil {
				cell.Style.Bg = m.palette.shade(.06)
			}
		}
	}
}
func (m *engine) resetFrame(f frame) frame {
	if len(m.blank) != m.width {
		m.blank = make(uv.Line, m.width)
		for x := range m.blank {
			m.blank[x] = uv.EmptyCell
		}
	}
	if len(f) != m.height || len(f[0]) != m.width {
		f = make(frame, m.height)
		cells := make(uv.Line, m.width*m.height)
		for y := range f {
			f[y] = cells[y*m.width:][:m.width:m.width]
		}
	}
	for y := range f {
		copy(f[y], m.blank)
	}
	return f
}

func (m *engine) compose(f frame) {
	m.bar(f)
	if t := m.activeTab(); t != nil {
		for _, v := range t.panes {
			if t.zoom && v != t.active() {
				continue
			}
			a, active := v.area, v == t.active()
			// Every divider is a faint single rule first; the active pane then
			// gets its own bright edge drawn over them, so focus is visible on
			// both sides of a split and does not depend on the host colour.
			style := uv.Style{Fg: m.palette.dim(m.palette.fg)}
			if a.x+a.w < m.width {
				for y := a.y; y < a.y+a.h; y++ {
					f.styled(a.x+a.w, y, "│", style)
				}
			}
			if a.y+a.h < m.height {
				f.styled(a.x, a.y+a.h, strings.Repeat("─", a.w), style)
			}
			if m.overlay != nil && v.id == m.overlayOwner {
				m.paint(f, m.overlay)
			} else {
				m.paint(f, v)
			}
			if !active {
				for y := a.y; y < a.y+a.h && y < len(f); y++ {
					for x := a.x; x < a.x+a.w && x < len(f[y]); x++ {
						if f[y][x].Width > 0 {
							f[y][x].Style.Fg = m.palette.dim(f[y][x].Style.Fg)
							f[y][x].Style.Attrs |= uv.AttrFaint
						}
					}
				}
			}
		}
		if v := t.active(); v != nil {
			a := v.area
			style := uv.Style{Fg: hostColor(v), Attrs: uv.AttrBold}
			if style.Fg == nil {
				style.Fg = m.palette.fg
			}
			for x := max(0, a.x-1); x <= min(m.width-1, a.x+a.w); x++ {
				for _, y := range []int{a.y - 1, a.y + a.h} {
					if y >= topBarHeight && y < m.height {
						f.styled(x, y, "─", style)
					}
				}
			}
			for y := a.y; y < a.y+a.h; y++ {
				if a.x > 0 {
					f.styled(a.x-1, y, "│", style)
				}
				if a.x+a.w < m.width {
					f.styled(a.x+a.w, y, "│", style)
				}
			}
		}
	} else if !m.showWizard && m.height > topBarHeight {
		f.put(max(0, (m.width-25)/2), max(topBarHeight, m.height/2), "◆ SRV   Alt+P · Проекты", nil, nil)
	}
	if m.showWizard && m.wizard != nil {
		m.paintWizard(f)
	}
	if m.menu != nil {
		m.menu.paint(f, m.palette)
	}
}

func (m *engine) View() string {
	if m.width < 1 || m.height < 1 {
		return ""
	}
	f := m.resetFrame(nil)
	m.compose(f)
	return terminal.FrameView(strings.Split(uv.Lines(f).Render(), "\n"), m.width, m.height)
}

func (m *engine) renderFrame() string {
	if m.width < 1 || m.height < 1 {
		return ""
	}
	m.back = m.resetFrame(m.back)
	m.compose(m.back)
	p := m.visible()
	var b strings.Builder
	title := "SRV"
	if t := m.activeTab(); t != nil && !m.showWizard {
		title = clean(t.title()) + " · SRV"
	}
	if title != m.title {
		fmt.Fprintf(&b, "\x1b]2;%s\x07", title)
		m.title = title
	}
	if m.clearScreen || len(m.front) != m.height || len(m.front[0]) != m.width {
		m.front = m.resetFrame(m.front)
		m.clearScreen = false
		b.WriteString("\x1b[H\x1b[2J")
	}
	for y, line := range m.back {
		writeChangedCells(&b, y, line, m.front[y])
	}
	m.front, m.back = m.back, m.front
	flags := 1
	if p != nil && !p.stopped && m.menu == nil {
		flags |= p.keyboard
	}
	if m.outerFlags != flags {
		m.outerFlags = flags
		fmt.Fprintf(&b, "\x1b[=%du", flags)
	}
	var cursor uv.Position
	if p != nil && m.menu == nil {
		pt, hidden := p.cursor()
		x, y := p.area.x+pt.X, p.area.y+pt.Y
		if !hidden && p.area.contains(x, y) && x >= 0 && x < m.width && y >= topBarHeight && y < m.height {
			cursor = uv.Pos(x+1, y+1)
		}
	}
	if b.Len() == 0 && cursor == m.cursorOnScreen {
		return ""
	}
	m.cursorOnScreen = cursor
	if cursor.Y != 0 {
		fmt.Fprintf(&b, "\x1b[%d;%dH\x1b[?25h", cursor.Y, cursor.X)
	}
	return ansi.SetModeSynchronizedOutput + "\x1b[?25l" + b.String() + ansi.ResetModeSynchronizedOutput
}

func writeChangedCells(b *strings.Builder, y int, line, previous uv.Line) {
	start := 0
	for start < len(line) && line[start].Equal(&previous[start]) {
		start++
	}
	if start == len(line) {
		return
	}
	end := len(line)
	for end > start && line[end-1].Equal(&previous[end-1]) {
		end--
	}
	// Both sides of a wide glyph must be refreshed when either width changes.
	for start > 0 && (line[start].Width == 0 || previous[start].Width == 0) {
		start--
	}
	for end < len(line) && (line[end].Width == 0 || previous[end].Width == 0) {
		end++
	}
	fmt.Fprintf(b, "\x1b[%d;%dH\x1b[0m", y+1, start+1)
	for i := end - 1; i >= start; i-- {
		if c := &line[i]; c.Width > 0 && !c.Equal(&uv.EmptyCell) {
			used := min(end, i+c.Width)
			b.WriteString(line[start:used].Render())
			if used < end {
				b.WriteString(ansi.EraseCharacter(end - used))
			}
			return
		}
	}
	b.WriteString(ansi.EraseCharacter(end - start))
}
