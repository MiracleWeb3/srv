package ui

import (
	"fmt"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/ui/theme"
)

type boardTick struct{}

func boardClock() tea.Cmd {
	return tea.Tick(1400*time.Millisecond, func(time.Time) tea.Msg { return boardTick{} })
}

func (m Model) gridColumns(count int) int { return max(1, min(count, 4, m.w/27)) }
func (m Model) boardIndex(rows []Option) int {
	for i, o := range rows {
		if o.Target == m.serverSelection {
			return i
		}
	}
	return 0
}
func (m Model) drawBoard(c *canvas) {
	rows := m.activeOptions()
	header := AnimatedCrest("⊞ Сетка сессий", float64(m.motion.ambient)*0.18, c.p)
	if c.auto {
		header = theme.Bold("⊞ Сетка сессий", c.p.Accent)
	}
	c.put(1, 0, header)
	if len(rows) == 0 {
		label := m.sessionNote()
		if label == "" {
			label = "Активных сессий пока нет"
		}
		c.put(1, 2, label)
		footer := "N Новая сессия   Alt+P Полный выбор   Esc Назад"
		if m.hasAdminNode() {
			footer = "N Новая сессия   G Доступы   Alt+P Полный выбор   Esc Назад"
			c.put(1, c.h-1, footer)
			c.target(rect{0, c.h - 1, 16, 1}, Ref{Area: "new-session-row"})
			c.target(rect{18, c.h - 1, 9, 1}, Ref{Area: "access", Host: m.accessHost(m.selected())})
		} else {
			c.put(1, c.h-1, footer)
			c.target(rect{0, c.h - 1, 16, 1}, Ref{Area: "new-session-row"})
		}
		return
	}
	cols := m.gridColumns(len(rows))
	height := min(16, max(4, c.h-4))
	visible := cols * max(1, (c.h-2)/height)
	selected := m.boardIndex(rows)
	page := selected / visible * visible
	width := max(1, min(66, (c.w-cols+1)/cols))
	startX := max(0, (c.w-cols*width-(cols-1))/2)
	// Cards sit in the middle of the screen instead of hugging the title and
	// leaving a dead band above the footer.
	count := min(visible, len(rows)-page)
	top := max(1, 1+(c.h-2-(count+cols-1)/cols*height)/2)
	now := time.Now()
	for i := page; i < min(page+visible, len(rows)); i++ {
		o := rows[i]
		s, _ := m.session(o.Target)
		x, y := startX+(i-page)%cols*(width+1), top+(i-page)/cols*height
		r := rect{x, y, width, height}
		baseName := command.Clean(projectName(s.Dir) + " · " + s.Agent)
		customName := command.Clean(strings.TrimSpace(s.Name))
		name := baseName
		if customName != "" {
			name = customName
		}
		borderColor := ""
		if s.Waiting {
			borderColor = c.p.Warn
		}
		c.frameColor(r, "", borderColor, i == selected)
		c.target(r, o.Target)
		label := fmt.Sprintf("%d  %s", i+1, name)
		if i == selected {
			c.put(x+1, y+1, ansi.NewStyle().Bold().Reverse(true).Styled(fit("▸ "+label, width-2)))
		} else {
			c.small(r, y+1, label)
		}
		busy := s.Updated > 0 && now.Sub(time.UnixMilli(s.Updated)) < 4*time.Second
		var metaParts []string
		if busy {
			if bars := ActivityBars(i, m.motion.ambient, true, c.p); bars != "" {
				metaParts = append(metaParts, bars)
			}
		}
		if w := command.Clean(strings.TrimSpace(s.Worker)); w != "" {
			badge := theme.Badge("["+w+"]", c.p.Accent, c.p.Dim)
			if c.auto {
				badge = "[" + w + "]"
			}
			metaParts = append(metaParts, badge)
		}
		if customName != "" {
			metaParts = append(metaParts, theme.Paint(baseName+" · "+o.Hint+" · "+o.Target.Host, c.p.Muted))
		} else {
			metaParts = append(metaParts, theme.Paint(o.Hint+" · "+o.Target.Host, c.p.Muted))
		}
		if y+2 > r.y && y+2 < r.y+r.h-1 {
			c.put(r.x+2, y+2, ansi.Truncate(strings.Join(metaParts, " "), max(0, r.w-4), "…"))
		}
		for j, line := range s.Preview[max(0, len(s.Preview)-min(8, max(0, height-4))):] {
			c.small(r, y+j+3, command.Clean(line))
		}
	}
	target := rows[selected].Target
	session, _ := m.session(target)
	if m.hasAdminNode() {
		prefix := fmt.Sprintf("▸ %d/%d  %s · %s   1–9 Открыть   ↑↓←→ Выбор   Enter   ", selected+1, len(rows), target.Host, compactPath(command.Clean(session.Dir), max(8, c.w-74)))
		c.put(1, c.h-1, prefix)
		gx := 1 + ansi.StringWidth(prefix)
		if gx+9 < c.w {
			gx = c.button(gx, c.h-1, c.w-1, "G Доступы", Ref{Area: "access", Host: m.accessHost(target)}) + 3
		}
		if gx+9 <= c.w {
			c.put(gx, c.h-1, "Esc Назад")
		}
	} else {
		c.put(1, c.h-1, fmt.Sprintf("▸ %d/%d  %s · %s   1–9 Открыть   ↑↓←→ Выбор   Enter   Esc Назад", selected+1, len(rows), target.Host, compactPath(command.Clean(session.Dir), max(8, c.w-62))))
	}
}

func (m *Model) boardKey(e tea.KeyMsg) tea.Cmd {
	rows := m.activeOptions()
	k := e.String()
	if k == "esc" || k == "q" || k == "ctrl+c" {
		return tea.Quit
	}
	if strings.ToLower(k) == "g" && m.hasAdminNode() {
		host := m.accessHost(m.selected())
		if len(rows) > 0 {
			host = m.accessHost(rows[m.boardIndex(rows)].Target)
		}
		return m.action(Ref{Area: "access", Host: host})
	}
	if len(rows) == 0 {
		switch k {
		case "n", "enter":
			m.board, m.step = false, serverStep
			return m.newSession()
		case "p", "s":
			m.board, m.step = false, serverStep
			return nil
		case "r":
			return m.refreshSessions(true)
		}
		return nil
	}
	i := m.boardIndex(rows)
	if len(k) == 1 && k[0] >= '1' && k[0] <= '9' && int(k[0]-'1') < len(rows) {
		// The digit opens straight away: from the grid the number is the
		// quickest way into window 1, not just a cursor move.
		m.serverSelection = rows[k[0]-'1'].Target
		return m.openSessions(m.serverSelection, "tab")
	}
	switch k {
	case "enter":
		return m.openSessions(rows[i].Target, "tab")
	case "e", "E", "f2":
		m.openRenameSession(rows[i].Target)
		return nil
	case "up", "k":
		i -= m.gridColumns(len(rows))
	case "down", "j":
		i += m.gridColumns(len(rows))
	case "left", "h":
		i--
	case "right", "l":
		i++
	default:
		return nil
	}
	m.serverSelection = rows[max(0, min(len(rows)-1, i))].Target
	return nil
}
