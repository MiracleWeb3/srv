package workspace

import (
	"fmt"
	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"github.com/creack/pty"
	"io"
	"os"
	"os/exec"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
	"syscall"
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
	cmd              *exec.Cmd
	file             *os.File
	vt               *vt.Emulator
	area             rect
	scroll, keyboard int
	stack            []int
	otherKeyboard    int
	otherStack       []int
	syncFrame        *paneFrame
	frameCells       []uv.Cell
	syncTimer        *time.Timer
	syncGeneration   uint64
	modes            map[int]bool
	stopped          bool
}
type output struct {
	p    *pane
	data []byte
	exit bool
	err  error
}

func (m *engine) spawn(s terminal.Spec) (*pane, error) {
	if len(s.Args) == 0 {
		return nil, fmt.Errorf("пустая команда")
	}
	m.seq++
	p := &pane{id: m.seq, spec: s, modes: map[int]bool{}, area: rect{0, 1, max(1, m.width), max(1, m.height-1)}}
	cmd := exec.Command(s.Args[0], s.Args[1:]...)
	cmd.Env = append(os.Environ(), "TERM=xterm-256color", "COLORTERM=truecolor", "SRV_WORKSPACE_SOCKET="+m.socket, "SRV_PANE_ID="+strconv.Itoa(p.id))
	pt, e := pty.StartWithSize(cmd, &pty.Winsize{Rows: uint16(p.area.h), Cols: uint16(p.area.w)})
	if e != nil {
		return nil, e
	}
	p.input = make(chan []byte, 256)
	p.halted = make(chan struct{})
	p.warn = func() {
		select {
		case m.events <- note("Панель занята: очередь ввода заполнена"):
		default:
		}
	}
	go func() {
		for {
			select {
			case <-p.halted:
				return
			case data := <-p.input:
				if _, err := pt.Write(data); err != nil {
					return
				}
			}
		}
	}()
	p.file, p.cmd, p.vt = pt, cmd, vt.NewEmulator(p.area.w, p.area.h)
	p.vt.SetScrollbackSize(3000)
	p.configureVT(m.emit)
	// Drain VT query replies independently; the emulator uses a synchronous pipe.
	go io.Copy(p, p.vt)
	go func() {
		buf := make([]byte, 32768)
		for {
			n, readErr := pt.Read(buf)
			if n > 0 {
				m.emit(output{p: p, data: append([]byte(nil), buf[:n]...)})
			}
			if readErr != nil {
				break
			}
		}
		err := cmd.Wait()
		m.emit(output{p: p, exit: true, err: err})
	}()
	return p, nil
}

// A DEC 2026 transaction freezes just this pane's visible cells and cursor.
type paneFrame struct {
	cells         []uv.Cell
	width, height int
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
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			c := p.liveCell(x, y)
			if c == nil {
				p.frameCells[y*w+x] = uv.EmptyCell
			} else {
				p.frameCells[y*w+x] = *c
			}
		}
	}
	pt, hidden := p.cursor()
	p.syncFrame = &paneFrame{p.frameCells, w, h, pt, hidden}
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
	if f := p.syncFrame; f != nil {
		return f.cursor, f.hidden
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
			p.scroll = 0
			p.keyboard, p.otherKeyboard = p.otherKeyboard, p.keyboard
			p.stack, p.otherStack = p.otherStack, p.stack
		},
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
func (p *pane) resize(r rect) {
	if r.w < 1 || r.h < 1 {
		return
	}
	old := p.area
	p.area = r
	if old.w != r.w || old.h != r.h {
		p.vt.Resize(r.w, r.h)
		pty.Setsize(p.file, &pty.Winsize{Rows: uint16(r.h), Cols: uint16(r.w)})
	}
}
func (p *pane) stop() {
	if p == nil || p.stopped {
		return
	}
	p.stopped = true
	p.endFrame()
	close(p.halted)
	p.file.Close()
	p.cmd.Process.Signal(syscall.SIGHUP)
	if c, ok := p.vt.InputPipe().(io.Closer); ok {
		c.Close()
	}
}
func (p *pane) Write(b []byte) (int, error) {
	select {
	case <-p.halted:
		return 0, os.ErrClosed
	case p.input <- append([]byte(nil), b...):
		return len(b), nil
	default:
		p.warn()
		return 0, fmt.Errorf("очередь PTY заполнена")
	}
}
func (p *pane) bracket(text string) error {
	text = strings.ReplaceAll(text, "\x1b", "")
	if p.modes[2004] {
		text = "\x1b[200~" + text + "\x1b[201~"
	}
	_, err := io.WriteString(p, text)
	return err
}
