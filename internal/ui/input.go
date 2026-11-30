package ui

import (
	"context"
	"errors"
	"fmt"
	tea "github.com/charmbracelet/bubbletea"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ssh"
	"strconv"
	"strings"
	"time"
	"unicode"
)

type wizardStep int

const (
	serverStep wizardStep = iota
	folderStep
	agentStep
)

type foldersConnected struct {
	host string
	err  error
}

func cycle(n, d, total int) int {
	if total == 0 {
		return 0
	}
	return (n + d + total) % total
}
func presetLabel(p config.Preset) string {
	if len(p.Command) == 0 && (p.Name == "Clean Shell" || p.Name == "Terminal (zsh/bash)") {
		return "Обычный терминал"
	}
	return p.Name
}

func (m Model) items() []Option {
	var list []Option
	switch m.step {
	case serverStep:
		list = m.activeOptions()
		list = append(list, Option{"＋ Новая сессия", "+", Ref{Area: "new-session-row"}})
		for _, h := range m.cfg.Servers {
			meta := m.nodes[h.Host].meta
			hint := h.Group
			if meta.Mark == "●" {
				hint += fmt.Sprintf("  ● %dms", max(1, meta.Latency.Milliseconds()))
			} else if meta.Mark != "" {
				hint += "  " + meta.Mark
			}
			tabs := map[int]bool{}
			for _, w := range m.wins {
				if w.Host == h.Host {
					tabs[w.Tab] = true
				}
			}
			if len(tabs) > 0 {
				hint += fmt.Sprintf("  ↗%d", len(tabs))
			}
			list = append(list, Option{h.Host, hint, Ref{"fleet", h.Host, ""}})
		}
	case folderStep:
		if m.pathInput == nil {
			list = append(list, Option{"[+ Ввести свой путь к папке...]", "/  I", Ref{"manual-row", m.host, ""}})
		}
		for _, p := range m.projects(m.host) {
			if !m.pathMatches(p.Dir, p.Name) {
				continue
			}
			label, hint := p.Dir, p.Name
			if p.Dir == "~" {
				label = "~ (Домашняя папка)"
				hint = ""
			} else if p.Branch != "" && p.Branch != "—" && p.Branch != "…" {
				hint += "  [" + p.Branch + "]"
			}
			list = append(list, Option{label, hint, Ref{"project", m.host, p.Dir}})
		}
		if m.pathInput != nil {
			return list
		}
		list = append(list, Option{"[+ Найти папки проектов на сервере]", "F", Ref{"scan-row", m.host, ""}})
		for _, l := range m.lives(m.host) {
			list = append(list, Option{"↗ " + l.Name, l.Detail, Ref{"live-select", m.host, l.Key}})
		}
	case agentStep:
		for i, ip := range m.visiblePresets() {
			list = append(list, Option{fmt.Sprintf("%d  %s", i+1, presetLabel(ip.preset)), "", Ref{"agent", m.host, strconv.Itoa(ip.index)}})
		}
	}
	return list
}

func (m Model) cursor(list []Option) int {
	switch m.step {
	case serverStep:
		for i, v := range list {
			if v.Target == m.serverSelection {
				return i
			}
		}
		if len(list) > 0 && list[0].Target.Area == "managed" {
			return 0
		}
		for i, v := range list {
			if v.Target.Area == "fleet" && v.Target.Host == m.host {
				return i
			}
		}
	case folderStep:
		for i, v := range list {
			if v.Target == m.folder {
				return i
			}
		}
	case agentStep:
		want := strconv.Itoa(m.agent)
		for i, v := range list {
			if v.Target.Key == want {
				return i
			}
		}
		return 0
	}
	return 0
}

func (m Model) selected() Ref {
	list := m.items()
	if len(list) == 0 {
		return Ref{}
	}
	return list[m.cursor(list)].Target
}

func (m *Model) move(d int) {
	list := m.items()
	if len(list) > 0 {
		m.action(list[cycle(m.cursor(list), d, len(list))].Target)
	}
}

func (m *Model) back() tea.Cmd {
	if m.step == serverStep {
		return tea.Quit
	}
	m.step--
	return nil
}

