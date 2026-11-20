package workspace

import (
	"slices"
)

func (m *engine) focusAfterExit() {
	// Search the current tab first, then the other tabs in display order.
	for offset := range m.tabs {
		i := (m.current + offset) % len(m.tabs)
		t := m.tabs[i]
		for j := range t.panes {
			selected := (t.selected + j) % len(t.panes)
			if !t.panes[selected].stopped {
				m.current, t.selected = i, selected
				return
			}
		}
	}
	if !m.showWizard {
		m.wizardToggle()
	}
}

func (m *engine) dismissPane(p *pane) {
	if p == m.overlay {
		m.overlay, m.overlayOwner = nil, 0
	} else if m.overlayOwner == p.id {
		m.overlay.stop()
		m.overlay = nil
		m.overlayOwner = 0
	}
	if t, _ := m.find(p.id); t != nil {
		m.remove(t, p)
	}
	p.stop()
	if m.selection != nil && m.selection.pane == p.id {
		m.selection = nil
	}
}

func (m *engine) paneExited(v output) {
	p := v.p
	p.stop()
	switch p {
	case m.wizard:
		m.hideWizard()
		if len(m.tabs) == 0 {
			m.quit = true
		}
	case m.overlay:
		m.overlay, m.overlayOwner = nil, 0
	default:
		active := p == m.activeTab().active()
		// A keyboard action replacing the server PTY reuses this slot.
		// A plain EOF removes the local viewer, even for a managed session.
		if !p.sessionAction {
			m.dismissPane(p)
			if active {
				m.focusAfterExit()
			}
		}
		if v.err != nil && active {
			m.notice(v.err.Error())
		}
	}
	m.menu, m.highlight = nil, 0
	m.layout()
	m.dirty = true
}

func (m *engine) reconnect(id int) {
	t, p := m.find(id)
	if t == nil || p == nil {
		return
	}
	fresh, err := m.spawn(p.spec)
	if err != nil {
		if p.stopped {
			m.paneExited(output{p: p, exit: true, err: err})
		} else {
			m.notice(err.Error())
		}
		return
	}
	t.panes[slices.Index(t.panes, p)] = fresh
	p.stop()
	if m.selection != nil && m.selection.pane == p.id {
		m.selection = nil
	}
	m.layout()
	m.dirty = true
}

func (m *engine) cyclePane(direction int) {
	if t := m.activeTab(); t != nil {
		m.hideWizard()
		t.selected = (t.selected + direction + len(t.panes)) % len(t.panes)
		m.layout()
	}
}
