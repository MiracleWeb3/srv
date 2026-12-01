package workspace

import (
	"context"
	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"io"
	"math"
	"os"
	"os/exec"
	"slices"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

type renamePrompt struct {
	paneID    int
	host      string
	sessionID string
	text      []rune
}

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
	a := []item{{"Copy selection", "copy", 0}, {"Paste text", "paste", 0}, {"Paste PNG to server        Alt+V", "image", 0}, {"Zoom / restore             Alt+Z", "zoom", 0}}
	if t := m.activeTab(); t != nil {
		if len(t.panes) > 1 {
			a = append(a, item{"↗ Detach to new tab", "detach", 0})
		}
		if len(m.tabs) > 1 {
			a = append(a, item{"⊞ Move to another tab…", "move", 0})
		}
	}
	a = append(a, item{"＋ Add project to split", "add", 0}, item{"Detach client · Ctrl+Q", "quit-client", 0})
	if p := m.activeTab().active(); p != nil {
		a = append(a, item{"✎ Rename                   Alt+R", "rename", 0})
		a = append(a, item{"✕ Close pane", "close-pane", 0})
	}
	if p := m.activeTab().active(); p != nil && p.spec.SessionID != "" {
		a = append(a, item{"↩ Drop to shell", "shell", 0}, item{"↻ Restart agent", "restart", 0},
			item{"⏻ Stop server session", "kill", 0},
			item{"🔒 Only me", "unshare", 0}, item{"👥 Shared with team", "share", 0})
	}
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
	m.dirty = m.dirty || q.index != i
	q.index = i
	q.offset = max(0, min(q.offset, i))
	q.offset = max(q.offset, i-max(1, q.h-2)+1)
	if q.targets {
		m.highlight = q.items[i].tab
	}
}
func (q *popup) paint(f frame, p palette) {
	if q.w < 3 || q.h < 2 {
		return
	}
	w := q.w - 2
	for y := 1; y <= q.h; y++ {
		f.put(q.x+2, q.y+y, strings.Repeat(" ", q.w), nil, nil)
	}
	surface := p.shade(.06)
	f.put(q.x, q.y, "╭"+strings.Repeat("─", w)+"╮", p.fg, surface)
	for row := 0; row < q.h-2; row++ {
		i := q.offset + row
		if i >= len(q.items) {
			break
		}
		label := ansi.Truncate(" "+clean(q.items[i].label), w, "…")
		style := uv.Style{Fg: p.fg, Bg: surface}
		if q.index == i {
			style.Bg = p.shade(.12)
			style.Attrs |= uv.AttrBold
			if style.Bg == nil {
				style.Attrs |= uv.AttrReverse
			}
		}
		f.put(q.x, q.y+row+1, "│", p.fg, surface)
		f.styled(q.x+1, q.y+row+1, label+strings.Repeat(" ", max(0, w-ansi.StringWidth(label))), style)
		f.put(q.x+q.w-1, q.y+row+1, "│", p.fg, surface)
	}
	f.put(q.x, q.y+q.h-1, "╰"+strings.Repeat("─", w)+"╯", p.fg, surface)
}
func (m *engine) choose() {
	q := m.menu
	choice := q.items[q.index]
	m.menu = nil
	m.highlight = 0
	m.dirty = true
	p := m.activeTab().active()
	switch choice.op {
	case "shell", "restart", "share", "unshare", "kill":
		if p != nil && p.spec.SessionID != "" && !p.sessionAction {
			p.sessionAction = choice.op != "share" && choice.op != "unshare"
			go m.changeSession(p.id, p.spec.Host, p.spec.SessionID, choice.op)
		}
	case "rename":
		m.startRename()
	case "close-pane":
		if p != nil {
			m.dismissPane(p)
			m.focusAfterExit()
			m.layout()
		}
	case "quit-client":
		m.quit = true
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
		m.copySelection()
	case "paste":
		m.pasteClipboard(p)
	case "image":
		m.image()
	case "add":
		m.hideWizard()
		m.add = true
		m.wizardToggle()
	}
}

type sessionActionDone struct {
	id  int
	op  string
	err error
}