func (m *Model) advance() tea.Cmd {
	r := m.selected()
	switch r.Area {
	case "fleet":
		m.step = folderStep
		host := m.host
		if h := m.server(); h.IsNode() {
			cfgPath := m.path
			return func() tea.Msg {
				ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
				defer cancel()
				projects, cat, hasCat, err := scanNodeDirs(ctx, h, cfgPath)
				return nodeDirsLoaded{host: h.Host, projects: projects, catalog: cat, hasCatalog: hasCat, err: err}
			}
		}
		if ssh.SupportsControlMaster() && m.nodes[host].meta.PID == 0 {
			return func() tea.Msg { return foldersConnected{host, ssh.Ensure(host)} }
		}
	case "managed":
		where := "current"
		if m.newTab {
			where = "tab"
		}
		return m.openSessions(r, where)
	case "new-session-row":
		return m.newSession()
	case "project":
		m.project = r.Key
		if len(m.marked) > 0 {
			m.project = m.marked[0]
		}
		m.folder = r
		m.step = agentStep
		m.syncAgentSelection()
	case "manual-row":
		return m.action(Ref{Area: "type-path"})
	case "live-select":
		r.Area = "live"
		return m.action(r)
	case "scan-row":
		return m.action(Ref{Area: "scan"})
	case "agent":
		return m.launch("")
	}
	return nil
}

func (m Model) portOptions() []Option {
	var opts []Option
	for _, port := range m.server().Ports {
		n := strconv.Itoa(port)
		opts = append(opts, Option{n, onOff(m.nodes[m.host].meta.Ports[port]), Ref{"tunnel", m.host, n}})
	}
	return opts
}

