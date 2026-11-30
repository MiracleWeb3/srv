package ui

import (
	"fmt"
	"github.com/charmbracelet/lipgloss"
	"github.com/charmbracelet/x/ansi"
	"math"
	"slices"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/terminal"
	"srv.local/launcher/internal/ui/theme"
	"strconv"
	"strings"
	"time"
)

type rect struct{ x, y, w, h int }

func (r rect) has(x, y int) bool { return x >= r.x && x < r.x+r.w && y >= r.y && y < r.y+r.h }

type hit struct {
	rect
	ref Ref
}
type canvas struct {
	auto   bool
	motion motion
	w, h   int
	lines  []string
	hits   []hit
	p      theme.Palette
}

func fit(s string, n int) string {
	n = max(0, n)
	s = ansi.Truncate(s, n, "…")
	return s + strings.Repeat(" ", max(0, n-ansi.StringWidth(s)))
}

func compactPath(s string, width int) string {
	n := ansi.StringWidth(s)
	if n <= width {
		return s
	}
	head := width / 3
	return ansi.Cut(s, 0, head) + "…" + ansi.Cut(s, n-(width-head-1), n)
}
func (c *canvas) wave(phase float64) string {
	if c.auto {
		return c.p.Accent
	}
	return c.motion.wave(phase)
}
func (c *canvas) put(x, y int, s string) {
	if y < 0 || y >= c.h || x < 0 || x >= c.w {
		return
	}
	s = ansi.Truncate(s, c.w-x, "")
	n := ansi.StringWidth(s)
	old := c.lines[y]
	c.lines[y] = ansi.Cut(old, 0, x) + strings.Repeat(" ", max(0, x-ansi.StringWidth(old))) + s + ansi.Cut(old, x+n, c.w)
}
func (c *canvas) target(r rect, k Ref) {
	if r.w > 0 && r.h > 0 {
		c.hits = append(c.hits, hit{r, k})
	}
}
func (c *canvas) at(x, y int) (Ref, bool) {
	for i := len(c.hits) - 1; i >= 0; i-- {
		if c.hits[i].has(x, y) {
			return c.hits[i].ref, true
		}
	}
	return Ref{}, false
}
func (c *canvas) frame(r rect, title string, active bool) {
	c.frameColor(r, title, "", active)
}
func (c *canvas) frameColor(r rect, title, override string, active bool) {
	color := c.p.Line
	if override != "" {
		color = override
	} else if active {
		color = c.p.Accent
		if !c.motion.now.IsZero() {
			color = c.wave(0)
		}
	}
	top := "╭─ " + ansi.Truncate(title, r.w-6, "…") + " "
	top += strings.Repeat("─", max(0, r.w-1-ansi.StringWidth(top))) + "╮"
	paintEdge := func(edge string, phase float64) string {
		if !active || override != "" || c.motion.now.IsZero() {
			return theme.Paint(edge, color)
		}
		var b strings.Builder
		for x := 0; x < r.w; x += 12 {
			b.WriteString(theme.Paint(ansi.Cut(edge, x, x+12), c.wave(phase+float64(x)/float64(r.w))))
		}
		return b.String()
	}
	c.put(r.x, r.y, paintEdge(top, 0))
	for y := 1; y < r.h-1; y++ {
		c.put(r.x, r.y+y, theme.Paint("│", color)+strings.Repeat(" ", r.w-2)+theme.Paint("│", color))
	}
	c.put(r.x, r.y+r.h-1, paintEdge("╰"+strings.Repeat("─", r.w-2)+"╯", 0.7))
}
func (c *canvas) row(r rect, y int, t string, sel bool, key Ref) {
	if y <= r.y || y >= r.y+r.h-1 {
		return
	}
	t = c.motion.morph(t, y)
	s := fit("  "+t, r.w-2)
	if sel {
		p := c.p
		if !c.motion.now.IsZero() {
			age := float64(c.motion.now.Sub(c.motion.cursor)) / float64(125*time.Millisecond)
			if age >= 0 && age < 1 {
				p.Surface = blend(0x20202d, 0x414158, age)
			}
			p.Text = c.motion.wave(0.3)
		}
		s = theme.Selected(fit("▸ "+t, r.w-2), p)
	} else {
		if key == c.motion.oldRow && c.motion.now.Sub(c.motion.cursor) < 125*time.Millisecond && !c.motion.cursor.IsZero() {
			p := c.p
			p.Surface = blend(0x363648, 0x1e1e2e, math.Max(0, float64(c.motion.now.Sub(c.motion.cursor))/float64(125*time.Millisecond)))
			s = theme.Selected(s, p)
		} else {
			s = theme.Paint(s, c.p.Text)
		}
	}
	c.put(r.x+1, y, s)
	c.target(rect{r.x + 1, y, r.w - 2, 1}, key)
}
func (c *canvas) small(r rect, y int, s string) {
	if y > r.y && y < r.y+r.h-1 {
		c.put(r.x+2, y, theme.Paint(ansi.Truncate(s, r.w-4, "…"), c.p.Muted))
	}
}
func (m Model) preview() string {
	p := m.launchPlan()
	if len(p.Extra) > 0 {
		return p.Preview()
	}
	return command.Line(p.First()...)
}
func offset(sel, count, cap int) int { return max(0, min(sel-max(1, cap)+1, count-cap)) }

