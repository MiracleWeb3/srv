package workspace

import (
	"fmt"
	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
	"time"
)

type rect struct{ x, y, w, h int }

func (r rect) contains(x, y int) bool { return x >= r.x && y >= r.y && x < r.x+r.w && y < r.y+r.h }

type pane struct {
	input            chan []byte
	halted           chan struct{}
	warn             func()
	echo             string
	id               int
	spec             terminal.Spec
	file             paneProcess
	vt               *vt.Emulator
	area             rect
	scroll, keyboard int
	historyBase      int
	historyCleared   bool
	stack            []int
	otherKeyboard    int
	otherStack       []int
	syncFrame        *paneFrame
	frameCells       []uv.Cell
	syncTimer        *time.Timer
	syncGeneration   uint64
	modes            map[int]bool
	lastCopy         string
	pendingCopy      string
	stopped          bool
	sessionAction    bool
}
type paneProcess interface {
	io.ReadWriteCloser
	Wait() error
	PID() int
	Resize(ptyio.Size) error
}
type output struct {
	p    *pane
	data []byte
	exit bool
	err  error
}

func (p *pane) takeCopy() string {
	text := p.pendingCopy
	p.pendingCopy = ""
	return text
}

func (p *pane) encodeMouse(b, x, y int, release bool) []byte {
	a := p.area
	xx, yy := max(0, min(a.w-1, x-a.x)), max(0, min(a.h-1, y-a.y))
	if p.modes[1006] {
		end := 'M'
		if release {
			end = 'm'
		}
		return fmt.Appendf(nil, "\x1b[<%d;%d;%d%c", b, xx+1, yy+1, end)
	}
	if xx < 223 && yy < 223 {
		if release {
			b = 3
		}
		return []byte{27, '[', 'M', byte(b + 32), byte(xx + 33), byte(yy + 33)}
	}
	return nil
}

func (p *pane) forwardMouse(b, x, y int, release bool) {
	if seq := p.encodeMouse(b, x, y, release); len(seq) > 0 {
		p.Write(seq)
	}
}

func (m *engine) spawn(s terminal.Spec) (*pane, error) {
	if len(s.Args) == 0 && s.SessionID == "" {
		return nil, fmt.Errorf("empty command")
	}
	m.seq++
	p := &pane{id: m.seq, spec: s, modes: map[int]bool{}, area: rect{0, 1, max(1, m.width), max(1, m.height-1)}}
	var pt paneProcess
	var e error
	size := ptyio.Size{Rows: p.area.h, Cols: p.area.w}
	if s.SessionID != "" {
		if h, ok := lookupNodeServer(s.Host); ok {
			pt, e = nodeclient.For(h).AttachSession(s.SessionID, size)
		} else {
			pt, e = ssh.AttachSession(s.Host, s.SessionID, size)
		}
	} else {
		cmd := exec.Command(s.Args[0], s.Args[1:]...)
		cmd.Env = append(os.Environ(), "TERM=xterm-256color", "COLORTERM=truecolor", "SRV_WORKSPACE_SOCKET="+m.socket, "SRV_PANE_ID="+strconv.Itoa(p.id))
		pt, e = ptyio.Start(cmd, size)
	}
	if e != nil {
		return nil, e
	}
	p.input = make(chan []byte, 256)
	p.halted = make(chan struct{})
	p.warn = func() {
		select {
		case m.events <- note("Pane busy: input queue is full"):
		default:
		}
	}
	go func() {
		for {
			select {
			case <-p.halted:
				return
			case data := <-p.input:
				for len(data) < 24<<10 {
					select {
					case more := <-p.input:
						data = append(data, more...)
					default:
						goto writeInput
					}
				}
			writeInput:
				if _, err := pt.Write(data); err != nil {
					return
				}
			}
		}
	}()
	p.file, p.vt = pt, vt.NewEmulator(p.area.w, p.area.h)
	p.vt.SetScrollbackSize(scrollbackLines)
	p.configureVT(m.emit)
	go p.drainReplies()
	p.watchProcess(m.emit)
	return p, nil
}

func (p *pane) drainReplies() {
	// x/vt writes replies synchronously. A full PTY input queue must not
	// stop draining the pipe and block the next query on the UI thread.
	b := make([]byte, 4096)
	for {
		n, err := p.vt.Read(b)
		if n > 0 {
			_, _ = p.Write(b[:n])
		}
		if err != nil {
			return
		}
	}
}

