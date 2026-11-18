package workspace

import (
	"encoding/json"
	"errors"
	"fmt"
	"github.com/charmbracelet/x/term"
	"io"
	"math"
	"net"
	"os"
	"os/signal"
	"path/filepath"
	"slices"
	"srv.local/launcher/internal/keyseq"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
	"syscall"
	"time"
)

type tab struct {
	id           int
	name         string
	panes        []*pane
	selected     int
	zoom         bool
	xcuts, ycuts []float64
}

func (t *tab) active() *pane {
	if t == nil || len(t.panes) == 0 {
		return nil
	}
	return t.panes[t.selected]
}

type request struct {
	r     terminal.Request
	reply chan terminal.Reply
}
type note string
type keyInput []byte
type engine struct {
	title                        string
	events                       chan any
	done                         chan struct{}
	socket, bin                  string
	tabs                         []*tab
	current, seq, width, height  int
	wizard, overlay              *pane
	overlayOwner                 int
	showWizard, add, quit, dirty bool
	menu                         *popup
	highlight                    int
	hit                          []target
	drag                         *divider
	selection                    *selection
	keys                         keyseq.Stream
	lastKey                      time.Time
	message, stats, statsHost    string
	messageUntil                 time.Time
	probing                      bool
	previous                     []string
	outerFlags                   int
}

func (m *engine) emit(ev any) {
	select {
	case m.events <- ev:
	case <-m.done:
	}
}
func (m *engine) activeTab() *tab {
	if len(m.tabs) == 0 {
		return nil
	}
	return m.tabs[m.current]
}
func (m *engine) visible() *pane {
	if m.showWizard {
		return m.wizard
	}
	p := m.activeTab().active()
	if m.overlay != nil && p != nil && p.id == m.overlayOwner {
		return m.overlay
	}
	return p
}
func (m *engine) notice(s string) {
	m.message = s
	m.messageUntil = time.Now().Add(5 * time.Second)
	m.dirty = true
}
func (m *engine) hideWizard() {
	m.showWizard = false
	if m.wizard != nil {
		m.wizard.stop()
		m.wizard = nil
	}
}
func (m *engine) wizardToggle() {
	if m.showWizard {
		m.hideWizard()
		return
	}
	if m.wizard == nil {
		p, e := m.spawn(terminal.Spec{Title: "SRV", Args: []string{m.bin, "wizard"}})
		if e != nil {
			m.notice(e.Error())
			return
		}
		m.wizard = p
	}
	m.drag = nil
	m.selection = nil
	m.showWizard = true
	m.wizard.resize(m.wizardArea())
}
func (m *engine) open(specs []terminal.Spec, split bool, ratio float64) (int, error) {
	if len(specs) == 0 {
		return 0, errors.New("пустой список проектов")
	}
	t := m.activeTab()
	if !split || t == nil {
		m.seq++
		t = &tab{id: m.seq}
	}
	var added []*pane
	for _, s := range specs {
		p, e := m.spawn(s)
		if e != nil {
			for _, a := range added {
				a.stop()
			}
			return 0, e
		}
		added = append(added, p)
	}
	if !slices.Contains(m.tabs, t) {
		m.tabs = append(m.tabs, t)
		m.current = len(m.tabs) - 1
	}
	t.selected = len(t.panes)
	t.panes = append(t.panes, added...)
	t.zoom = false
	if ratio > 0 && ratio < 1 && len(t.panes) == 2 {
		t.xcuts = []float64{ratio}
	}
	m.hideWizard()
	m.add = false
	m.selection = nil
	m.layout()
	m.dirty = true
	return added[0].id, nil
}
func (m *engine) find(id int) (*tab, *pane) {
	for _, t := range m.tabs {
		for _, p := range t.panes {
			if p.id == id {
				return t, p
			}
		}
	}
	return nil, nil
}
func (m *engine) findTab(id int) *tab {
	for _, t := range m.tabs {
		if t.id == id {
			return t
		}
	}
	return nil
}
func (m *engine) remove(t *tab, p *pane) {
	i := slices.Index(t.panes, p)
	if i < 0 {
		return
	}
	t.panes = slices.Delete(t.panes, i, i+1)
	if len(t.panes) > 0 {
		if i < t.selected {
			t.selected--
		}
		t.selected = min(t.selected, len(t.panes)-1)
		return
	}
	i = slices.Index(m.tabs, t)
	m.tabs = slices.Delete(m.tabs, i, i+1)
	if i < m.current {
		m.current--
	}
	m.current = max(0, min(m.current, len(m.tabs)-1))
}
func (m *engine) move(p *pane, dst *tab) error {
	if p == nil {
		return errors.New("окно закрыто")
	}
	src, _ := m.find(p.id)
	if src == nil || src == dst {
		return errors.New("выберите другую вкладку")
	}
	if dst == nil {
		m.seq++
		dst = &tab{id: m.seq}
		m.tabs = append(m.tabs, dst)
	}
	m.remove(src, p)
	dst.panes = append(dst.panes, p)
	dst.selected = len(dst.panes) - 1
	dst.zoom = false
	m.current = slices.Index(m.tabs, dst)
	m.hideWizard()
	m.selection = nil
	m.layout()
	return nil
}
func cuts(n int, old []float64) []float64 {
	if len(old) == n-1 {
		return old
	}
	s := make([]float64, n-1)
	for i := range s {
		s[i] = float64(i+1) / float64(n)
	}
	return s
}
func edges(size int, cut []float64) []int {
	out := []int{0}
	for i, v := range cut {
		pos := int(math.Round(float64(size) * v))
		out = append(out, max(out[i]+1, min(size-len(cut)+i-1, pos)))
	}
	return append(out, size)
}

