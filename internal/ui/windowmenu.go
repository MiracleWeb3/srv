package ui

import (
	"encoding/json"
	"fmt"
	"os"
	"strconv"
	"strings"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/kitty"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/ui/theme"
)

type menuItem struct {
	key, label string
	target     int
	detail     string
}
type windowMenu struct {
	actions, tabs                                []menuItem
	targets                                      bool
	index, first, detailPage, pos, w, h, preview int
	owner                                        string
	choice                                       *kitty.Choice
	note                                         string
}

var positions = []string{"right", "bottom", "grid"}
var positionNames = []string{"Справа", "Снизу", "В сетку"}

func WindowMenu(source, file string) error {
	screen, e := kitty.ScreenFor(source)
	if e != nil {
		return e
	}
	m := &windowMenu{owner: os.Getenv("KITTY_WINDOW_ID")}
	add := func(key, label string) { m.actions = append(m.actions, menuItem{key: key, label: label}) }
	add("zoom", "🔍 Развернуть окно на весь экран / Вернуть в сетку")
	if len(screen.Source.Groups) > 1 {
		add("detach", "↗ Вынести окно в отдельную вкладку")
	}
	for i, t := range screen.Tabs {
		if t.ID == screen.Source.ID {
			continue
		}
		title := strings.Join(strings.Fields(command.Clean(t.Title)), " ")
		m.tabs = append(m.tabs, menuItem{key: "move", label: fmt.Sprintf("%d  %s", i+1, title), target: t.ID, detail: t.Summary()})
	}
	if len(m.tabs) > 0 {
		add("move", "⊞ Перенести окно в существующую вкладку…")
		add("gather", "⊞ Собрать все открытые вкладки в одну сетку (Grid)")
	}
	if len(screen.Source.Groups) > 1 {
		add("swap", "⇄ Поменять окна местами в этой вкладке…")
	}
	for i, key := range []string{"copy", "paste", "interrupt", "clear", "new", "split"} {
		add(key, launcher.TerminalItems[i])
	}
	defer m.highlight(0)
	_, e = tea.NewProgram(m, tea.WithAltScreen(), tea.WithMouseAllMotion()).Run()
	if e != nil || m.choice == nil {
		return e
	}
	b, e := json.Marshal(m.choice)
	if e != nil {
		return e
	}
	return os.WriteFile(file, b, 0600)
}
func (m *windowMenu) highlight(id int) {
	if id == m.preview {
		return
	}
	e := kitty.PreviewTab(m.preview, id)
	if e != nil {
		m.note = command.Clean(e.Error())
		return
	}
	m.preview = id
}
func (m *windowMenu) items() []menuItem {
	if m.targets {
		return m.tabs
	}
	return m.actions
}
func (m *windowMenu) selectRow(i int) {
	if m.index != i {
		m.detailPage = 0
	}
	m.index = i
	if m.targets {
		m.highlight(m.tabs[i].target)
	}
}
func (m *windowMenu) choose() tea.Cmd {
	row := m.items()[m.index]
	if row.key == "move" && !m.targets {
		m.targets = true
		m.selectRow(0)
		return nil
	}
	m.choice = &kitty.Choice{Action: row.key, Target: row.target, Position: positions[m.pos]}
	return tea.Quit
}
func (m *windowMenu) Init() tea.Cmd { return nil }
func (m *windowMenu) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	var cmd tea.Cmd
	switch v := msg.(type) {
	case tea.WindowSizeMsg:
		m.w, m.h = v.Width, v.Height
	case tea.KeyMsg:
		switch v.String() {
		case "esc", "backspace":
			if m.targets {
				m.highlight(0)
				m.targets = false
				m.index = 0
				m.first, m.detailPage = 0, 0
			} else {
				cmd = tea.Quit
			}
		case "q", "ctrl+c":
			cmd = tea.Quit
		case "down", "j":
			m.selectRow(cycle(m.index, 1, len(m.items())))
		case "up", "k":
			m.selectRow(cycle(m.index, -1, len(m.items())))
		case "right", "tab", "l":
			if m.targets {
				m.pos = cycle(m.pos, 1, len(positions))
			}
		case "left", "shift+tab", "h":
			if m.targets {
				m.pos = cycle(m.pos, -1, len(positions))
			}
		case "[":
			m.detailPage--
		case "]":
			m.detailPage++
		case "enter":
			cmd = m.choose()
		}
	case tea.MouseMsg:
		r, ok := m.scene().at(v.X, v.Y)
		if v.Action == tea.MouseActionPress && (v.Button == tea.MouseButtonWheelDown || v.Button == tea.MouseButtonWheelUp) {
			d := 1
			if v.Button == tea.MouseButtonWheelUp {
				d = -1
			}
			m.selectRow(cycle(m.index, d, len(m.items())))
		} else if v.Action == tea.MouseActionMotion || (v.Action == tea.MouseActionPress && v.Button == tea.MouseButtonLeft) {
			switch {
			case ok && r.Area == "choose":
				i, _ := strconv.Atoi(r.Key)
				m.selectRow(i)
				if v.Action == tea.MouseActionPress {
					cmd = m.choose()
				}
			case ok && r.Area == "detail":
				m.highlight(0)
				if v.Action == tea.MouseActionPress {
					m.detailPage++
				}
			case ok && r.Area == "position":
				m.highlight(0)
				if v.Action == tea.MouseActionPress {
					m.pos, _ = strconv.Atoi(r.Key)
				}
			default:
				if m.targets {
					m.highlight(0)
				}
			}
		}
	}
	return m, cmd
}
func (m *windowMenu) scene() *canvas {
	c := &canvas{w: m.w, h: m.h, lines: make([]string, m.h), p: theme.All["catppuccin-mocha"]}
	if m.w < 10 || m.h < 3 {
		return c
	}
	items := m.items()
	footer := 1
	if m.targets {
		footer = 3
	}
	if m.h < 7 {
		footer = min(footer, max(0, m.h-3))
	}
	h := min(m.h, len(items)+2+footer)
	w := min(m.w, 80)
	box := rect{(m.w - w) / 2, (m.h - h) / 2, w, h}
	title := "Действия с окном"
	if m.targets {
		title = "Перенести во вкладку"
	}
	c.frame(box, title, true)
	rows := max(1, h-2-footer)
	m.first = max(0, min(m.first, len(items)-rows))
	if m.index < m.first {
		m.first = m.index
	}
	if m.index >= m.first+rows {
		m.first = m.index - rows + 1
	}
	start := m.first
	for i := start; i < min(len(items), start+rows); i++ {
		row := items[i]
		label := row.label
		if row.detail != "" {
			label += "   · " + row.detail
		}
		c.row(box, box.y+1+i-start, label, i == m.index, Ref{Area: "choose", Key: strconv.Itoa(i)})
	}
	y := box.y + h - footer - 1
	if m.targets && footer >= 2 {
		if footer >= 3 {
			detail := items[m.index].detail
			if ansi.StringWidth(detail) > w-4 {
				pages := wrap(detail, max(4, w-16))
				n := len(pages)
				page := ((m.detailPage % n) + n) % n
				detail = fmt.Sprintf("‹%d/%d› %s", page+1, n, strings.TrimSpace(pages[page]))
				c.target(rect{box.x + 1, y, w - 2, 1}, Ref{Area: "detail"})
			}
			c.small(box, y, detail)
			y++
		}
		x := box.x + 2
		for i, name := range positionNames {
			label := " " + name + " "
			if i == m.pos {
				label = "[" + name + "]"
			}
			if x+ansi.StringWidth(label) > box.x+w-1 {
				break
			}
			x = c.button(x, y, box.x+w-1, label, Ref{Area: "position", Key: strconv.Itoa(i)}) + 1
		}
		y++
	}
	if footer > 0 {
		hint := "↑↓ Выбор   Enter Открыть   Esc Закрыть"
		if m.targets {
			hint = "←→ Позиция   Enter Перенести   Esc Назад"
		}
		if m.note != "" {
			hint = m.note
		}
		c.small(box, y, hint)
	}
	return c
}
func (m *windowMenu) View() string { return strings.Join(m.scene().lines, "\n") }
