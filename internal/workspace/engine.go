package workspace

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net"
	"os"
	"os/signal"
	"path/filepath"
	"slices"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/keyseq"
	"srv.local/launcher/internal/localipc"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
	"time"

	uv "github.com/charmbracelet/ultraviolet"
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
type wheelBatch struct {
	pane  int
	b     int
	x, y  int
	count int
	due   time.Time
}

type engine struct {
	title                        string
	events                       chan any
	done                         chan struct{}
	socket, bin                  string
	tabs                         []*tab
	current, seq, width, height  int
	wizard, overlay              *pane
	gridWizard                   bool
	overlayOwner                 int
	showWizard, add, newTab, quit, dirty bool
	menu                         *popup
	rename                       *renamePrompt
	highlight                    int
	hit                          []target
	drag                         *divider
	selection                    *selection
	agentDrag                    int
	wheel                        wheelBatch
	wheelUntil                   time.Time
	keys                         keyseq.Stream
	lastKey                      time.Time
	message, stats, statsHost    string
	messageUntil                 time.Time
	probing                      bool
	front, back                  frame
	blank                        uv.Line
	control                      strings.Builder
	cursorOnScreen               uv.Position
	clearScreen                  bool
	outerFlags                   int
	copyOnSelect                 bool
	clipRequests                 chan clipRequest
	copySequence                 uint64
	openURLFn                    func(string) error
	palette                      palette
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
func (m *engine) terminalControl(sequence string) {
	m.control.WriteString(sequence)
	m.dirty = true
}
func (m *engine) hideWizard() {
	m.dirty = m.dirty || m.showWizard
	m.showWizard = false
	m.gridWizard = false
	m.add = false
	m.newTab = false
	if m.wizard != nil {
		m.wizard.stop()
		m.wizard = nil
	}
}
func (m *engine) wizardToggle() {
	m.toggleWizard(false)
}
func (m *engine) toggleWizard(grid bool) {
	if m.showWizard {
		same := grid == m.gridWizard
		m.hideWizard()
		if same || !grid {
			return
		}
	}
	if m.wizard == nil {
		args := []string{m.bin, "wizard"}
		if grid {
			args = append(args, "--grid")
		} else if m.newTab {
			args = append(args, "--tab")
		}
		p, e := m.spawn(terminal.Spec{Title: "SRV", Args: args})
		if e != nil {
			m.add = false
			m.newTab = false
			m.notice(e.Error())
			return
		}
		m.wizard = p
	}
	m.drag = nil
	m.selection = nil
	m.agentDrag = 0
	m.showWizard = true
	m.gridWizard = grid
	m.wizard.resize(m.wizardArea())
	m.dirty = true
}
func (m *engine) open(specs []terminal.Spec, split, replace bool, ratio float64) (int, error) {
	if len(specs) == 0 {
		return 0, errors.New("пустой список проектов")
	}
	t := m.activeTab()
	if (!split && !replace) || t == nil {
		m.seq++
		t = &tab{id: m.seq}
	}
	if replace && t.selected < len(t.panes) {
		for _, s := range specs {
			if p := t.panes[t.selected]; s.SessionID != "" && p.spec.SessionID == s.SessionID {
				// Replacing a pane with the session it already shows is a no-op
				// that would otherwise attach the same session twice.
				m.hideWizard()
				m.add = false
				return p.id, nil
			}
		}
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
	if replace && len(t.panes) > 0 && t.active().spec.SessionID != "" {
		t.active().stop()
		t.panes = slices.Replace(t.panes, t.selected, t.selected+1, added...)
	} else {
		t.selected = len(t.panes)
		t.panes = append(t.panes, added...)
	}
	t.zoom = false
	if ratio > 0 && ratio < 1 && len(t.panes) == 2 {
		t.xcuts = []float64{ratio}
	}
	m.hideWizard()
	m.add = false
	m.selection = nil
	m.agentDrag = 0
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
	m.agentDrag = 0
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
	if m.gridWizard {
		return rect{1, topBarHeight, max(1, m.width-2), max(1, m.height-topBarHeight)}
	}
	h := max(1, m.height-topBarHeight)
	w := max(1, min(96, m.width-2*max(2, m.width/10)))
	rows := max(1, min(20, h-2*max(2, h/9)))
	return rect{max(0, (m.width-w)/2), topBarHeight + (h-rows)/2, w, rows}
}
func (m *engine) resizeViewport(size ptyio.Size) {
	if size.Cols < 1 || size.Rows < 1 || (size.Cols == m.width && size.Rows == m.height) {
		return
	}
	m.width, m.height = size.Cols, size.Rows
	m.layout()
	m.clearScreen = true
}

func (m *engine) layout() {
	m.dirty = true
	contentHeight := m.height - topBarHeight
	if contentHeight <= 0 {
		return
	}
	full := rect{0, topBarHeight, max(1, m.width), contentHeight}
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
			p.resize(rect{xs[c], ys[r] + topBarHeight, max(w, 1), max(h, 1)})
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
				v.Panes = append(v.Panes, terminal.Pane{ID: p.id, PID: p.file.PID(), X: a.x, Y: a.y, Width: a.w, Height: a.h, Title: s.Title, Host: s.Host, Peer: s.Host, Dir: s.Dir, Agent: s.Agent, Socket: s.Socket, SessionID: s.SessionID})
			}
			out.Tabs = append(out.Tabs, v)
		}
	case "launch":
		split := (r.Split || m.add) && !m.newTab
		replace := r.Replace && !m.add && !m.newTab
		out.ID, e = m.open(r.Specs, split, replace, r.Ratio)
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
	if len(args) == 0 {
		return run(nil)
	}
	return RunSpec(terminal.Spec{Title: filepath.Base(args[0]), Args: args})
}

