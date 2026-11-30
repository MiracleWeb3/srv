package ui

import (
	"context"
	"fmt"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/sessionwire"
	"srv.local/launcher/internal/ssh"
)

type requestSessions struct{}
type sessionResults struct {
	host    string
	version uint64
	rows    []sessionwire.Info
	err     error
}
type serverSessions struct {
	version uint64
	pending bool
	rows    []sessionwire.Info
	err     error
}

func (m *Model) refreshSessions(force bool) tea.Cmd {
	var cmds []tea.Cmd
	for _, h := range m.cfg.Servers {
		old := m.sessions[h.Host]
		if old.pending && !force {
			continue
		}
		version := old.version + 1
		old.version, old.pending = version, true
		m.sessions[h.Host] = old
		srv := h
		host := h.Host
		preview := m.board
		cmds = append(cmds, func() tea.Msg {
			var rows []sessionwire.Info
			var err error
			if srv.IsNode() {
				ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
				defer cancel()
				rows, err = nodeclient.For(srv).ListSessions(ctx, preview)
			} else {
				list := ssh.ListSessions
				if preview {
					list = ssh.PreviewSessions
				}
				rows, err = list(host)
			}
			return sessionResults{host: host, version: version, rows: rows, err: err}
		})
	}
	return tea.Batch(cmds...)
}

func (m *Model) receiveSessions(v sessionResults) {
	old := m.sessions[v.host]
	if old.version != v.version {
		return
	}
	old.pending, old.err = false, v.err
	if v.err == nil {
		old.rows = v.rows
		for mark := range m.sessionMarks {
			if mark.Host == v.host {
				if _, ok := m.findInSessions(old.rows, mark.Key); !ok {
					delete(m.sessionMarks, mark)
				}
			}
		}
	}
	m.sessions[v.host] = old
}

func (m Model) findInSessions(rows []sessionwire.Info, id string) (sessionwire.Info, bool) {
	for _, row := range rows {
		if row.ID == id {
			return row, true
		}
	}
	return sessionwire.Info{}, false
}

func (m Model) session(r Ref) (sessionwire.Info, bool) {
	return m.findInSessions(m.sessions[r.Host].rows, r.Key)
}

func (m Model) activeOptions() []Option {
	var list []Option
	now := time.Now()
	for _, h := range m.cfg.Servers {
		for _, s := range m.sessions[h.Host].rows {
			if s.Exited {
				continue
			}
			r := Ref{"managed", h.Host, s.ID}
			mark := "○ "
			if m.sessionMarks[r] {
				mark = "✓ "
			}
			status := "✓ Готово"
			if s.Waiting {
				status = "⚠ Ждёт ответа"
			} else if now.Sub(time.UnixMilli(s.Updated)) < 4*time.Second {
				status = "● Работает"
			}
			uptime := now.Sub(time.UnixMilli(s.Started))
			uptime = max(0, uptime).Truncate(time.Second)
			if uptime >= time.Minute {
				uptime = uptime.Truncate(time.Minute)
			}
			host := h.Host
			if s.Host != "" && s.Host != "local" {
				host += " → " + s.Host
			}
			worker := ""
			if w := command.Clean(strings.TrimSpace(s.Worker)); w != "" {
				worker = " [" + w + "]"
			}
			var label string
			if custom := command.Clean(strings.TrimSpace(s.Name)); custom != "" {
				label = mark + host + worker + " · " + custom + " (" + s.Agent + " · " + s.Dir + ")"
			} else {
				label = mark + host + worker + " · " + s.Agent + " · " + s.Dir
			}
			list = append(list, Option{label, fmt.Sprintf("%s · %s", status, uptime), r})
		}
	}
	return list
}

func (m Model) sessionNote() string {
	var failed []string
	for _, h := range m.cfg.Servers {
		s := m.sessions[h.Host]
		if s.pending && len(s.rows) == 0 {
			return "Загрузка сессий…"
		}
		if s.err != nil {
			failed = append(failed, h.Host)
		}
	}
	if len(failed) > 0 {
		return "Сессии недоступны · " + strings.Join(failed, ", ") + " · R повторить"
	}
	return ""
}

func (m *Model) newSession() tea.Cmd {
	m.serverSelection = Ref{Area: "fleet", Host: m.host}
	clear(m.sessionMarks)
	if len(m.cfg.Servers) == 1 {
		return m.advance()
	}
	return nil
}

func (m *Model) openSessions(r Ref, where string) tea.Cmd {
	refs := []Ref{r}
	if len(m.sessionMarks) > 0 {
		refs = nil
		for _, o := range m.activeOptions() {
			if m.sessionMarks[o.Target] {
				refs = append(refs, o.Target)
			}
		}
	}
	var plans []launcher.Plan
	for _, key := range refs {
		s, ok := m.session(key)
		h, known := m.cfg.Host(key.Host)
		if !ok || !known {
			continue
		}
		p := launcher.NewPlan(h, config.Project{Dir: s.Dir}, config.Preset{Name: s.Agent}, "Single", "", false, false)
		p.SessionID, p.Placement = s.ID, where
		p.Job.SessionName = s.Name
		plans = append(plans, p)
	}
	if len(plans) == 0 {
		m.status = "Сессия уже закрыта"
		return nil
	}
	p := plans[0]
	p.Extra = plans[1:]
	return m.job("Подключение", false, func() (string, error) { return "", p.Run() })
}

func (m *Model) openRenameSession(r Ref) {
	s, ok := m.session(r)
	if !ok {
		m.status = "Сессия уже закрыта"
		return
	}
	m.modal = &modal{
		kind:   "rename",
		title:  "Имя сессии · " + r.Host,
		input:  command.Clean(s.Name),
		body:   projectName(s.Dir) + " · " + s.Agent + " (" + s.Dir + ")",
		target: r,
		x:      -1,
	}
}

func (m *Model) renameSession(r Ref, name string) tea.Cmd {
	h, ok := m.cfg.Host(r.Host)
	if !ok {
		m.status = "Сервер не найден"
		return nil
	}
	id := r.Key
	cmd := m.job("Переименование", false, func() (string, error) {
		if h.IsNode() {
			ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
			defer cancel()
			if err := nodeclient.For(h).RenameSession(ctx, id, name); err != nil {
				return "", err
			}
		} else {
			if err := ssh.RenameSession(h.Host, id, name); err != nil {
				return "", err
			}
		}
		if name == "" {
			return "Имя сессии сброшено", nil
		}
		return "Имя сессии: " + name, nil
	})
	if cmd == nil {
		return nil
	}
	return tea.Batch(cmd, m.refreshSessions(true))
}