var stepTitles = [...]string{"Сервер", "Папка проекта", "Запуск агента"}
var layoutNames = map[string]string{"Single": "Новая вкладка", "Current": "Добавить в текущий экран (Сплит/Сетка)", "Split 65/35": "Сплит: Агент + Терминал (65/35)"}

func onOff(v bool) string {
	if v {
		return "ВКЛ"
	}
	return "ВЫКЛ"
}

func (c *canvas) button(x, y, limit int, label string, r Ref) int {
	color := c.p.Secondary
	if r.Area == c.motion.button && !c.motion.flash.IsZero() && c.motion.now.Sub(c.motion.flash) < 200*time.Millisecond {
		color = c.wave(2)
		phase := max(0, min(3, int(c.motion.now.Sub(c.motion.flash)/(50*time.Millisecond))))
		if strings.HasSuffix(label, "ВЫКЛ") {
			phase = 3 - phase
		}
		label = [...]string{"[●──○] ", "[○▸─○] ", "[○─▸○] ", "[○──●] "}[phase] + label
	}
	label = ansi.Truncate(label, max(0, limit-x), "…")
	c.put(x, y, theme.Paint(label, color))
	n := ansi.StringWidth(label)
	c.target(rect{x, y, n, 1}, r)
	return x + n
}

func (m Model) steps(c *canvas, x, y, width int) {
	short := width < 78
	var parts []string
	for i, title := range stepTitles {
		s := fmt.Sprintf("[Шаг %d: %s]", i+1, title)
		if short {
			s = fmt.Sprintf("%d %s", i+1, []string{"Сервер", "Папка", "Агент"}[i])
		}
		if wizardStep(i) == m.step {
			s = theme.Bold(s, c.p.Accent)
		} else {
			s = theme.Paint(s, c.p.Muted)
		}
		parts = append(parts, s)
	}
	var chain strings.Builder
	for i, part := range parts {
		if i > 0 {
			crossed := int(m.step)
			if c.motion.direction < 0 {
				crossed++
			}
			arrow := theme.Paint(" ━━› ", c.p.Line)
			if !c.motion.transition.IsZero() && i == crossed {
				arrow = theme.Paint(" ━━▸ ", c.wave(c.motion.pos))
			}
			chain.WriteString(arrow)
		}
		chain.WriteString(part)
	}
	c.put(x, y, chain.String())
	path := ""
	if m.step >= folderStep {
		path = "✓ " + m.host
	}
	if m.step == agentStep {
		if len(m.marked) > 1 {
			path += fmt.Sprintf("    ✓ Папок: %d · в одной сетке", len(m.marked))
		} else {
			path += "    ✓ " + m.launchPlan().Repo
		}
	}
	if path != "" {
		c.put(x, y+1, theme.Paint(compactPath(path, width), c.p.Muted))
	}
}