func (p *pane) watchProcess(emit func(any)) {
	drained := make(chan struct{})
	go func() {
		defer close(drained)
		// Small reads: the emulator costs ~1µs/byte, so a 32 KiB read stalls
		// keyboard and mouse input for ~30ms. Throughput is unchanged.
		buf := make([]byte, 4096)
		for {
			n, readErr := p.file.Read(buf)
			if n > 0 {
				emit(output{p: p, data: append([]byte(nil), buf[:n]...)})
			}
			if readErr != nil {
				break
			}
		}
	}()
	go func() {
		err := p.file.Wait()
		// A helper can keep the slave open after the foreground process exits.
		// Allow final output to arrive, then restore focus without waiting for it.
		timer := time.NewTimer(200 * time.Millisecond)
		defer timer.Stop()
		select {
		case <-drained:
		case <-timer.C:
		}
		emit(output{p: p, exit: true, err: err})
	}()
}

// A DEC 2026 transaction freezes just this pane's visible cells and cursor.
type paneFrame struct {
	cells         []uv.Cell
	width, height int
	top           int
	live          bool
	cursor        uv.Position
	hidden        bool
}
type syncExpiry struct {
	p          *pane
	generation uint64
}

const syncTimeout = time.Second

func (p *pane) beginFrame(emit func(any)) {
	if p.syncFrame != nil {
		return
	}
	w, h := p.vt.Width(), p.vt.Height()
	if cap(p.frameCells) < w*h {
		p.frameCells = make([]uv.Cell, w*h)
	} else {
		p.frameCells = p.frameCells[:w*h]
	}
	top := p.screenStart() - p.scroll
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			c := p.outputCell(x, top+y)
			if c == nil {
				p.frameCells[y*w+x] = uv.EmptyCell
			} else {
				p.frameCells[y*w+x] = *c
			}
		}
	}
	pt, hidden := p.cursor()
	p.syncFrame = &paneFrame{p.frameCells, w, h, top, p.scroll == 0, pt, hidden}
	p.syncGeneration++
	generation := p.syncGeneration
	p.syncTimer = time.AfterFunc(syncTimeout, func() { emit(syncExpiry{p, generation}) })
}
func (p *pane) endFrame() {
	if p.syncTimer != nil {
		p.syncTimer.Stop()
		p.syncTimer = nil
	}
	p.syncFrame = nil
}
func (p *pane) cursor() (uv.Position, bool) {
	if p.stopped {
		return uv.Position{}, true
	}
	if f := p.syncFrame; f != nil {
		return f.cursor, f.hidden || p.scroll != 0
	}
	return p.vt.CursorPosition(), p.vt.CursorHidden() || p.scroll != 0
}
func (p *pane) configureVT(emit func(any)) {
	p.vt.SetCallbacks(vt.Callbacks{
		EnableMode: func(mode ansi.Mode) {
			p.modes[mode.Mode()] = true
			if mode == ansi.ModeSynchronizedOutput {
				p.beginFrame(emit)
			}
		},
		DisableMode: func(mode ansi.Mode) {
			delete(p.modes, mode.Mode())
			if mode == ansi.ModeSynchronizedOutput {
				p.endFrame()
			}
		},
		AltScreen: func(bool) {
			p.keyboard, p.otherKeyboard = p.otherKeyboard, p.keyboard
			p.stack, p.otherStack = p.otherStack, p.stack
		},
	})
	p.vt.RegisterCsiHandler('J', func(args ansi.Params) bool {
		mode, _, _ := args.Param(0, 0)
		if mode == 3 && !p.vt.IsAltScreen() {
			p.historyCleared = true
		}
		return false // let the VT apply ED3
	})
	// The VT consumes unknown OSC sequences instead of replaying them, so an
	// agent's own OSC 52 copy never reaches the host clipboard on its own.
	p.vt.RegisterOscHandler(52, func(data []byte) bool {
		if text, ok := clipboard.DecodeOSC52(data); ok {
			p.pendingCopy = text
			p.lastCopy = text
		}
		return true
	})
	// Report support before the first transaction, and report reset after timeout.
	p.vt.RegisterCsiHandler(ansi.Command('?', '$', 'p'), func(args ansi.Params) bool {
		n, _, _ := args.Param(0, 0)
		if n != 2026 {
			return false
		}
		setting := ansi.ModeReset
		if p.syncFrame != nil {
			setting = ansi.ModeSet
		}
		io.WriteString(p.vt.InputPipe(), ansi.ReportMode(ansi.ModeSynchronizedOutput, setting))
		return true
	})
	for _, mark := range []byte{'>', '<', '?', '='} {
		prefix := mark
		p.vt.RegisterCsiHandler(ansi.Command(prefix, 0, 'u'), func(args ansi.Params) bool {
			n, _, _ := args.Param(0, 0)
			mode, _, _ := args.Param(1, 1)
			switch prefix {
			case '?':
				fmt.Fprintf(p.vt.InputPipe(), "\x1b[?%du", p.keyboard)
			case '<':
				depth := len(p.stack) - max(1, n)
				if depth < 0 {
					p.keyboard = 0
					p.stack = p.stack[:0]
				} else {
					p.keyboard = p.stack[depth]
					p.stack = p.stack[:depth]
				}
			case '>':
				if len(p.stack) == 64 {
					copy(p.stack, p.stack[1:])
					p.stack = p.stack[:63]
				}
				p.stack = append(p.stack, p.keyboard)
				p.keyboard = n & 31
			case '=':
				switch mode {
				case 1:
					p.keyboard = n & 31
				case 2:
					p.keyboard |= n & 31
				case 3:
					p.keyboard &^= n
				}
			}
			return true
		})
	}
}

