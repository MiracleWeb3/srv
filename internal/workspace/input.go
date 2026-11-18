package workspace

import (
	"fmt"
	"github.com/charmbracelet/x/ansi"
	"io"
	"math"
	"os"
	"os/exec"
	"slices"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
)

type divider struct {
	horizontal bool
	index      int
}
type item struct {
	label, op string
	tab       int
}
type popup struct {
	rect
	items         []item
	index, offset int
	targets       bool
}

func (m *engine) showMenu(x, y int) {
	a := []item{{"Копировать выделенное", "copy", 0}, {"Вставить текст", "paste", 0}, {"Вставить PNG на сервер     Alt+V", "image", 0}, {"Развернуть / вернуть       Alt+Z", "zoom", 0}}
	if t := m.activeTab(); t != nil {
		if len(t.panes) > 1 {
			a = append(a, item{"↗ Вынести в отдельную вкладку", "detach", 0})
		}
		if len(m.tabs) > 1 {
			a = append(a, item{"⊞ Перенести в другую вкладку…", "move", 0})
		}
	}
	a = append(a, item{"＋ Добавить проект в сплит", "add", 0})
	m.popup(x, y, a, false)
}
func (m *engine) popup(x, y int, a []item, targets bool) {
	w := min(41, m.width)
	h := min(len(a)+2, m.height-1)
	m.menu = &popup{rect: rect{min(max(0, x), m.width-w), min(max(1, y), m.height-h), w, h}, items: a, targets: targets}
	m.highlight = 0
	m.hover(0)
	m.dirty = true
}
func (m *engine) hover(i int) {
	q := m.menu
	if q == nil || i < 0 || i >= len(q.items) {
		return
	}
	q.index = i
	q.offset = max(0, min(q.offset, i))
	q.offset = max(q.offset, i-max(1, q.h-2)+1)
	if q.targets {
		m.highlight = q.items[i].tab
	}
}
func (q *popup) paint(f frame) {
	if q.w < 3 || q.h < 2 {
		return
	}
	w := q.w - 2
	for y := 1; y <= q.h; y++ {
		f.put(q.x+2, q.y+y, strings.Repeat(" ", q.w), nil, base)
	}
	f.put(q.x, q.y, "╭"+strings.Repeat("─", w)+"╮", lavender, surface)
	for row := 0; row < q.h-2; row++ {
		i := q.offset + row
		if i >= len(q.items) {
			break
		}
		label := ansi.Truncate(" "+clean(q.items[i].label), w, "…")
		fg, bg := text, surface
		if q.index == i {
			fg, bg = base, lavender
		}
		f.put(q.x, q.y+row+1, "│", lavender, surface)
		f.put(q.x+1, q.y+row+1, label+strings.Repeat(" ", max(0, w-ansi.StringWidth(label))), fg, bg)
		f.put(q.x+q.w-1, q.y+row+1, "│", lavender, surface)
	}
	f.put(q.x, q.y+q.h-1, "╰"+strings.Repeat("─", w)+"╯", lavender, surface)
}
func (m *engine) choose() {
	q := m.menu
	choice := q.items[q.index]
	m.menu = nil
	m.highlight = 0
	p := m.activeTab().active()
	switch choice.op {
	case "move":
		var items []item
		for _, t := range m.tabs {
			if t != m.activeTab() {
				items = append(items, item{t.title(), "merge", t.id})
			}
		}
		if len(items) > 0 {
			m.popup(q.x, q.y, items, true)
		}
	case "merge":
		m.move(p, m.findTab(choice.tab))
	case "detach":
		m.move(p, nil)
	case "zoom":
		m.zoom()
	case "copy":
		if s := m.selected(); s != "" {
			m.copyText(s)
		} else {
			m.notice("Сначала выделите текст мышью")
		}
	case "paste":
		if p != nil {
			go func(id int) {
				s, e := clipboard.Text()
				if e != nil {
					m.emit(note(e.Error()))
					return
				}
				m.emit(pasteEvent{id, s})
			}(p.id)
		}
	case "image":
		m.image()
	case "add":
		m.hideWizard()
		m.add = true
		m.wizardToggle()
	}
}

type pasteEvent struct {
	id   int
	text string
}