func (c *canvas) accentButton(x, y, limit int, label string, r Ref) int {
	avail := max(0, limit-x)
	if avail == 0 {
		return x
	}
	var rendered string
	if c.auto {
		rendered = theme.Bold(ansi.Truncate(label, avail, "…"), c.p.Accent)
	} else {
		rendered = theme.Badge(ansi.Truncate(label, max(0, avail-2), "…"), c.p.Accent, c.p.Dim)
		if ansi.StringWidth(rendered) > avail {
			rendered = ansi.Truncate(rendered, avail, "…")
		}
	}
	c.put(x, y, rendered)
	n := ansi.StringWidth(rendered)
	c.target(rect{x, y, n, 1}, r)
	return x + n
}

func (m Model) drawOptions(c *canvas, r rect) {
	x, y, end := r.x, r.y, r.x+r.w
	if m.step == serverStep {
		next := c.button(x, y, end, "[+] Новая сессия", Ref{Area: "new-session"})
		if next+14 <= end {
			next = c.button(next+2, y, end, "[N] + Сервер", Ref{Area: "add"})
		}
		if m.hasAdminNode() && next+14 <= end {
			c.accentButton(next+2, y, end, "[G] Доступы", Ref{Area: "access", Host: m.accessHost(m.selected())})
		}
		return
	}
	next := c.button(x, y, end, "Фон · на сервере", Ref{Area: "persist"})
	if r.w >= 67 {
		next += 5
	} else {
		next = x
		y++
	}
	if len(m.marked) > 1 {
		c.button(next, y, end, fmt.Sprintf("[S] Новая вкладка · сетка из %d окон", len(m.marked)), Ref{Area: "cycle-layout"})
	} else {
		c.button(next, y, end, "[S] Режим окна: "+layoutNames[m.layout], Ref{Area: "cycle-layout"})
	}
	y++
	next = c.button(x, y, end, "[W] Изоляция Git Worktree: "+onOff(m.tree), Ref{Area: "tree"})
	if m.step == folderStep && m.canManageAccess(m.host) && next+15 <= end {
		c.accentButton(next+3, y, end, "[G] Доступы", Ref{Area: "access", Host: m.host})
	}
	y++
	next = c.button(x, y, end, "[P] Порты:", Ref{Area: "ports"}) + 1
	ports := m.portOptions()
	if len(ports) == 0 {
		c.put(next, y, theme.Paint("не заданы", c.p.Muted))
		return
	}
	for i, p := range ports {
		label := p.Label + " (" + strings.ToLower(p.Hint) + ")"
		reserve := 0
		if i < len(ports)-1 {
			reserve = 7
		}
		if next+ansi.StringWidth(label)+reserve > end {
			c.button(next, y, end, "[ещё]", Ref{Area: "ports"})
			break
		}
		next = c.button(next, y, end, label, p.Target) + 2
	}
}