func (m *Model) context(r Ref, x, y int) {
	if r.Host != "" {
		m.selectHost(r.Host)
	}
	switch r.Area {
	case "agent", "project", "live-select", "fleet", "scan-row", "manual-row", "managed":
		m.action(r)
	}
	p := &modal{kind: "context", title: m.host, x: x, y: y}
	add := func(label, area, key string) {
		p.options = append(p.options, Option{Label: label, Target: Ref{area, m.host, key}})
	}
	switch r.Area {
	case "managed":
		add("Открыть в новой вкладке", "attach-tab", r.Key)
		if !m.newTab {
			add("Подключиться в текущей вкладке", "attach-current", r.Key)
			add("Подключиться в сплите", "attach-split", r.Key)
		}
		add("✎ Переименовать сессию", "rename-session", r.Key)
		add("Завершить серверную сессию", "delete", r.Key)
	case "fleet":
		add("Выбрать папку проекта", "next", "")
		add("Добавить сервер", "add", "")
		if len(m.cfg.Servers) > 1 {
			add("Удалить сервер", "remove-server", r.Host)
		}
		add("Найти проекты", "scan", "")
	case "new-session-row":
		add("Новая сессия", "new-session", "")
	case "manual-row":
		add("Ввести путь", "type-path", "")
	case "live-select":
		add("Открыть / вернуться", "live", r.Key)
		add("Завершить / удалить", "delete", r.Key)
	case "scan-row":
		add("Найти папки", "scan", "")
	case "tunnel":
		add("Переключить :"+r.Key, "tunnel", r.Key)
	case "cycle-layout", "ports", "persist", "tree", "next", "previous", "hide-folder", "type-path", "scan":
		p.options = append(p.options, Option{"Применить", "", r})
	default:
		if r.Area == "project" {
			if m.server().IsNode() {
				add("Открыть подпапки", "browse-dir", r.Key)
			}
			add("Скрыть папку", "hide-folder", r.Key)
		}
		add("Открыть в новой вкладке", "launch", "tab")
		if !m.newTab {
			add("В текущей · вертикальный сплит", "launch", "vsplit")
			add("В текущей · горизонтальный сплит", "launch", "hsplit")
		}
		add("Скопировать команду", "copy", "")
		add("Команда в проекте…", "exec", "")
		add("Найти проекты", "scan", "")
	}
	m.modal = p
}
func (m *Model) choose(i int) tea.Cmd {
	p := m.modal
	opts := m.options()
	if i < 0 || i >= len(opts) {
		return nil
	}
	r := opts[i].Target
	m.modal = nil
	if r.Area == "confirmed" {
		return m.remove(p.frozen, r.Host)
	}
	if r.Area == "confirmed-remove-server" {
		return m.removeServer(r.Host)
	}
	if r.Area == "cancel" {
		return nil
	}
	return m.action(r)
}
func (m *Model) mouse(e tea.MouseMsg) tea.Cmd {
	if m.savingFolder || e.Action != tea.MouseActionPress {
		return nil
	}
	s := m.scene()
	r, ok := s.at(e.X, e.Y)
	if m.board && m.modal == nil {
		if ok && e.Button == tea.MouseButtonLeft {
			switch r.Area {
			case "managed":
				return m.openSessions(r, "tab")
			case "access":
				return m.action(r)
			case "new-session-row":
				m.board, m.step = false, serverStep
				return m.newSession()
			}
		}
		return nil
	}
	if m.pathInput != nil && m.modal == nil {
		if ok && e.Button == tea.MouseButtonLeft {
			switch r.Area {
			case "project":
				m.pathInput.set(r.Key)
			case "submit-path":
				return m.storeFolder(string(m.pathInput.text), false)
			case "cancel-path":
				m.pathInput = nil
			}
		}
		return nil
	}
	if e.Button == tea.MouseButtonWheelUp || e.Button == tea.MouseButtonWheelDown {
		d := 1
		if e.Button == tea.MouseButtonWheelUp {
			d = -1
		}
		if m.modal != nil {
			if m.modal.kind == "access" && m.modal.access != nil {
				m.modal.access.move(d)
				return nil
			}
			m.modal.scroll = max(0, m.modal.scroll+d*3)
			m.modal.index = max(0, min(m.modal.index+d, len(m.options())-1))
			return nil
		}
		if ok && (r.Area == "mark-folder" || r.Area == "list" || r.Area == "fleet" || r.Area == "project" || r.Area == "agent" || r.Area == "live-select" || r.Area == "scan-row" || r.Area == "manual-row" || r.Area == "managed" || r.Area == "new-session-row") {
			m.move(d)
		}
		return nil
	}
	if m.modal != nil {
		if e.Button != tea.MouseButtonLeft {
			return nil
		}
		if !ok {
			if m.picker {
				return tea.Quit
			}
			mutated := m.modal.kind == "access" && m.modal.access != nil && m.modal.access.mutated
			m.modal = nil
			if mutated {
				return m.refreshSessions(true)
			}
			return nil
		}
		if m.modal.kind == "access" && m.modal.access != nil {
			closeModal, cmd := m.modal.access.handleMouse(r)
			if closeModal {
				mutated := m.modal.access.mutated
				m.modal = nil
				if mutated {
					return tea.Batch(cmd, m.refreshSessions(true))
				}
			}
			return cmd
		}
		if r.Area == "choose" {
			n, _ := strconv.Atoi(r.Key)
			return m.choose(n)
		}
		if r.Area == "add-mode" && m.modal.kind == "add" {
			wantNode := r.Key == "node"
			if m.modal.addNode != wantNode {
				m.switchAddMode(wantNode)
			}
			return nil
		}
		if r.Area == "field" {
			m.modal.field, _ = strconv.Atoi(r.Key)
		}
		if r.Area == "submit" {
			if m.modal.kind == "add" {
				return m.submitAddModal()
			}
			return m.modalKey(tea.KeyMsg{Type: tea.KeyEnter})
		}
		return nil
	}
	if !ok {
		return nil
	}
	if e.Button == tea.MouseButtonRight {
		if r.Area == "mark-folder" {
			r.Area = "project"
		}
		m.context(r, e.X, e.Y)
		return nil
	}
	if e.Button != tea.MouseButtonLeft {
		return nil
	}
	double := r == m.lastHit && time.Since(m.lastClick) < 400*time.Millisecond
	m.lastHit = r
	m.lastClick = time.Now()
	switch r.Area {
	case "manual-row":
		return m.action(Ref{Area: "type-path"})
	case "agent":
		m.action(r)
		return m.launch("")
	case "scan-row":
		m.action(r)
		return m.action(Ref{Area: "scan"})
	case "new-session-row":
		return m.newSession()
	case "project", "live-select", "fleet", "managed":
		m.action(r)
		if double {
			m.lastClick = time.Time{}
			return m.advance()
		}
		return nil
	}
	return m.action(r)
}
func edit(s *string, k tea.KeyMsg) bool {
	switch k.String() {
	case "backspace", "ctrl+h":
		r := []rune(*s)
		if len(r) > 0 {
			*s = string(r[:len(r)-1])
		}
	case "ctrl+u":
		*s = ""
	case " ":
		*s += " "
	default:
		if k.Type != tea.KeyRunes || k.Alt {
			return false
		}
		*s += strings.Map(func(r rune) rune {
			if unicode.IsPrint(r) {
				return r
			}
			return -1
		}, string(k.Runes))
	}
	return true
}
func (m *Model) modalKey(e tea.KeyMsg) tea.Cmd {
	p := m.modal
	if p.kind == "access" && p.access != nil {
		closeModal, cmd := p.access.handleKey(e)
		if closeModal {
			mutated := p.access.mutated
			m.modal = nil
			if mutated {
				return tea.Batch(cmd, m.refreshSessions(true))
			}
		}
		return cmd
	}
	k := e.String()
	if k == "esc" || ((k == "left" || k == "backspace") && p.kind == "ports") {
		if m.picker {
			return tea.Quit
		}
		m.modal = nil
		return nil
	}
	switch p.kind {
	case "add":
		fieldCount := 4
		if p.addNode {
			fieldCount = 3
		}
		switch k {
		case "ctrl+t":
			m.switchAddMode(!p.addNode)
		case "tab", "down":
			p.field = cycle(p.field, 1, fieldCount)
		case "shift+tab", "up":
			p.field = cycle(p.field, -1, fieldCount)
		case "ctrl+s":
			return m.submitAddModal()
		case "enter":
			if p.field < fieldCount-1 {
				p.field++
			} else {
				return m.submitAddModal()
			}
		default:
			if edit(&p.fields[p.field], e) {
				p.addErr = ""
				if p.addNode && p.field == 0 {
					if _, tok, defAlias, err := nodeclient.ParseJoinLink(p.fields[0]); err == nil {
						if strings.TrimSpace(p.fields[1]) == "" {
							p.fields[1] = tok
						}
						if strings.TrimSpace(p.fields[2]) == "" {
							p.fields[2] = defAlias
						}
					}
				}
			}
		}
		return nil
	case "browse-dir":
		if k == "backspace" || k == "left" {
			for _, o := range p.options {
				if o.Label == "↑ .." {
					return m.openBrowseDir(o.Target.Key)
				}
			}
			m.modal = nil
			return nil
		}
		if k == " " || k == "s" || k == "S" {
			dir := p.body
			if dir != "" && dir != "Загрузка…" {
				m.modal = nil
				return m.storeFolder(dir, false)
			}
			return nil
		}
	case "rename":
		if k == "enter" {
			target, nextName := p.target, strings.TrimSpace(p.input)
			m.modal = nil
			return m.renameSession(target, nextName)
		}
		edit(&p.input, e)
		return nil
	case "exec":
		if k == "enter" && strings.TrimSpace(p.input) != "" {
			srv := m.server()
			h, dir, line := m.host, m.repo().Dir, p.input
			m.modal = nil
			if srv.IsNode() {
				return m.job(h+"  $ "+line, true, func() (string, error) {
					return "", errors.New("быстрая команда SSH недоступна для HTTPS-узла")
				})
			}
			return m.job(h+"  $ "+line, true, func() (string, error) { return ssh.Exec(h, dir, line) })
		}
		edit(&p.input, e)
		return nil
	case "result":
		switch k {
		case "k", "up":
			p.scroll = max(0, p.scroll-1)
		case "j", "down":
			p.scroll++
		case "pgdown":
			p.scroll += 8
		case "pgup":
			p.scroll = max(0, p.scroll-8)
		case "y":
			t := p.body
			return m.job("Copy", false, func() (string, error) { return "", launcher.Copy(t) })
		case "enter":
			m.modal = nil
		}
		return nil
	}
	if p.kind == "ports" && (k == "p" || k == "P" || k == " ") {
		return m.choose(p.index)
	}
	opts := m.options()
	n := len(opts)
	switch k {
	case "up":
		p.index = cycle(p.index, -1, n)
	case "down", "tab":
		p.index = cycle(p.index, 1, n)
	case "enter":
		return m.choose(p.index)
	default:
		if p.kind == "filter" || p.kind == "palette" {
			if edit(&p.input, e) {
				p.index = 0
			}
		} else if k == "j" || k == "k" {
			d := 1
			if k == "k" {
				d = -1
			}
			p.index = cycle(p.index, d, n)
		} else if len(k) == 1 && k[0] >= '1' && k[0] <= '9' {
			return m.choose(int(k[0] - '1'))
		}
	}
	return nil
}
func (m *Model) switchAddMode(toNode bool) {
	if m.modal == nil || m.modal.kind != "add" {
		return
	}
	m.modal.addNode = toNode
	m.modal.field = 0
	m.modal.addErr = ""
	if toNode {
		m.modal.fields = [4]string{"", "", "", ""}
	} else {
		m.modal.fields = [4]string{"", "", "PROD", "~"}
	}
}