func RunSpec(spec terminal.Spec) error { return run(&spec) }

func run(spec *terminal.Spec) error {
	size, e := ptyio.ScreenSize()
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
	m := &engine{width: size.Cols, height: size.Rows, events: make(chan any, 128), done: make(chan struct{}), bin: bin, dirty: true, copyOnSelect: true}
	if cfg, err := config.Load(config.DefaultPath()); err == nil {
		m.copyOnSelect = cfg.CopyOnSelect
	}
	ln, socket, e := localipc.Listen(dir, "control")
	if e != nil {
		return e
	}
	m.socket = socket
	defer ln.Close()
	defer close(m.done)
	restore, e := ptyio.Raw()
	if e != nil {
		return e
	}
	defer restore()
	fmt.Print("\x1b[?1049h\x1b[?7l\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[>1u\x1b]11;?\x07\x1b]10;?\x07")
	terminalFrames := make(chan string, 1)
	written := make(chan error, 1)
	writing := false
	go func() {
		for data := range terminalFrames {
			_, err := os.Stdout.WriteString(data)
			written <- err
		}
	}()
	defer func() {
		close(terminalFrames)
		if writing {
			<-written
		}
		fmt.Print("\x1b[0m\x1b[<u\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l")
	}()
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
	m.clipRequests = make(chan clipRequest, 16)
	go m.runClipboard()
	if spec != nil {
		if _, e = m.open([]terminal.Spec{*spec}, false, false, 0); e != nil {
			return e
		}
	} else {
		m.wizardToggle()
	}
	input := make(chan []byte, 16)
	go func() {
		defer close(input)
		b := make([]byte, 32768)
		for {
			n, err := os.Stdin.Read(b)
			if n > 0 {
				select {
				case input <- slices.Clone(b[:n]):
				case <-m.done:
					return
				}
			}
			if err != nil {
				return
			}
		}
	}()
	readInput := func(data []byte) {
		m.lastKey = time.Now()
		m.keys.Feed(data, m.key)
	}
	signals := make(chan os.Signal, 2)
	signal.Notify(signals, ptyio.ExitSignals()...)
	defer signal.Stop(signals)
	resize, stopResize := ptyio.WatchResize()
	defer stopResize()
	frame := time.NewTimer(time.Hour)
	frame.Stop()
	defer frame.Stop()
	var frames <-chan time.Time
	var scheduled, lastFrame time.Time
	probe := time.NewTicker(5 * time.Second)
	defer probe.Stop()
	for !m.quit {
		// Keep keyboard and mouse responsive even when multiple PTYs have
		// queued output. Process at most one input read before the main select.
		select {
		case data, open := <-input:
			if !open {
				return nil
			}
			readInput(data)
			if m.quit {
				return nil
			}
		default:
		}
		var next time.Time
		if m.dirty && !writing {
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
		if s := m.selection; s != nil && !s.nextScroll.IsZero() {
			earliest(s.nextScroll)
		}
		if m.wheel.count > 0 && !m.wheel.due.IsZero() {
			earliest(m.wheel.due)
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
		case <-signals:
			return nil
		case data, open := <-input:
			if !open {
				return nil
			}
			readInput(data)
		case size := <-resize:
			m.resizeViewport(size)
		case <-probe.C:
			m.probe()
		case err := <-written:
			writing = false
			if err != nil {
				return nil
			}
		case <-frames:
			scheduled = time.Time{}
			frames = nil
			now := time.Now()
			m.scrollSelection(now)
			if m.wheel.count > 0 && !now.Before(m.wheel.due) {
				m.flushWheel(now)
			}
			if now.Sub(m.lastKey) > 35*time.Millisecond {
				m.keys.FlushEscape(m.key)
			}
			if m.message != "" && !now.Before(m.messageUntil) {
				m.message = ""
				m.dirty = true
			}
			if m.dirty && !writing {
				// A slow terminal can hold one write. Coalesce newer changes
				// in the model until it drains, without blocking PTY input.
				output := m.control.String() + m.renderFrame()
				m.control.Reset()
				if output != "" {
					terminalFrames <- output
					writing = true
					lastFrame = now
				}
				m.dirty = false
			}
		case ev := <-m.events:
			switch v := ev.(type) {
			case request:
				v.reply <- m.handle(v.r)
			case pasteEvent:
				_, p := m.find(v.id)
				if m.overlay != nil && m.overlay.id == v.id {
					p = m.overlay
				}
				if p != nil && !p.stopped {
					if v.err != nil {
						m.notice(v.err.Error())
						break
					}
					if v.image {
						m.uploadImage(p.id)
						break
					}
					p.scroll = 0
					m.selection = nil
					m.agentDrag = 0
					if err := p.bracket(v.text); err != nil {
						m.notice(err.Error())
					}
					m.dirty = true
				}
			case sessionActionDone:
				m.finishSessionAction(v)
			case note:
				m.notice(string(v))
			case clipResult:
				m.clipboardResult(v)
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
					selected := m.selection != nil && m.selection.pane == p.id
					frozen := p.syncFrame
					shift := p.writeOutput(v.data, selected && m.selection.dragging)
					if text := p.takeCopy(); text != "" && p == m.visible() {
						m.copyText(text)
					}
					if selected && shift != 0 {
						// The child cleared scrollback (Claude Code does it on every
						// repaint): keep the drag, move its endpoints with the text.
						s := m.selection
						s.start.Y += shift
						s.end.Y += shift
						m.dirty = true
					}
					tab := m.activeTab()
					if (frozen == nil || p.syncFrame != frozen) &&
						(p == m.visible() || tab != nil && (tab.active() == p || !tab.zoom && slices.Contains(tab.panes, p))) {
						m.dirty = true
					}
					continue
				}
				m.paneExited(v)
			}
		}
	}
	return nil
}
func id(s string) int { n, _ := strconv.Atoi(s); return n }