func (m *engine) image() {
	p := m.activeTab().active()
	if p == nil || p.spec.Host == "" {
		m.notice("Для PNG выберите SSH-проект")
		return
	}
	go func(id int) {
		cmd := exec.Command(m.bin, "paste-img", strconv.Itoa(id))
		cmd.Env = append(os.Environ(), "SRV_WORKSPACE_SOCKET="+m.socket)
		b, e := cmd.CombinedOutput()
		if e != nil {
			m.emit(note(strings.TrimSpace(string(b))))
		} else {
			m.emit(note("Путь к PNG вставлен"))
		}
	}(p.id)
}
func (m *engine) zoom() {
	if t := m.activeTab(); t != nil {
		t.zoom = !t.zoom
		m.layout()
	}
}
func (m *engine) selected() string {
	sel := m.selection
	if sel == nil || sel.start == sel.end {
		return ""
	}
	_, p := m.find(sel.pane)
	if p == nil {
		return ""
	}
	a, b := min(sel.start, sel.end), max(sel.start, sel.end)
	var lines []string
	var line strings.Builder
	for i := a; i <= b; i++ {
		if i > a && i%p.area.w == 0 {
			lines = append(lines, strings.TrimRight(line.String(), " "))
			line.Reset()
		}
		if c := p.cell(i%p.area.w, i/p.area.w); c != nil {
			line.WriteString(c.Content)
		} else {
			line.WriteByte(' ')
		}
	}
	return strings.Join(append(lines, strings.TrimRight(line.String(), " ")), "\n")
}
func (m *engine) closeTab(i int) {
	if i < 0 || i >= len(m.tabs) {
		return
	}
	t := m.tabs[i]
	for _, p := range slices.Clone(t.panes) {
		if p.id == m.overlayOwner {
			m.overlay.stop()
			m.overlay = nil
		}
		m.remove(t, p)
		p.stop()
	}
	if len(m.tabs) == 0 && !m.showWizard {
		m.wizardToggle()
	}
	m.layout()
}
func (m *engine) key(raw []byte, pasted bool) {
	s := string(raw)
	p := m.visible()
	m.dirty = true
	if pasted {
		if p != nil && (p.modes[2004] || s != "\x1b[200~" && s != "\x1b[201~") {
			p.Write(raw)
		}
		return
	}
	if strings.HasPrefix(s, "\x1b[<") && len(s) > 5 {
		var b, x, y int
		if _, e := fmt.Sscanf(s[3:len(s)-1], "%d;%d;%d", &b, &x, &y); e == nil {
			m.mouse(b, x-1, y-1, s[len(s)-1] == 'm')
		}
		return
	}
	alt := byte(0)
	if len(s) == 2 && s[0] == 27 {
		alt = s[1]
	}
	if strings.HasPrefix(s, "\x1b[") && strings.HasSuffix(s, "u") {
		parts := strings.Split(s[2:len(s)-1], ";")
		n, _ := strconv.Atoi(strings.Split(parts[0], ":")[0])
		mod := 1
		kind := ""
		if len(parts) > 1 {
			v := strings.Split(parts[1], ":")
			mod, _ = strconv.Atoi(v[0])
			if len(v) > 1 {
				kind = v[1]
			}
		}
		if mod == 3 && n > 0 && n < 128 {
			if kind == "3" && strings.ContainsRune("szwv123456789", rune(n)) {
				return
			}
			alt = byte(n)
		}
		if mod == 1 && (p == nil || p.keyboard == 0 || m.menu != nil) {
			switch n {
			case 27:
				s = "\x1b"
			case 13:
				s = "\r"
			case 9:
				s = "\t"
			case 127:
				s = "\x7f"
			}
		}
	}
	if q := m.menu; q != nil {
		switch s {
		case "\x1b", "\x03":
			m.menu = nil
			m.highlight = 0
		case "\x1b[A", "k":
			m.hover(max(0, q.index-1))
		case "\x1b[B", "j":
			m.hover(min(len(q.items)-1, q.index+1))
		case "\r", "\n":
			m.choose()
		}
		return
	}
	if m.showWizard && (alt == 'v' || alt == 'z' || alt >= '1' && alt <= '9') {
		return
	}
	switch {
	case alt == 's':
		m.add = false
		m.wizardToggle()
		return
	case alt == 'w':
		if m.showWizard {
			m.hideWizard()
			if len(m.tabs) == 0 {
				m.quit = true
			}
		} else {
			m.closeTab(m.current)
		}
		return
	case alt == 'z':
		m.zoom()
		return
	case alt == 'v':
		m.image()
		return
	case alt >= '1' && alt <= '9':
		i := int(alt - '1')
		if i < len(m.tabs) {
			m.current = i
			m.hideWizard()
			m.layout()
		}
		return
	}
	if p != nil {
		p.scroll = 0
		io.WriteString(p, s)
	} else if s == "\x1b" || s == "q" || s == "\x03" {
		m.quit = true
	}
}
func (m *engine) mouse(b, x, y int, release bool) {
	press := !release && b&32 == 0 && b&64 == 0
	left := b&3 == 0
	if q := m.menu; q != nil {
		if q.contains(x, y) && y > q.y && y < q.y+q.h-1 {
			m.hover(q.offset + y - q.y - 1)
			if b&64 != 0 {
				m.hover(max(0, min(len(q.items)-1, q.index+1-2*(1-b%2))))
			} else if press && left {
				m.choose()
			}
		} else if press {
			m.menu = nil
			m.highlight = 0
		}
		return
	}
	if d := m.drag; d != nil {
		if release {
			m.drag = nil
			return
		}
		t := m.activeTab()
		if t == nil {
			return
		}
		frac := float64(x+1) / float64(m.width)
		cuts := t.xcuts
		size := m.width
		if d.horizontal {
			frac = float64(y) / float64(max(1, m.height-1))
			cuts = t.ycuts
			size = m.height - 1
		}
		if d.index >= len(cuts) {
			m.drag = nil
			return
		}
		lo, hi := 0., 1.
		if d.index > 0 {
			lo = cuts[d.index-1]
		}
		if d.index+1 < len(cuts) {
			hi = cuts[d.index+1]
		}
		margin := math.Min(4/float64(size), (hi-lo)/3)
		cuts[d.index] = max(lo+margin, min(hi-margin, frac))
		m.layout()
		return
	}
	if y == 0 {
		if press && left {
			for _, h := range m.hit {
				if x >= h.x && x < h.end {
					if m.showWizard && h.action != "wizard" {
						return
					}
					switch h.action {
					case "wizard":
						m.add = false
						m.wizardToggle()
					case "new":
						m.hideWizard()
						m.add = false
						m.wizardToggle()
					case "tab":
						m.current = h.index
						m.hideWizard()
						m.layout()
					case "close":
						m.closeTab(h.index)
					}
					break
				}
			}
		}
		return
	}
	t := m.activeTab()
	p := m.visible()
	if m.showWizard && (p == nil || !p.area.contains(x, y)) {
		return
	}
	if !m.showWizard && t != nil {
		if !t.zoom && press && left {
			for i, edge := range edges(m.width, t.xcuts)[1 : len(t.xcuts)+1] {
				if x == edge-1 {
					m.drag = &divider{false, i}
					return
				}
			}
			for i, edge := range edges(m.height-1, t.ycuts)[1 : len(t.ycuts)+1] {
				if y == edge {
					m.drag = &divider{true, i}
					return
				}
			}
		}
		if !t.zoom {
			for i, v := range t.panes {
				if v.area.contains(x, y) {
					if press {
						t.selected = i
					}
					p = v
					if m.overlay != nil && p.id == m.overlayOwner {
						p = m.overlay
					}
					break
				}
			}
		}
	}
	if press && b&3 == 2 && !m.showWizard {
		m.showMenu(x, y)
		return
	}
	if p == nil {
		return
	}
	a := p.area
	xx, yy := max(0, min(a.w-1, x-a.x)), max(0, min(a.h-1, y-a.y))
	if b&4 == 0 && (p.modes[1000] || p.modes[1002] || p.modes[1003]) {
		if b&32 != 0 && !p.modes[1003] && (!p.modes[1002] || b&3 == 3) {
			return
		}
		if p.modes[1006] {
			end := 'M'
			if release {
				end = 'm'
			}
			fmt.Fprintf(p, "\x1b[<%d;%d;%d%c", b, xx+1, yy+1, end)
		} else if xx < 223 && yy < 223 {
			if release {
				b = 3
			}
			p.Write([]byte{27, '[', 'M', byte(b + 32), byte(xx + 33), byte(yy + 33)})
		}
		return
	}
	if b&64 != 0 {
		if b&1 == 0 {
			p.scroll = min(p.vt.ScrollbackLen(), p.scroll+3)
		} else {
			p.scroll = max(0, p.scroll-3)
		}
		return
	}
	pos := xx + yy*a.w
	if press && left {
		m.selection = &selection{p.id, pos, pos, true}
	} else if s := m.selection; s != nil && s.dragging && s.pane == p.id {
		s.end = pos
		if release {
			s.dragging = false
		}
	}
}
func (m *engine) copyText(s string) { fmt.Print(clipboard.OSC52(s)); go clipboard.Copy(s) }
func (m *engine) notify(s string) {
	s = clean(s)
	m.notice(s)
	switch terminal.Host() {
	case "Kitty":
		fmt.Printf("\x1b]99;i=srv;%s\x1b\\", s)
	case "Foot", "VTE":
		fmt.Printf("\x1b]777;notify;srv;%s\x07", s)
	default:
		fmt.Printf("\x1b]9;%s\x07", s)
	}
}

type network struct{ host, text string }

func (m *engine) probe() {
	p := m.activeTab().active()
	if p == nil || p.spec.Host == "" || m.probing {
		return
	}
	m.probing = true
	go func(host string) { m.emit(network{host, networkStatus(host)}) }(p.spec.Host)
}