// Keep a band of the live workspace visible on each side, including on an
// 80-column terminal. Very small terminals use the launcher's compact view.
func (m *engine) wizardArea() rect {
	h := max(1, m.height-1)
	w := max(1, min(96, m.width-2*max(2, m.width/10)))
	rows := max(1, min(20, h-2*max(2, h/9)))
	return rect{max(0, (m.width-w)/2), 1 + (h-rows)/2, w, rows}
}
func (m *engine) layout() {
	full := rect{0, 1, max(1, m.width), max(1, m.height-1)}
	if m.wizard != nil {
		m.wizard.resize(m.wizardArea())
	}
	t := m.activeTab()
	if t == nil {
		return
	}
	n := len(t.panes)
	cols := int(math.Ceil(math.Sqrt(float64(n))))
	rows := (n + cols - 1) / cols
	t.xcuts = cuts(cols, t.xcuts)
	t.ycuts = cuts(rows, t.ycuts)
	xs, ys := edges(full.w, t.xcuts), edges(full.h, t.ycuts)
	if t.zoom {
		t.active().resize(full)
	} else {
		for i, p := range t.panes {
			c, r := i%cols, i/cols
			w, h := xs[c+1]-xs[c], ys[r+1]-ys[r]
			if c < cols-1 {
				w--
			}
			if r < rows-1 {
				h--
			}
			p.resize(rect{xs[c], ys[r] + 1, max(w, 1), max(h, 1)})
		}
	}
	if m.overlay != nil {
		if _, p := m.find(m.overlayOwner); p != nil {
			m.overlay.resize(p.area)
		}
	}
}
func (m *engine) handle(r terminal.Request) (out terminal.Reply) {
	t, p := m.find(r.ID)
	dest := m.findTab(r.Tab)
	var e error
	switch r.Op {
	case "list":
		for _, t := range m.tabs {
			v := terminal.Tab{ID: t.id, Title: t.title(), Active: t == m.activeTab(), Highlight: t.id == m.highlight, Zoom: t.zoom}
			for _, p := range t.panes {
				s, a := p.spec, p.area
				v.Panes = append(v.Panes, terminal.Pane{ID: p.id, PID: p.cmd.Process.Pid, X: a.x, Y: a.y, Width: a.w, Height: a.h, Title: s.Title, Host: s.Host, Peer: s.Host, Dir: s.Dir, Agent: s.Agent, Socket: s.Socket})
			}
			out.Tabs = append(out.Tabs, v)
		}
	case "launch":
		out.ID, e = m.open(r.Specs, r.Split || m.add, r.Ratio)
	case "focus":
		if t == nil {
			t = dest
		}
		if t == nil {
			e = errors.New("вкладка закрыта")
			break
		}
		m.current = slices.Index(m.tabs, t)
		if p != nil {
			t.selected = slices.Index(t.panes, p)
		}
		m.hideWizard()
	case "title":
		if dest != nil {
			dest.name = r.Text
		}
	case "highlight":
		m.highlight = r.Tab
	case "detach":
		e = m.move(p, nil)
	case "merge":
		if dest == nil {
			e = errors.New("вкладка закрыта")
		} else {
			e = m.move(p, dest)
		}
	case "close":
		if p != nil {
			m.remove(t, p)
			p.stop()
		}
	case "paste", "screen", "overlay":
		if p == nil {
			e = errors.New("окно закрыто")
			break
		}
		switch r.Op {
		case "paste":
			e = p.bracket(r.Text)
		case "screen":
			out.Text = p.vt.String()
		case "overlay":
			if len(r.Specs) != 1 || m.overlay != nil {
				e = errors.New("локальная панель уже открыта")
				break
			}
			m.overlay, e = m.spawn(r.Specs[0])
			m.overlayOwner = p.id
		}
	case "menu":
		if t != nil {
			m.current = slices.Index(m.tabs, t)
			t.selected = slices.Index(t.panes, p)
		}
		m.showMenu(2, 2)
	case "copy":
		m.copyText(r.Text)
	case "echo":
		if p != nil {
			p.echo = clean(r.Text)
		}
	case "notify":
		m.notify(r.Text)
	default:
		e = fmt.Errorf("неизвестное действие %q", r.Op)
	}
	if e != nil {
		out.Error = e.Error()
	}
	if r.Op != "list" && r.Op != "screen" {
		m.layout()
		m.dirty = true
	}
	return
}
func (t *tab) title() string {
	if t.name != "" {
		return t.name
	}
	s := t.panes[0].spec.Title
	if len(t.panes) > 1 {
		return fmt.Sprintf("%s · Grid %d", strings.Split(s, " · ")[0], len(t.panes))
	}
	return s
}
func (m *engine) listen(ln net.Listener) {
	for {
		c, e := ln.Accept()
		if e != nil {
			return
		}
		go func() {
			defer c.Close()
			c.SetDeadline(time.Now().Add(10 * time.Second))
			var r terminal.Request
			if json.NewDecoder(io.LimitReader(c, 2<<20)).Decode(&r) != nil {
				return
			}
			reply := make(chan terminal.Reply, 1)
			m.emit(request{r, reply})
			select {
			case res := <-reply:
				json.NewEncoder(c).Encode(res)
			case <-m.done:
			}
		}()
	}
}
func Run(args []string) error {
	fd := os.Stdin.Fd()
	w, h, e := term.GetSize(fd)
	if e != nil {
		return fmt.Errorf("srv требует интерактивный терминал: %w", e)
	}
	bin, e := os.Executable()
	if e != nil {
		return e
	}
	dir, e := os.MkdirTemp("", "srv-workspace-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(dir)
	m := &engine{width: w, height: h, events: make(chan any, 128), done: make(chan struct{}), bin: bin, socket: filepath.Join(dir, "control"), dirty: true}
	ln, e := net.Listen("unix", m.socket)
	if e != nil {
		return e
	}
	defer ln.Close()
	defer close(m.done)
	st, e := term.MakeRaw(fd)
	if e != nil {
		return e
	}
	defer term.Restore(fd, st)
	fmt.Print("\x1b[?1049h\x1b[?7l\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[>1u")
	defer fmt.Print("\x1b[0m\x1b[<u\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l")
	defer func() {
		m.wizard.stop()
		m.overlay.stop()
		for _, t := range m.tabs {
			for _, p := range t.panes {
				p.stop()
			}
		}
	}()
	go m.listen(ln)
	if len(args) > 0 {
		if _, e = m.open([]terminal.Spec{{Title: filepath.Base(args[0]), Args: args}}, false, 0); e != nil {
			return e
		}
	} else {
		m.wizardToggle()
	}
	go func() {
		b := make([]byte, 32768)
		for {
			n, err := os.Stdin.Read(b)
			if n > 0 {
				m.emit(keyInput(append([]byte(nil), b[:n]...)))
			}
			if err != nil {
				m.emit(io.EOF)
				return
			}
		}
	}()
	signals := make(chan os.Signal, 2)
	signal.Notify(signals, syscall.SIGWINCH, syscall.SIGTERM, syscall.SIGHUP)
	defer signal.Stop(signals)
	frame := time.NewTimer(time.Hour)
	frame.Stop()
	defer frame.Stop()
	var frames <-chan time.Time
	var scheduled, lastFrame time.Time
	probe := time.NewTicker(5 * time.Second)
	defer probe.Stop()
	for !m.quit {
		var next time.Time
		if m.dirty {
			next = lastFrame.Add(time.Second / 60)
		}
		earliest := func(t time.Time) {
			if next.IsZero() || t.Before(next) {
				next = t
			}
		}
		if m.keys.Escape() {
			earliest(m.lastKey.Add(36 * time.Millisecond))
		}
		if m.message != "" {
			earliest(m.messageUntil)
		}
		if !next.Equal(scheduled) {
			frame.Stop()
			frames = nil
			scheduled = next
			if !next.IsZero() {
				frame.Reset(max(time.Nanosecond, time.Until(next)))
				frames = frame.C
			}
		}

		select {
		case sig := <-signals:
			if sig != syscall.SIGWINCH {
				return nil
			}
			w, h, err := term.GetSize(fd)
			if err == nil && w > 0 && h > 1 {
				m.width, m.height = w, h
				m.layout()
				m.previous = nil
				m.dirty = true
			}
		case <-probe.C:
			m.probe()
		case <-frames:
			scheduled = time.Time{}
			frames = nil
			lastFrame = time.Now()
			if time.Since(m.lastKey) > 35*time.Millisecond {
				m.keys.FlushEscape(m.key)
			}
			if m.message != "" && time.Now().After(m.messageUntil) {
				m.message = ""
				m.dirty = true
			}
			if m.dirty {
				m.draw()
				m.dirty = false
			}
		case ev := <-m.events:
			switch v := ev.(type) {
			case request:
				v.reply <- m.handle(v.r)
			case keyInput:
				m.lastKey = time.Now()
				m.keys.Feed(v, m.key)
			case error:
				return nil
			case pasteEvent:
				if _, p := m.find(v.id); p != nil {
					p.bracket(v.text)
				}
			case note:
				m.notice(string(v))
			case network:
				m.probing = false
				m.statsHost, m.stats = v.host, v.text
				m.dirty = true
			case syncExpiry:
				if !v.p.stopped && v.p.syncFrame != nil && v.p.syncGeneration == v.generation {
					v.p.endFrame()
					delete(v.p.modes, 2026)
					m.dirty = true
				}
			case output:
				p := v.p
				if p.stopped {
					continue
				}
				if !v.exit {
					p.vt.Write(v.data)
					if p == m.visible() || (m.activeTab() != nil && (m.activeTab().active() == p || (!m.activeTab().zoom && slices.Contains(m.activeTab().panes, p)))) {
						m.dirty = true
					}
					continue
				}
				p.stop()
				switch p {
				case m.wizard:
					m.wizard = nil
					m.showWizard = false
					if len(m.tabs) == 0 {
						m.quit = true
					}
				case m.overlay:
					m.overlay = nil
				default:
					if t, _ := m.find(p.id); t != nil {
						m.remove(t, p)
					}
					if m.overlayOwner == p.id {
						m.overlay.stop()
						m.overlay = nil
					}
					if v.err != nil {
						m.notice(v.err.Error())
					}
					if len(m.tabs) == 0 && !m.showWizard {
						m.wizardToggle()
					}
				}
				m.menu = nil
				m.highlight = 0
				m.layout()
				m.dirty = true
			}
		}
	}
	return nil
}
func id(s string) int { n, _ := strconv.Atoi(s); return n }