func (m Model) scene() *canvas {
	c := &canvas{auto: m.cfg.Theme == "auto", motion: m.motion, w: m.w, h: m.h, lines: make([]string, m.h), p: theme.All[m.cfg.Theme]}
	if m.w == 0 || m.h == 0 {
		return c
	}
	if m.picker {
		m.dialog(c)
		return c
	}
	if m.board {
		m.drawBoard(c)
		if m.modal != nil {
			m.dialog(c)
		}
		return c
	}
	if m.w < 40 || m.h < 16 {
		m.compactScene(c)
		return c
	}
	list := m.items()
	width := min(96, m.w)
	inner := width - 4
	optRows := 3
	if inner < 67 {
		optRows++
	}
	if m.step == serverStep {
		optRows = 1
	}
	footerRows := 2
	if inner < 57 {
		footerRows = 3
	}
	// Reserve each control's rows before sizing the list, even in an overlay.
	overhead := 3 + 2 + 1 + optRows + 1 + footerRows
	height := min(20, m.h)
	maxRows := max(1, height-overhead)
	editRows := 0
	if m.pathInput != nil {
		editRows = 1
	}
	rows := min(maxRows-editRows, len(list))
	x, y := (m.w-width)/2, (m.h-height)/2
	left := x + 2
	crest := AnimatedCrest("SRV", float64(m.motion.ambient)*0.18, c.p)
	if c.auto {
		crest = theme.Bold("SRV", c.p.Accent)
	}
	c.put(left, y, crest)
	masters := map[int]bool{}
	for _, n := range m.nodes {
		if n.meta.PID > 0 {
			masters[n.meta.PID] = true
		}
	}
	mark := "○"
	if m.socket {
		mark = "●"
	}
	engine := terminal.Label()
	status := fmt.Sprintf("Engine: %s %s  ·  SSH %d", engine, mark, len(masters))
	statusX := x + width - 2 - ansi.StringWidth(status)
	c.put(statusX, y, theme.Paint(status, c.p.Muted))
	if m.hasNodeServer() && (m.step != folderStep || m.server().IsNode()) {
		pillLabel := fmt.Sprintf("NODE %d", m.nodeServerCount())
		pill := theme.Badge(pillLabel, c.p.Good, c.p.Dim)
		if c.auto {
			pill = theme.Paint("["+pillLabel+"]", c.p.Good)
		}
		pillX := left + ansi.StringWidth(crest) + 2
		pillW := ansi.StringWidth(pill)
		if pillX+pillW+2 <= statusX {
			c.put(pillX, y, pill)
			if (m.step != folderStep && m.hasAdminNode()) || (m.step == folderStep && m.canManageAccess(m.host)) {
				c.target(rect{pillX, y, pillW, 1}, Ref{Area: "access", Host: m.accessHost(m.selected())})
			}
		}
	}
	m.steps(c, left, y+1, inner)
	box := rect{x, y + 3, width, rows + editRows + 2}
	if !m.motion.transition.IsZero() {
		d := int(math.Round(4 * (1 - m.motion.pos)))
		box.w -= 2 * d
		if m.motion.direction > 0 {
			box.x += 2 * d
		}
	}
	if m.pathInput != nil && rows == 0 {
		box.h++
	}
	title := []string{"Активные сессии", "Выберите папку или активную сессию", "Выберите агента"}[m.step]
	if m.step == serverStep {
		title += fmt.Sprintf(" · %d", len(m.activeOptions()))
	}
	if m.step == folderStep && m.pathInput == nil {
		title = "Папки и сессии · Space отметить"
		if len(m.marked) > 0 {
			title += fmt.Sprintf(" (%d)", len(m.marked))
		}
	}
	sel := m.cursor(list)
	if m.pathInput != nil {
		title = "Введите путь к папке"
	} else if rows < len(list) {
		title += fmt.Sprintf("   %d/%d", sel+1, len(list))
	}
	c.frame(box, title, m.modal == nil)
	c.target(box, Ref{Area: "list"})
	start := offset(sel, len(list), rows)
	if m.pathInput != nil {
		start = 0
		c.put(left, box.y+1, theme.Bold("Путь  "+m.pathInput.view(inner-6), c.p.Accent))
		if rows == 0 {
			c.small(box, box.y+2, "Совпадений нет · Enter примет этот путь")
		}
	}
	for i, v := range list[start : start+rows] {
		label := v.Label
		if v.Target.Area == "project" {
			label = compactPath(label, width-8)
			if m.pathInput == nil {
				label = m.folderMarker(v.Target.Key) + label
			}
		}
		if v.Hint != "" {
			// Keep the actual path readable. Supplementary info has its own column.
			col := min(width*2/3, width-ansi.StringWidth(v.Hint)-6)
			if col >= ansi.StringWidth(label)+2 {
				label = fit(label, col) + v.Hint
			} else if v.Target.Area == "managed" && col > 5 {
				label = fit(ansi.Truncate(label, col-2, "…"), col) + v.Hint
			}
		}
		c.row(box, box.y+1+editRows+i, label, i+start == sel && m.modal == nil && m.pathInput == nil, v.Target)
		if v.Target.Area == "project" && m.pathInput == nil {
			c.target(rect{box.x + 3, box.y + 1 + i, 3, 1}, Ref{"mark-folder", m.host, v.Target.Key})
		}
	}
	row := y + 3 + maxRows + 2 + 1
	if m.pathInput != nil {
		next := c.button(left, row, x+width, "Enter Сохранить путь", Ref{Area: "submit-path"})
		c.button(next+3, row, x+width, "Esc Отмена", Ref{Area: "cancel-path"})
		c.put(left, row+1, theme.Paint(ansi.Truncate(m.status, inner, "…"), c.p.Muted))
		if m.modal != nil {
			m.dialog(c)
		}
		return c
	}
	m.drawOptions(c, rect{left, row, inner, optRows})
	row += optRows
	note := strings.Join(strings.Fields(m.status), " ")
	if note == "" && m.step == serverStep {
		note = m.sessionNote()
		n := m.nodes[m.host].meta
		if note == "" && n.Address != "" {
			note = n.User + " @ " + n.Address
		}
	}
	c.put(left, row, theme.Paint(ansi.Truncate(note, inner, "…"), c.p.Muted))
	row++
	enter := []string{"Enter Далее", "Enter Далее", "Enter Запуск"}[m.step]
	if m.selected().Area == "managed" {
		enter = "Enter Подключиться"
	}
	if m.step == folderStep {
		switch m.selected().Area {
		case "manual-row":
			enter = "Enter Ввести путь"
		case "live-select":
			enter = "Enter Вернуться"
		case "scan-row":
			enter = "Enter Найти папки"
		}
	}
	back := "Backspace Назад"
	if m.step == serverStep {
		back = "Backspace Выход"
	}
	txt := "↑/↓ Выбор   "
	c.put(left, row, theme.Paint(txt, c.p.Muted))
	next := left + ansi.StringWidth(txt)
	if m.step == agentStep {
		c.put(next, row, theme.Paint(enter, c.p.Secondary))
		next += ansi.StringWidth(enter)
	} else {
		next = c.button(next, row, x+width, enter, Ref{Area: "next"})
	}
	if footerRows == 2 {
		c.button(next+3, row, x+width, back, Ref{Area: "previous"})
	} else {
		row++
		c.button(left, row, x+width, back, Ref{Area: "previous"})
	}
	row++
	help := "S Сплит   W Worktree   P Порты"
	if m.step == serverStep {
		if m.selected().Area == "fleet" {
			help = "N + Сервер   X/Del Удалить   + Новая"
		} else {
			help = "Space Отметить   S Сплит   X/Del Завершить   N Сервер"
		}
	}
	if m.step == agentStep {
		if nPresets := min(9, len(m.visiblePresets())); nPresets > 0 {
			help = fmt.Sprintf("1–%d Быстрый старт агента   ", nPresets) + help
		}
	}
	if ansi.StringWidth(help) > inner {
		help = "S Сплит  W Git  P Порты"
		if m.step == serverStep {
			if m.selected().Area == "fleet" {
				help = "N + Сервер  X Удалить  + Новая"
			} else {
				help = "Space Выбор  S Сплит  X Стоп  N Сервер"
			}
		} else if m.step == agentStep {
			if nPresets := min(9, len(m.visiblePresets())); nPresets > 0 {
				help = "1–" + strconv.Itoa(nPresets) + " Старт  " + help
			}
		}
	}
	if m.step == folderStep {
		end := x + width - 2
		gap := 3
		if m.server().IsNode() && inner < 84 {
			gap = 2
		}
		n := c.button(left, row, end, "/ Ввести путь", Ref{Area: "type-path"}) + gap
		cur := m.selected()
		if cur.Area == "project" {
			n = c.button(n, row, end, "X Скрыть папку", Ref{"hide-folder", m.host, cur.Key}) + gap
		} else {
			c.put(n, row, theme.Paint("X Скрыть папку", c.p.Muted))
			n += ansi.StringWidth("X Скрыть папку") + gap
		}
		if m.server().IsNode() && n+10 <= end {
			dir := ""
			if cur.Area == "project" {
				dir = cur.Key
			}
			n = c.button(n, row, end, "O Подпапки", Ref{Area: "browse-dir", Host: m.host, Key: dir}) + gap
		}
		if n+7 <= end {
			n = c.button(n, row, end, "F Найти папки", Ref{Area: "scan"}) + gap
		}
		if m.canManageAccess(m.host) && n+9 <= end {
			n = c.button(n, row, end, "G Доступы", Ref{Area: "access", Host: m.host}) + gap
		}
		if n+12 <= end {
			c.put(n, row, theme.Paint("Space Отметить", c.p.Secondary))
		}
	} else if m.step == serverStep && m.hasAdminNode() {
		end := x + width - 2
		base := help
		if ansi.StringWidth(base)+11 <= inner {
			c.put(left, row, theme.Paint(base, c.p.Muted))
			c.button(left+ansi.StringWidth(base)+2, row, end, "G Доступы", Ref{Area: "access", Host: m.accessHost(m.selected())})
		} else {
			c.button(left, row, end, "G Доступы", Ref{Area: "access", Host: m.accessHost(m.selected())})
		}
	} else {
		c.put(left, row, theme.Paint(ansi.Truncate(help, inner, "…"), c.p.Muted))
	}
	if m.modal != nil {
		m.dialog(c)
	}
	return c
}
func (m Model) folderMarker(dir string) string {
	if slices.Contains(m.marked, dir) {
		return "[✓] "
	}
	return "[ ] "
}