func (m *engine) changeSession(pane int, host, id, op string) {
	var err error
	if h, ok := lookupNodeServer(host); ok {
		nodeOp := op
		if nodeOp == "kill" {
			nodeOp = "close"
		}
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		err = nodeclient.For(h).ChangeSession(ctx, id, nodeOp)
	} else {
		err = ssh.ChangeSession(host, id, op)
	}
	m.emit(sessionActionDone{pane, op, err})
}

func (m *engine) finishSessionAction(result sessionActionDone) {
	_, p := m.find(result.id)
	if p == nil {
		return
	}
	p.sessionAction = false
	if result.err != nil {
		if p.stopped {
			m.paneExited(output{p: p, exit: true, err: result.err})
		} else {
			m.notice(result.err.Error())
		}
		return
	}
	switch result.op {
	case "shell", "restart":
		m.reconnect(p.id)
	case "kill":
		m.dismissPane(p)
		m.focusAfterExit()
		m.layout()
	case "share":
		m.notice("👥 Shared with team")
	case "unshare":
		m.notice("🔒 Only me")
	}
}

func (m *engine) startRename() {
	t := m.activeTab()
	p := t.active()
	if t == nil || p == nil {
		return
	}
	initial := t.name
	if initial == "" {
		initial = p.spec.Title
	}
	m.rename = &renamePrompt{
		paneID:    p.id,
		host:      p.spec.Host,
		sessionID: p.spec.SessionID,
		text:      []rune(initial),
	}
	m.dirty = true
}

func (m *engine) commitRename() {
	rp := m.rename
	m.rename = nil
	m.dirty = true
	if rp == nil {
		return
	}
	name := strings.TrimSpace(string(rp.text))
	if utf8.RuneCountInString(name) > 80 {
		name = string([]rune(name)[:80])
	}
	t, p := m.find(rp.paneID)
	if t == nil || p == nil {
		return
	}
	if rp.sessionID == "" {
		t.name = name
		if name == "" {
			m.notice("Tab name cleared")
		} else {
			m.notice("✓ Tab: " + name)
		}
		return
	}
	fallback := p.spec.Host
	if d := strings.TrimRight(p.spec.Dir, "/"); d != "" && d != "~" && d != "/" {
		if idx := strings.LastIndex(d, "/"); idx >= 0 && idx+1 < len(d) {
			fallback = d[idx+1:]
		} else {
			fallback = d
		}
	}
	if p.spec.Agent != "" {
		fallback += " · " + p.spec.Agent
	}
	if name != "" {
		p.spec.Title = name
	} else {
		p.spec.Title = fallback
	}
	t.name = ""
	m.notice("Saving name…")
	go func(host, id, nextName string) {
		var err error
		if h, ok := lookupNodeServer(host); ok {
			ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
			defer cancel()
			err = nodeclient.For(h).RenameSession(ctx, id, nextName)
		} else {
			err = ssh.RenameSession(host, id, nextName)
		}
		if err != nil {
			m.emit(note("Name: " + err.Error()))
			return
		}
		if nextName == "" {
			m.emit(note("✓ Session name cleared"))
		} else {
			m.emit(note("✓ Name: " + nextName))
		}
	}(rp.host, rp.sessionID, name)
}

func (m *engine) handleRenameKey(raw string) {
	rp := m.rename
	if rp == nil {
		return
	}
	switch raw {
	case "\x1b", "\x03":
		m.rename = nil
		m.dirty = true
		return
	case "\r", "\n":
		m.commitRename()
		return
	case "\x7f", "\b":
		if len(rp.text) > 0 {
			rp.text = rp.text[:len(rp.text)-1]
			m.dirty = true
		}
		return
	case "\x15":
		rp.text = nil
		m.dirty = true
		return
	}
	if strings.HasPrefix(raw, "\x1b") {
		return
	}
	for _, r := range raw {
		if unicode.IsPrint(r) && len(rp.text) < 80 {
			rp.text = append(rp.text, r)
			m.dirty = true
		}
	}
}

type pasteEvent struct {
	id    int
	text  string
	image bool
	err   error
}

func (m *engine) image() {
	p := m.activeTab().active()
	if p == nil || p.spec.Host == "" {
		m.notice("Select an SSH project to paste PNG")
		return
	}
	m.uploadImage(p.id)
}

