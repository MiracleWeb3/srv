package web

import (
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"github.com/creack/pty"
)

const historyLines = 6000

type session struct {
	mu         sync.Mutex
	inputMu    sync.Mutex
	info       Info
	file       *os.File
	cmd        *exec.Cmd
	vt         *vt.Emulator
	transcript *vt.Emulator
	lines      [historyLines]string
	count      uint64
	changed    chan struct{}
	done       chan struct{}
	bracket    bool
	keyboard   int
	stack      []int
}

func spawn(l Launch, cmd *exec.Cmd) (*session, error) {
	pt, e := pty.StartWithSize(cmd, &pty.Winsize{Cols: uint16(l.Cols), Rows: uint16(l.Rows)})
	if e != nil {
		return nil, e
	}
	now := time.Now().UnixMilli()
	s := &session{info: Info{Launch: l, ID: secret(16), Started: now, Updated: now}, cmd: cmd, file: pt, vt: vt.NewEmulator(l.Cols, l.Rows), changed: make(chan struct{}), done: make(chan struct{})}
	// The display follows alternate-screen semantics. A second VT records lines
	// that scroll off either screen, even while a full-screen agent is active.
	s.transcript = vt.NewEmulator(l.Cols, l.Rows)
	s.transcript.SetScrollbackSize(historyLines)
	inAlternate := false
	for _, final := range []byte{'h', 'l'} {
		s.transcript.RegisterCsiHandler(ansi.Command('?', 0, final), func(params ansi.Params) bool {
			if len(params) != 1 {
				return false
			}
			n, _, _ := params.Param(0, 0)
			if n != 47 && n != 1047 && n != 1049 {
				return false
			}
			inAlternate = final == 'h'
			return true
		})
	}
	// Full-screen TUIs erase and redraw the same menu repeatedly. Preserve
	// real scrollback, but do not append the old screen for every ED 2.
	s.transcript.RegisterCsiHandler('J', func(params ansi.Params) bool {
		mode, _, _ := params.Param(0, 0)
		if !inAlternate || mode != 2 {
			return false
		}
		for y := range s.transcript.Height() {
			for x := range s.transcript.Width() {
				s.transcript.SetCell(x, y, nil)
			}
		}
		return true
	})
	go io.Copy(io.Discard, s.transcript)
	s.vt.SetScrollbackSize(1)
	s.vt.SetCallbacks(vt.Callbacks{EnableMode: func(m ansi.Mode) {
		if m == ansi.ModeBracketedPaste {
			s.bracket = true
		}
	}, DisableMode: func(m ansi.Mode) {
		if m == ansi.ModeBracketedPaste {
			s.bracket = false
		}
	}})
	for _, mark := range []byte{'?', '>', '<', '='} {
		s.vt.RegisterCsiHandler(ansi.Command(mark, 0, 'u'), func(p ansi.Params) bool {
			n, _, _ := p.Param(0, 0)
			switch mark {
			case '?':
				fmt.Fprintf(s.vt.InputPipe(), "\x1b[?%du", s.keyboard)
			case '>':
				if len(s.stack) == 64 {
					s.stack = s.stack[1:]
				}
				s.stack = append(s.stack, s.keyboard)
				s.keyboard = n & 31
			case '<':
				i := len(s.stack) - max(1, n)
				if i < 0 {
					s.keyboard = 0
					s.stack = nil
				} else {
					s.keyboard = s.stack[i]
					s.stack = s.stack[:i]
				}
			case '=':
				mode, _, _ := p.Param(1, 1)
				switch mode {
				case 1:
					s.keyboard = n & 31
				case 2:
					s.keyboard |= n & 31
				case 3:
					s.keyboard &^= n
				}
			}
			return true
		})
	}
	go io.Copy(pt, s.vt)
	go s.read()
	return s, nil
}
func (s *session) signal() { close(s.changed); s.changed = make(chan struct{}) }
func (s *session) read() {
	b := make([]byte, 8192)
	for {
		n, e := s.file.Read(b)
		if n > 0 {
			s.mu.Lock()
			s.vt.Write(b[:n])
			s.transcript.Write(b[:n])
			for _, line := range s.transcript.Scrollback().Lines() {
				s.lines[s.count%historyLines] = line.Render()
				s.count++
			}
			s.transcript.ClearScrollback()
			s.info.Updated = time.Now().UnixMilli()
			s.signal()
			s.mu.Unlock()
		}
		if e != nil {
			break
		}
	}
	err := s.cmd.Wait()
	s.transcript.Close()
	if pipe, ok := s.vt.InputPipe().(io.Closer); ok {
		pipe.Close()
	}
	s.file.Close()
	s.mu.Lock()
	if err != nil {
		s.vt.WriteString("\r\n[srv] " + err.Error() + "\r\n")
	}
	s.info.Exited = true
	s.signal()
	s.mu.Unlock()
	close(s.done)
}
func (s *session) status() Info { s.mu.Lock(); defer s.mu.Unlock(); return s.info }
func (s *session) terminate() {
	select {
	case <-s.done:
		return
	default:
	}
	syscall.Kill(-s.cmd.Process.Pid, syscall.SIGHUP)
	s.file.Close()
	select {
	case <-s.done:
	case <-time.After(time.Second):
		syscall.Kill(-s.cmd.Process.Pid, syscall.SIGKILL)
		<-s.done
	}
}