// In a grid the launcher overlay can be smaller than the full wizard.
func (m Model) compactScene(c *canvas) {
	if c.w < 20 || c.h < 8 {
		c.put(0, 0, "Alt+Z · развернуть")
		return
	}
	header := fmt.Sprintf("Шаг %d · %s", m.step+1, stepTitles[m.step])
	if len(m.marked) > 0 {
		header += fmt.Sprintf(" · ✓ %d", len(m.marked))
	}
	c.put(1, 0, theme.Bold(header, c.p.Accent))
	box := rect{0, 1, c.w, c.h - 5}
	c.frame(box, []string{"Активные сессии", "Папки", "Агент"}[m.step], m.modal == nil)
	c.target(box, Ref{Area: "list"})
	list := m.items()
	first := box.y + 1
	if m.pathInput != nil {
		c.put(2, first, "/ "+m.pathInput.view(c.w-5))
		first++
	}
	capacity := max(0, box.y+box.h-1-first)
	index := m.cursor(list)
	start := offset(index, len(list), capacity)
	for i := start; i < min(len(list), start+capacity); i++ {
		o := list[i]
		mark := o.Target.Area == "project" && m.pathInput == nil
		if mark {
			o.Label = m.folderMarker(o.Target.Key) + o.Label
		}
		if o.Target.Area == "managed" && c.w > 37 {
			o.Label = ansi.Truncate(o.Label, c.w-ansi.StringWidth(o.Hint)-7, "…") + " " + o.Hint
		}
		y := first + i - start
		c.row(box, y, o.Label, i == index && m.pathInput == nil && m.modal == nil, o.Target)
		if mark {
			c.target(rect{3, y, 3, 1}, Ref{"mark-folder", m.host, o.Target.Key})
		}
	}
	y := box.y + box.h
	if m.pathInput != nil {
		c.button(1, y, c.w, "Enter Сохранить", Ref{Area: "submit-path"})
		c.button(1, y+1, c.w, "Esc Отмена", Ref{Area: "cancel-path"})
	} else {
		mode := map[string]string{"Single": "Новая вкладка", "Current": "В текущий экран", "Split 65/35": "Агент + shell 65/35"}[m.layout]
		if len(m.marked) > 1 {
			mode = fmt.Sprintf("Сетка · %d окон", len(m.marked))
		}
		if r := m.selected(); r.Area == "managed" {
			r.Area = "attach-split"
			n := c.button(1, y, c.w, "S Сплит", r)
			r.Area = "delete"
			c.button(n+2, y, c.w, "X Завершить", r)
		} else if m.step == serverStep {
			n := c.button(1, y, c.w, "+ Новая сессия", Ref{Area: "new-session"})
			if n+10 <= c.w {
				n = c.button(n+2, y, c.w, "N Сервер", Ref{Area: "add"})
			}
			if m.hasAdminNode() && n+11 <= c.w {
				c.button(n+2, y, c.w, "G Доступы", Ref{Area: "access", Host: m.accessHost(m.selected())})
			}
		} else {
			c.button(1, y, c.w, "[S] "+mode, Ref{Area: "cycle-layout"})
		}
		if m.step != serverStep {
			n := c.button(1, y+1, c.w, "Фон на сервере", Ref{Area: "persist"}) + 1
			n = c.button(n, y+1, c.w, "W Git "+onOff(m.tree), Ref{Area: "tree"}) + 1
			c.button(n, y+1, c.w, "P Порты", Ref{Area: "ports"})
		}
		label := "Enter Далее"
		if m.step == agentStep {
			label = "Enter Запуск"
		}
		n := c.button(1, y+2, c.w, label, Ref{Area: "next"}) + 2
		if m.step == folderStep {
			if m.canManageAccess(m.host) && n+9 <= c.w {
				n = c.button(n, y+2, c.w, "G Доступы", Ref{Area: "access", Host: m.host}) + 2
			}
			if n+14 <= c.w {
				c.put(n, y+2, theme.Paint("Space Отметить", c.p.Secondary))
			}
		} else {
			c.button(n, y+2, c.w, "Esc Назад", Ref{Area: "previous"})
		}
	}
	c.put(1, c.h-1, theme.Paint(ansi.Truncate(strings.Join(strings.Fields(m.status), " "), c.w-2, "…"), c.p.Muted))
	if m.modal != nil {
		m.dialog(c)
	}
}
func (m Model) View() string { return terminal.FrameView(m.scene().lines, m.w, m.h) }
func wrap(s string, n int) []string {
	v := lipgloss.NewStyle().Width(max(1, n)).Render(s)
	return strings.Split(v, "\n")
}
func (m Model) dialog(c *canvas) {
	p := m.modal
	if p == nil || c.w < 12 || c.h < 5 {
		return
	}
	c.hits = nil
	if p.kind == "access" && p.access != nil {
		p.access.draw(c)
		return
	}
	opts := m.options()
	width := min(c.w-2, 68)
	height := min(c.h-2, max(5, min(14, len(opts)+5)))
	if p.kind == "pick" || p.kind == "context" {
		width = min(c.w-2, 36)
		height = min(c.h-2, len(opts)+3)
	}
	if p.kind == "add" {
		height = min(c.h-2, 11)
	}
	if p.kind == "browse-dir" {
		height = min(c.h-2, max(7, min(16, len(opts)+5)))
	}
	if p.kind == "exec" || p.kind == "rename" {
		height = 5
	}
	if p.kind == "confirm" {
		height = 6
	}
	if p.kind == "result" {
		if p.wrapWidth != width-4 || p.wrapped == nil {
			p.wrapWidth = width - 4
			p.wrapped = wrap(p.body, p.wrapWidth)
		}
		height = min(c.h-2, max(6, min(22, len(p.wrapped)+4)))
	}
	x := (c.w - width) / 2
	y := (c.h - height) / 2
	if p.kind == "context" {
		x = max(0, min(p.x, c.w-width))
		y = max(0, min(p.y, c.h-height))
	}
	r := rect{x, y, width, height}
	c.frame(r, p.title, true)
	c.target(r, Ref{Area: "modal-bg"})
	row := y + 1
	if p.kind == "result" {
		lines := p.wrapped
		start := min(p.scroll, max(0, len(lines)-(height-3)))
		for i := start; i < len(lines) && row < y+height-2; i++ {
			c.put(x+2, row, ansi.Truncate(lines[i], width-4, "…"))
			row++
		}
		c.small(r, y+height-2, "↑↓ прокрутка   y копировать   Esc")
		return
	}
	if p.kind == "add" {
		nodeLbl, sshLbl := "[● HTTPS-узел]", "[○ SSH-сервер]"
		if !p.addNode {
			nodeLbl, sshLbl = "[○ HTTPS-узел]", "[● SSH-сервер]"
		}
		nx := c.button(x+2, row, x+width-2, nodeLbl, Ref{Area: "add-mode", Key: "node"}) + 2
		c.button(nx, row, x+width-2, sshLbl, Ref{Area: "add-mode", Key: "ssh"})
		row += 2
		var labels, placeholders []string
		if p.addNode {
			labels = []string{"Ссылка / URL", "Токен", "Алиас"}
			placeholders = []string{"https://host/?key=... или https://host", "авто из ссылки или вручную", "авто из домена (опц.)"}
		} else {
			labels = []string{"Алиас", "Адрес SSH", "Группа", "Папка"}
			placeholders = []string{"prod", "user@ip[:port] (опц., иначе из ~/.ssh)", "PROD", "~"}
		}
		for i, label := range labels {
			v := p.fields[i]
			if i == p.field {
				v += "▏"
			} else if v == "" {
				v = placeholders[i]
			}
			c.row(r, row, fmt.Sprintf("%-13s %s", label, v), i == p.field, Ref{Area: "field", Key: strconv.Itoa(i)})
			row++
		}
		if p.addErr != "" && row < y+height-2 {
			c.put(x+2, row, theme.Paint(ansi.Truncate("✕ "+p.addErr, width-4, "…"), c.p.Warn))
		}
		btn := "[ Подключить ]"
		if !p.addNode {
			btn = "[ Сохранить ]"
		}
		c.small(r, y+height-2, btn+"   Ctrl+T тип   Tab поле   Esc")
		c.target(rect{x + 2, y + height - 2, ansi.StringWidth(btn), 1}, Ref{Area: "submit"})
		return
	}
	if p.kind == "exec" || p.kind == "rename" || p.kind == "palette" || p.kind == "filter" {
		c.put(x+2, row, theme.Bold(ansi.Truncate("› "+p.input+"▏", width-4, "…"), c.p.Accent))
		row++
		if p.kind == "exec" {
			c.small(r, row, p.body)
			c.small(r, y+height-2, "[ Выполнить ]   Enter")
			c.target(rect{x + 2, y + height - 2, 13, 1}, Ref{Area: "submit"})
			return
		}
		if p.kind == "rename" {
			c.small(r, row, p.body)
			c.small(r, y+height-2, "[ Сохранить ]   Enter · пусто = сбросить · Esc")
			c.target(rect{x + 2, y + height - 2, 13, 1}, Ref{Area: "submit"})
			return
		}
	}
	if p.kind == "confirm" || p.kind == "missing-dir" || p.kind == "browse-dir" {
		c.small(r, row, p.body)
		row++
	}
	cap := max(1, y+height-2-row)
	start := offset(p.index, len(opts), cap)
	for i := start; i < min(len(opts), start+cap); i++ {
		s := opts[i].Label
		if opts[i].Hint != "" {
			s += "   · " + opts[i].Hint
		}
		c.row(r, row, s, i == p.index, Ref{Area: "choose", Key: strconv.Itoa(i)})
		row++
	}
	if len(opts) == 0 {
		if p.kind == "browse-dir" {
			c.small(r, row, "Загрузка…")
		} else {
			c.small(r, row, "Нет совпадений")
		}
	}
	if p.kind == "ports" {
		c.small(r, y+height-2, "Enter / P переключить   Esc назад")
	} else if p.kind == "browse-dir" {
		c.small(r, y+height-2, "Enter открыть   Space выбрать   Backspace вверх   Esc")
	} else {
		c.small(r, y+height-2, "Enter выбрать   Esc закрыть")
	}
}