func (m *engine) uploadImage(id int) {
	m.notice("Uploading PNG…")
	go func() {
		cmd := exec.Command(m.bin, "paste-img", strconv.Itoa(id))
		cmd.Env = append(os.Environ(), "SRV_WORKSPACE_SOCKET="+m.socket)
		b, e := cmd.CombinedOutput()
		if e != nil {
			m.emit(note(strings.TrimSpace(string(b))))
		} else {
			m.emit(note("PNG path pasted"))
		}
	}()
}
func (m *engine) zoom() {
	if t := m.activeTab(); t != nil {
		t.zoom = !t.zoom
		m.layout()
	}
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
	if m.rename != nil {
		if pasted {
			cleaned := strings.ReplaceAll(strings.ReplaceAll(s, "\x1b[200~", ""), "\x1b[201~", "")
			m.handleRenameKey(cleaned)
			return
		}
		if code, mod, event, ok := modifiedKey(s); ok {
			if event == 3 {
				return
			}
			if mod == 1 {
				switch code {
				case 27:
					m.handleRenameKey("\x1b")
					return
				case 13:
					m.handleRenameKey("\r")
					return
				case 127, 8:
					m.handleRenameKey("\x7f")
					return
				}
			}
			if mod == 5 && (code == 'u' || code == 'U') {
				m.handleRenameKey("\x15")
				return
			}
			if mod == 5 && (code == 'c' || code == 'C') {
				m.handleRenameKey("\x03")
				return
			}
			if (mod == 1 || mod == 2) && code >= 32 {
				m.handleRenameKey(string(rune(code)))
				return
			}
			return
		}
		m.handleRenameKey(s)
		return
	}
	if pasted {
		if p != nil && (p.modes[2004] || s != "\x1b[200~" && s != "\x1b[201~") {
			p.Write(raw)
		}
		return
	}
	if m.palette.report(s) {
		m.dirty = true
		return
	}
	if strings.HasPrefix(s, "\x1b[<") && len(s) > 5 {
		button, coordinates, _ := strings.Cut(s[3:len(s)-1], ";")
		col, row, _ := strings.Cut(coordinates, ";")
		b, errB := strconv.Atoi(button)
		x, errX := strconv.Atoi(col)
		y, errY := strconv.Atoi(row)
		if errB == nil && errX == nil && errY == nil {
			m.mouse(b, x-1, y-1, s[len(s)-1] == 'm')
		}
		return
	}
	alt := byte(0)
	if len(s) == 2 && s[0] == 27 {
		alt = s[1]
	}
	if code, mod, event, ok := modifiedKey(s); ok {
		switch {
		case (code == 'q' || code == 'Q') && mod == 5:
			if event != 3 {
				m.quit = true
			}
			return
		case isCopyKey(code) && mod == 6:
			if event == 1 && !m.showWizard {
				m.copySelection()
			}
			return
		case isCopyKey(code) && mod == 3:
			if event == 1 {
				m.copyOutput()
			}
			return
		case isPasteKey(code) && (mod == 5 || mod == 6) && !m.showWizard && m.menu == nil:
			if event == 1 {
				m.pasteClipboard(p)
			}
			return
		case (code == 'w' || code == 'W') && (mod == 5 || mod == 6) && !m.showWizard && m.menu == nil:
			if event == 3 {
				return
			}
			if p != nil {
				m.dismissPane(p)
				m.focusAfterExit()
				m.layout()
				m.notice("✕ Pane closed")
			}
			return
		case (code == 'c' || code == 'C') && mod == 5:
			if event == 3 {
				return
			}
			s = "\x03"
		case code == 13 && (mod == 2 || mod == 5) && p != nil && !p.stopped && m.menu == nil && !m.showWizard:
			if event != 3 {
				m.scrollToInput(p)
				if mod == 5 && (p.keyboard&1 != 0 || strings.Contains(strings.ToLower(p.spec.Agent), "claude")) {
					io.WriteString(p, "\x1b[13;5u")
				} else {
					io.WriteString(p, p.newline())
				}
			}
			return
		case mod == 3 && code > 0 && code < 128:
			if event == 3 && strings.ContainsRune("dghlprvwxz123456789DGHLPRVWXZ", rune(code)) {
				return
			}
			alt = byte(code)
		case mod == 1 && (p == nil || p.stopped || p.keyboard == 0 || m.menu != nil):
			switch code {
			case 27, 13, 9, 127:
				if event == 3 {
					return
				}
				s = string(rune(code))
			}
		}
	}
	if alt >= 'A' && alt <= 'Z' {
		alt += 'a' - 'A'
	}
	if s == "\x11" || alt == 'd' {
		m.quit = true
		return
	}
	if s == "\x16" && !m.showWizard && m.menu == nil {
		m.pasteClipboard(p)
		return
	}
	if alt == 'c' {
		m.copyOutput()
		return
	}
	if m.menu != nil && alt != 0 && strings.ContainsRune("ghlprwx123456789", rune(alt)) {
		m.menu, m.highlight = nil, 0
		m.dirty = true
	}
	if q := m.menu; q != nil {
		switch s {
		case "\x1b", "\x03":
			m.menu = nil
			m.highlight = 0
			m.dirty = true
		case "\x1b[A", "\x1bOA", "k":
			m.hover(max(0, q.index-1))
		case "\x1b[B", "\x1bOB", "j":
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
	case alt == 'h':
		m.cyclePane(-1)
		return
	case alt == 'l':
		m.cyclePane(1)
		return
	case alt == 'x' && !m.showWizard && p != nil:
		m.dismissPane(p)
		m.focusAfterExit()
		m.layout()
		return
	case alt == 'g':
		m.add = false
		m.newTab = false
		m.toggleWizard(true)
		return
	case alt == 'p':
		m.add = false
		m.newTab = true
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
	case alt == 'r' && !m.showWizard && m.menu == nil:
		m.startRename()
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
	if p != nil && p.stopped {
		if s == "\x1b" {
			m.wizardToggle()
		}
		return
	}
	if p != nil {
		m.flushWheel(time.Now())
		m.scrollToInput(p)
		io.WriteString(p, s)
	} else if s == "\x1b" || s == "q" || s == "\x03" {
		m.quit = true
	}
}

func (m *engine) scrollToInput(p *pane) {
	if p.scroll != 0 {
		p.scroll = 0
		m.dirty = true
	}
	if m.selection != nil && m.selection.pane == p.id {
		m.selection = nil
		m.dirty = true
	}
}
const (
	wheelCoalesceGap = 55 * time.Millisecond
	maxWheelBatch    = 64
)

// forwardWheel batches rapid wheel bursts on remote panes into a single write
// so the remote agent renders one scroll jump instead of one full-screen frame
// per tick. The first tick goes out immediately with zero extra latency.
func (m *engine) forwardWheel(p *pane, b, x, y int) {
	if p.spec.Host == "" {
		p.forwardMouse(b, x, y, false)
		return
	}
	now := time.Now()
	if m.wheel.count > 0 && (m.wheel.pane != p.id || m.wheel.b != b) {
		m.flushWheel(now)
	}
	if m.wheel.count == 0 && !now.Before(m.wheelUntil) {
		p.forwardMouse(b, x, y, false)
		m.wheelUntil = now.Add(wheelCoalesceGap)
		return
	}
	if m.wheel.count == 0 {
		m.wheel = wheelBatch{pane: p.id, b: b, x: x, y: y, count: 1, due: m.wheelUntil}
		return
	}
	m.wheel.x, m.wheel.y = x, y
	if m.wheel.count < maxWheelBatch {
		m.wheel.count++
	}
}

func (m *engine) flushWheel(now time.Time) {
	w := m.wheel
	if w.count == 0 {
		return
	}
	m.wheel = wheelBatch{}
	_, p := m.find(w.pane)
	if m.overlay != nil && m.overlay.id == w.pane {
		p = m.overlay
	}
	if p == nil || p.stopped || p.scroll != 0 || !(p.modes[1000] || p.modes[1002] || p.modes[1003]) {
		return
	}
	seq := p.encodeMouse(w.b, w.x, w.y, false)
	if len(seq) == 0 {
		return
	}
	buf := make([]byte, 0, len(seq)*w.count)
	for range w.count {
		buf = append(buf, seq...)
	}
	p.Write(buf)
	m.wheelUntil = now.Add(wheelCoalesceGap)
}

func (m *engine) mouse(b, x, y int, release bool) {
	const wheel, ctrl, shift = 64, 16, 4
	if b&wheel != 0 && b&ctrl != 0 || m.showWizard && b&32 != 0 {
		return
	}
	press := !release && b&32 == 0 && b&wheel == 0
	left := b&3 == 0 && b&wheel == 0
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
			m.dirty = true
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
			frac = float64(y-topBarHeight) / float64(max(1, m.height-topBarHeight))
			cuts = t.ycuts
			size = m.height - topBarHeight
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
		next := max(lo+margin, min(hi-margin, frac))
		if cuts[d.index] != next {
			cuts[d.index] = next
			m.layout()
		}
		return
	}
	// Keep forwarding motion, wheel, and release to the agent that owns this
	// drag even when the pointer crosses into the top bar or another pane.
	if m.agentDrag != 0 && (release || b&32 != 0 || b&wheel != 0) {
		p := m.visible()
		if p == nil || p.id != m.agentDrag || p.scroll != 0 || !(p.modes[1000] || p.modes[1002] || p.modes[1003]) {
			m.agentDrag = 0
		} else {
			if b&32 != 0 && b&3 == 3 {
				m.agentDrag = 0
				if !p.modes[1003] {
					return
				}
			}
			if b&32 != 0 && !p.modes[1003] && !p.modes[1002] {
				return
			}
			if b&wheel != 0 {
				m.forwardWheel(p, b, x, y)
				return
			}
			m.flushWheel(time.Now())
			p.forwardMouse(b, x, y, release)
			if release && left {
				m.agentDrag = 0
			}
			return
		}
	}
	if press {
		m.agentDrag = 0
	}
	if sel := m.selection; sel != nil && sel.dragging && left && (release || b&32 != 0) {
		m.dragSelection(x, y, release)
		return
	}
	if y < topBarHeight {
		if !press || !left {
			return
		}
		for _, h := range m.hit {
			if y != h.y || x < h.x || x >= h.end {
				continue
			}
			if m.showWizard && h.action != "wizard" && h.action != "grid" && h.action != "new" {
				return
			}
			switch h.action {
			case "wizard":
				m.add = false
				m.newTab = false
				m.wizardToggle()
			case "grid":
				m.add = false
				m.newTab = false
				m.toggleWizard(true)
			case "new":
				if m.showWizard && m.newTab && !m.gridWizard {
					m.hideWizard()
					return
				}
				m.hideWizard()
				m.newTab = true
				m.wizardToggle()
			case "tab":
				m.current = h.index
				m.hideWizard()
				m.layout()
			case "close":
				m.closeTab(h.index)
			case "copy-selection":
				m.copySelection()
			}
			return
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
			for i, edge := range edges(m.height-topBarHeight, t.ycuts)[1 : len(t.ycuts)+1] {
				if y == edge+topBarHeight-1 {
					m.drag = &divider{true, i}
					return
				}
			}
		}
		if !t.zoom {
			for i, v := range t.panes {
				if v.area.contains(x, y) {
					if press && t.selected != i {
						t.selected = i
						m.dirty = true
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
	if b&ctrl != 0 && left {
		if press {
			if u := p.linkAt(x, y); u != "" {
				m.openLink(u)
			}
		}
		return
	}
	if p.scroll == 0 && b&shift == 0 && (p.modes[1000] || p.modes[1002] || p.modes[1003]) {
		if b&32 != 0 && !p.modes[1003] && (!p.modes[1002] || b&3 == 3) {
			return
		}
		if press {
			if m.selection != nil {
				m.selection = nil
				m.dirty = true
			}
			if left {
				m.agentDrag = p.id
				p.lastCopy = ""
			}
		}
		if b&wheel != 0 {
			m.forwardWheel(p, b, x, y)
			return
		}
		m.flushWheel(time.Now())
		p.forwardMouse(b, x, y, release)
		return
	}
	if b&64 != 0 {
		changed := p.scrollBy(3 * (1 - 2*(b&1)))
		m.dirty = m.dirty || changed
		return
	}
	if press && left {
		m.dirty = m.dirty || m.selection != nil
		pos := p.selectionPoint(x, y)
		m.selection = &selection{pane: p.id, start: pos, end: pos, dragging: true, x: x, y: y}
	}
}
func (m *engine) copyOutput() {
	if m.showWizard {
		return
	}
	if p := m.activeTab().active(); p != nil {
		if text := p.outputText(); text != "" {
			m.copyText(text)
			return
		}
		m.notice("No output to copy")
	}
}
func isCopyKey(code int) bool {
	return code == 'c' || code == 'C' || code == '\u0441' || code == '\u0421'
}
func isPasteKey(code int) bool {
	return code == 'v' || code == 'V' || code == '\u043c' || code == '\u041c'
}

func (m *engine) pasteClipboard(p *pane) {
	if p == nil || p.stopped {
		return
	}
	select {
	case m.clipRequests <- clipRequest{pane: p.id, remote: p.spec.Host != ""}:
	default:
		m.notice("Clipboard busy")
	}
}

// dragSelection moves a running local selection to x,y; release finishes it
// and copies.
func (m *engine) dragSelection(x, y int, release bool) {
	sel := m.selection
	p := m.visible()
	if p == nil || p.id != sel.pane {
		m.selection = nil
		return
	}
	end := p.selectionPoint(x, y)
	m.dirty = m.dirty || sel.end != end
	sel.end = end
	sel.x, sel.y = x, y
	if release {
		sel.dragging = false
		sel.nextScroll = time.Time{}
		sel.text = m.selected()
		if m.copyOnSelect && sel.end != sel.start {
			m.copySelection()
		}
	} else if sel.scrollStep(p) == 0 {
		sel.nextScroll = time.Time{}
	} else if sel.nextScroll.IsZero() {
		sel.nextScroll = time.Now().Add(selectionScrollGap)
	}
}

func (m *engine) copySelection() {
	text := m.selected()
	if text == "" {
		if p := m.visible(); p != nil {
			text = p.lastCopy
		}
	}
	if text == "" {
		m.notice("Select text with the mouse first")
		return
	}
	m.copyText(text)
}
func (m *engine) copyText(text string) {
	if text == "" {
		return
	}
	request := clipRequest{id: m.copySequence + 1, text: text}
	select {
	case m.clipRequests <- request:
		m.copySequence = request.id
		m.notice("Copying…")
	default:
		m.notice("Clipboard busy")
	}
}

type clipRequest struct {
	id     uint64
	text   string
	pane   int
	remote bool
}
type clipResult struct {
	clipRequest
	err error
}

func writeTempPNG(data []byte) (string, error) {
	f, err := os.CreateTemp("", "srv-clip-*.png")
	if err != nil {
		return "", err
	}
	if _, err := f.Write(data); err != nil {
		f.Close()
		os.Remove(f.Name())
		return "", err
	}
	if err := f.Close(); err != nil {
		os.Remove(f.Name())
		return "", err
	}
	return f.Name(), nil
}

func (m *engine) runClipboard() {
	for {
		select {
		case <-m.done:
			return
		case request := <-m.clipRequests:
			// Serialize requests to preserve ordering when Ctrl+V immediately
			// follows a copy from the same workspace.
			if request.pane != 0 {
				text, pngData, err := clipboard.Paste()
				if err == nil && len(pngData) > 0 {
					if request.remote {
						m.emit(pasteEvent{id: request.pane, image: true})
						continue
					}
					text, err = writeTempPNG(pngData)
				}
				m.emit(pasteEvent{id: request.pane, text: text, err: err})
			} else {
				m.emit(clipResult{request, clipboard.Copy(request.text)})
			}
		}
	}
}
func (m *engine) clipboardResult(result clipResult) {
	if result.id != m.copySequence {
		return
	}
	if result.err != nil {
		m.terminalControl(clipboard.OSC52(result.text))
		m.notice("Request sent to terminal · clipboard not confirmed")
		return
	}
	m.notice("✓ Copied")
	m.messageUntil = time.Now().Add(2 * time.Second)
}
func (m *engine) notify(s string) {
	s = clean(s)
	m.notice(s)
	switch terminal.Host() {
	case "Foot", "VTE":
		m.terminalControl("\x1b]777;notify;srv;" + s + "\x07")
	default:
		m.terminalControl("\x1b]9;" + s + "\x07")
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

var DEBUG = func(string, ...any) {}