func (m *Model) submitAddModal() tea.Cmd {
	p := m.modal
	if p == nil || p.kind != "add" {
		return nil
	}
	if p.addNode {
		alias, baseURL, token, err := parseAddNodeFields(p.fields)
		if err != nil {
			p.addErr = err.Error()
			return nil
		}
		p.addErr = ""
		return m.saveNode(alias, baseURL, token)
	}
	alias := strings.TrimSpace(p.fields[0])
	target := strings.TrimSpace(p.fields[1])
	group := strings.TrimSpace(p.fields[2])
	dir := strings.TrimSpace(p.fields[3])
	if !config.Alias.MatchString(alias) {
		p.addErr = "некорректный SSH-алиас"
		return nil
	}
	p.addErr = ""
	return m.saveSSH(alias, target, group, dir)
}

func projectName(dir string) string {
	parts := strings.Split(strings.TrimRight(dir, "/"), "/")
	s := parts[len(parts)-1]
	if s == "" || s == "~" {
		return "Home"
	}
	return s
}
func (m *Model) key(e tea.KeyMsg) tea.Cmd {
	k := e.String()
	if k == "ctrl+c" {
		return tea.Quit
	}
	if m.savingFolder {
		return nil
	}
	if m.modal != nil {
		return m.modalKey(e)
	}
	if m.board {
		return m.boardKey(e)
	}
	if m.pathInput != nil {
		return m.pathKey(e)
	}
	switch strings.ToLower(k) {
	case " ":
		if r := m.selected(); m.step == folderStep && r.Area == "project" {
			m.toggleFolder(r.Key)
		} else if r.Area == "managed" {
			if m.sessionMarks[r] {
				delete(m.sessionMarks, r)
			} else {
				m.sessionMarks[r] = true
			}
		}
	case "+":
		if m.step == serverStep {
			return m.newSession()
		}
	case "q":
		return tea.Quit
	case "esc", "backspace", "ctrl+h", "left", "h", "shift+tab":
		return m.back()
	case "enter", "right", "l", "tab":
		if k != "enter" && m.step == agentStep {
			return nil
		}
		return m.advance()
	case "j", "down":
		m.move(1)
	case "k", "up":
		m.move(-1)
	case "d":
		return m.action(Ref{Area: "persist"})
	case "s":
		if r := m.selected(); r.Area == "managed" {
			if m.newTab {
				return m.openSessions(r, "tab")
			}
			return m.openSessions(r, "split")
		}
		return m.action(Ref{Area: "cycle-layout"})
	case "ctrl+p":
		return m.action(Ref{Area: "palette"})
	case "/":
		if m.step == folderStep {
			return m.action(Ref{Area: "type-path"})
		}
		return m.action(Ref{Area: "filter"})
	case "i":
		if m.step == folderStep {
			return m.action(Ref{Area: "type-path"})
		}
	case ":":
		return m.action(Ref{Area: "exec"})
	case "n":
		return m.action(Ref{Area: "add"})
	case "f":
		m.step = folderStep
		return m.action(Ref{Area: "scan"})
	case "r":
		return m.action(Ref{Area: "refresh"})
	case "p":
		return m.action(Ref{Area: "ports"})
	case "w":
		return m.action(Ref{Area: "tree"})
	case "v":
		return m.action(Ref{Area: "preview"})
	case "g":
		if m.step == serverStep && m.hasAdminNode() {
			return m.action(Ref{Area: "access", Host: m.accessHost(m.selected())})
		}
		if m.step == serverStep && m.hasNodeServer() {
			m.status = "Доступы доступны только владельцу сервера"
		}
		if m.step == folderStep {
			if m.canManageAccess(m.host) {
				return m.action(Ref{Area: "access", Host: m.host})
			}
			if m.server().IsNode() {
				m.status = "Доступы доступны только владельцу сервера"
			} else {
				m.status = "Доступы доступны только для HTTPS-узлов"
			}
		}
	case "o":
		if m.step == folderStep && m.server().IsNode() {
			dir := ""
			if r := m.selected(); r.Area == "project" {
				dir = r.Key
			}
			return m.openBrowseDir(dir)
		}
	case "e", "f2":
		if r := m.selected(); r.Area == "managed" {
			m.openRenameSession(r)
			return nil
		}
	case "x", "delete":
		r := m.selected()
		if r.Area == "fleet" {
			return m.confirmRemoveServer(r.Host)
		}
		if r.Area == "managed" {
			r.Area = "delete"
			return m.action(r)
		}
		if r.Area == "project" {
			return m.storeFolder(r.Key, true)
		}
		if r.Area == "live-select" && strings.EqualFold(k, "x") {
			r.Area = "delete"
			return m.action(r)
		}
	case "m":
		m.context(m.selected(), m.w/2-12, m.h/2-3)
	default:
		if m.step == agentStep && len(k) == 1 && k[0] >= '1' && k[0] <= '9' {
			n := int(k[0] - '1')
			vp := m.visiblePresets()
			if n < len(vp) {
				m.agent = vp[n].index
				return m.launch("")
			}
		}
	}
	return nil
}