// writeOutput returns how far the screen origin moved when the child cleared
// scrollback (ED 3), so a live selection can follow it.
func (p *pane) writeOutput(data []byte, selecting bool) (shift int) {
	history := p.vt.Scrollback()
	before := history.Len()
	pushedBefore := history.PushedSinceClear()
	p.historyCleared = false
	p.vt.Write(data)
	var appended int
	var overflow int
	if p.historyCleared {
		appended = int(history.PushedSinceClear())
		overflow = max(0, appended-scrollbackLines)
		shift = before + p.vt.Height()
		p.historyBase += shift
	} else {
		appended = int(history.PushedSinceClear() - pushedBefore)
		overflow = max(0, before+appended-scrollbackLines)
		if p.scroll > 0 || selecting {
			p.scroll += appended
		}
	}
	p.historyBase += overflow
	p.scroll = min(p.scroll, history.Len())
	return shift
}
func (p *pane) resize(r rect) {
	if r.w < 1 || r.h < 1 {
		return
	}
	old := p.area
	p.area = r
	if old.w != r.w || old.h != r.h {
		p.vt.Resize(r.w, r.h)
		if !p.stopped {
			p.file.Resize(ptyio.Size{Rows: r.h, Cols: r.w})
		}
	}
}
func (p *pane) stop() {
	if p == nil || p.stopped {
		return
	}
	p.stopped = true
	p.endFrame()
	close(p.halted)
	if c, ok := p.vt.InputPipe().(io.Closer); ok {
		c.Close()
	}
	go p.file.Close()
}
func (p *pane) Write(b []byte) (int, error) {
	select {
	case <-p.halted:
		return 0, os.ErrClosed
	default:
	}
	select {
	case <-p.halted:
		return 0, os.ErrClosed
	case p.input <- append([]byte(nil), b...):
		return len(b), nil
	default:
		if p.warn != nil {
			p.warn()
		}
		return 0, fmt.Errorf("PTY queue is full")
	}
}
func (p *pane) newline() string {
	if a, ok := agents.Lookup(p.spec.Agent); ok && a.NewlineSeq != "" {
		return a.NewlineSeq
	}
	if len(p.spec.Args) > 0 {
		if a, ok := agents.Lookup(filepath.Base(p.spec.Args[0])); ok && a.NewlineSeq != "" {
			return a.NewlineSeq
		}
	}
	return "\x1b\r"
}
func (p *pane) bracket(text string) error {
	text = strings.ReplaceAll(text, "\x1b", "")
	if p.modes[2004] {
		text = "\x1b[200~" + text + "\x1b[201~"
	}
	_, err := io.WriteString(p, text)
	return err
}