type input struct {
	Type string `json:"type"`
	Text string `json:"text"`
}

var quickKeys = map[string]string{
	"Enter": "\r", "Esc": "\x1b", "Ctrl+C": "\x03", "Tab": "\t", "⇧Tab": "\x1b[Z", "Backspace": "\x7f",
	"↑": "\x1b[A", "↓": "\x1b[B", "→": "\x1b[C", "←": "\x1b[D", "y": "y", "n": "n",
}

func (s *session) write(in input) error {
	if len(in.Text) > 128<<10 {
		return errors.New("слишком длинный ввод")
	}
	s.inputMu.Lock()
	defer s.inputMu.Unlock()
	if s.status().Exited {
		return errors.New("процесс завершён")
	}
	var data string
	switch in.Type {
	case "raw":
		data = in.Text
	case "key":
		var ok bool
		data, ok = quickKeys[in.Text]
		if !ok {
			return errors.New("неизвестная клавиша")
		}
	case "prompt":
		if in.Text == "" || strings.ContainsAny(in.Text, "\x1b\x00") {
			return errors.New("недопустимый текст")
		}
		data = "\x1b[200~" + strings.ReplaceAll(in.Text, "\r\n", "\n") + "\x1b[201~"
	default:
		return errors.New("неизвестный тип ввода")
	}
	if _, e := io.WriteString(s.file, data); e != nil {
		return e
	}
	if in.Type == "prompt" {
		// Complete an accepted submission even if the phone goes offline during paste.
		select {
		case <-s.done:
			return io.EOF
		case <-time.After(50 * time.Millisecond):
		}
		_, e := io.WriteString(s.file, "\r")
		return e
	}
	return nil
}

type frame struct {
	Data   string `json:"data"`
	Cols   int    `json:"cols"`
	Rows   int    `json:"rows"`
	Exited bool   `json:"exited"`
}

func (s *session) frame(from uint64, first bool) (frame, uint64, <-chan struct{}) {
	s.mu.Lock()
	defer s.mu.Unlock()
	f := frame{Cols: s.info.Cols, Rows: s.info.Rows, Exited: s.info.Exited}
	var b strings.Builder
	if first || s.count-from > historyLines {
		from = s.count - min(uint64(historyLines), s.count)
		b.WriteString("\x1b[H\x1b[2J\x1b[3J")
		first = true
	}
	b.WriteString("\x1b[?2026h\x1b[?25l\x1b[?7l")
	if first || from < s.count {
		b.WriteString("\x1b[H")
		for ; from < s.count; from++ {
			b.WriteString("\x1b[2K")
			b.WriteString(s.lines[from%historyLines])
			b.WriteString("\x1b[0m\r\n")
		}
		b.WriteString(strings.Repeat("\x1b[2K\r\n", f.Rows-1))
	}
	// Repaint in place. ED2 on every frame would duplicate visible lines in
	// the scrollback of desktop emulators that save the screen on erase.
	for row, line := range strings.Split(s.vt.Render(), "\n") {
		fmt.Fprintf(&b, "\x1b[%d;1H\x1b[2K%s", row+1, line)
	}
	p := s.vt.CursorPosition()
	fmt.Fprintf(&b, "\x1b[%d;%dH", p.Y+1, p.X+1)
	if !s.vt.CursorHidden() {
		b.WriteString("\x1b[?25h")
	}
	if s.bracket {
		b.WriteString("\x1b[?2004h")
	} else {
		b.WriteString("\x1b[?2004l")
	}
	fmt.Fprintf(&b, "\x1b[=%du\x1b[?2026l", s.keyboard)
	f.Data = b.String()
	return f, s.count, s.changed
}
