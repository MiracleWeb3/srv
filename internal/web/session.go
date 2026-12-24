//go:build !windows

package web

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"golang.org/x/sys/unix"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"github.com/creack/pty"
	"srv.local/launcher/internal/clipboard"
)

const historyLines = 6000

type session struct {
	owner          string
	desktop        *desktopLaunch
	noShell        bool
	exitOnAgent    bool
	strictDir      bool
	isolatedAgents []string
	mu             sync.Mutex
	inputMu        sync.Mutex
	info           Info
	file           *os.File
	cmd            *exec.Cmd
	vt             *vt.Emulator
	transcript     *vt.Emulator
	lines          [historyLines]string
	count          uint64
	ioSeq          uint64
	changed        chan struct{}
	done           chan struct{}
	procMu         sync.Mutex
	finished       bool
	killGroup      func()
	waited         chan error
	receipts       map[string][32]byte
	mouse          map[int]bool
	bracket        bool
	keyboard       int
	stack          []int
	clipSeq        uint64
	clipText       string

	// Memoized preview snapshot invalidated whenever ioSeq, dimensions, or lifecycle flags change.
	previewSeq     uint64
	previewCols    int
	previewRows    int
	previewShell   bool
	previewExited  bool
	previewValid   bool
	previewWaiting bool
	previewLines   []string

	// Incremental Dual-Plane transcript resolver state (process FD memo + append-only JSONL tail cursor).
	transcriptMu sync.Mutex
	tCache       *sessionTranscriptCache

	// Per-session ordered async fire-and-forget prompt queue (avoids 50ms paste->CR sleep on wait=false).
	receiptMu     sync.Mutex
	asyncMu       sync.Mutex
	asyncPromptCh chan string
}

func spawn(l Launch, cmd *exec.Cmd) (*session, error) {
	return spawnWithID(l, cmd, secret(16))
}

func spawnWithID(l Launch, cmd *exec.Cmd, id string) (*session, error) {
	var socketDir string
	if l.Host == "local" && strings.EqualFold(l.Agent, "jcode") && cmd.Args[len(cmd.Args)-1] == "jcode" && os.Getenv("SRV_PTY_CGROUP") == "1" {
		var err error
		socketDir, err = os.MkdirTemp("", "srv-jcode-")
		if err != nil {
			return nil, err
		}
		cmd.Env = append(cmd.Env, "SRV_JCODE_SOCKET="+filepath.Join(socketDir, "agent.sock"))
	}
	cleanSockets := func() {
		if socketDir != "" {
			os.RemoveAll(socketDir)
		}
	}
	killGroup, cleanup, err := prepareSessionGroup(cmd)
	if err != nil {
		cleanSockets()
		return nil, err
	}
	pt, e := pty.StartWithSize(cmd, &pty.Winsize{Cols: uint16(l.Cols), Rows: uint16(l.Rows)})
	if e != nil {
		cleanup()
		cleanSockets()
		return nil, e
	}
	now := time.Now().UnixMilli()
	s := &session{info: Info{Launch: l, ID: id, Started: now, Updated: now, Revision: secret(8)}, cmd: cmd, file: pt, vt: vt.NewEmulator(l.Cols, l.Rows), changed: make(chan struct{}), mouse: make(map[int]bool), killGroup: killGroup, waited: make(chan error, 1), receipts: make(map[string][32]byte), done: make(chan struct{})}
	s.vt.RegisterOscHandler(777, func(data []byte) bool {
		if string(data) == "777;srv-shell" {
			s.info.Shell = true
			return true
		}
		return false
	})
	s.registerOSC52()
	s.vt.SetScrollbackSize(historyLines)
	track := func(m ansi.Mode, on bool) {
		switch m {
		case ansi.ModeBracketedPaste:
			s.bracket = on
		case ansi.DECMode(1000), ansi.DECMode(1002), ansi.DECMode(1003), ansi.DECMode(1006):
			s.mouse[m.Mode()] = on
		}
	}
	s.vt.SetCallbacks(vt.Callbacks{
		EnableMode:  func(m ansi.Mode) { track(m, true) },
		DisableMode: func(m ansi.Mode) { track(m, false) },
		AltScreen: func(on bool) {
			if on && s.transcript == nil {
				s.initAltTranscriptLocked()
			}
		},
	})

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
	go func() {
		err := cmd.Wait()
		s.procMu.Lock()
		cleanup()
		cleanSockets()
		killPTYJobs(cmd.Process.Pid)
		s.finished = true
		s.procMu.Unlock()
		s.waited <- err
	}()
	go s.read()
	return s, nil
}
func (s *session) initAltTranscriptLocked() {
	if s.transcript != nil {
		return
	}
	tr := vt.NewEmulator(max(20, s.info.Cols), max(6, s.info.Rows))
	tr.SetScrollbackSize(historyLines)
	inAlternate := true
	for _, final := range []byte{'h', 'l'} {
		fin := final
		tr.RegisterCsiHandler(ansi.Command('?', 0, fin), func(params ansi.Params) bool {
			if len(params) != 1 {
				return false
			}
			n, _, _ := params.Param(0, 0)
			if n != 47 && n != 1047 && n != 1049 {
				return false
			}
			inAlternate = fin == 'h'
			return true
		})
	}
	tr.RegisterCsiHandler('J', func(params ansi.Params) bool {
		mode, _, _ := params.Param(0, 0)
		if !inAlternate || mode != 2 {
			return false
		}
		for y := range tr.Height() {
			for x := range tr.Width() {
				tr.SetCell(x, y, nil)
			}
		}
		return true
	})
	go io.Copy(io.Discard, tr)
	s.transcript = tr
}

func (s *session) signal() { close(s.changed); s.changed = make(chan struct{}) }
func (s *session) read() {
	b := make([]byte, 32768)
	pushHistory := func(rendered string) {
		s.lines[s.count%historyLines] = rendered
		s.count++
	}
	for {
		n, e := s.file.Read(b)
		if n > 0 {
			s.mu.Lock()
			wasAlt := s.vt.IsAltScreen()
			s.vt.Write(b[:n])
			// Drain main-screen scrolled lines directly from s.vt with zero duplicate emulator overhead!
			s.vt.Scrollback().DrainRendered(pushHistory)
			if wasAlt || s.vt.IsAltScreen() {
				if s.transcript == nil {
					s.initAltTranscriptLocked()
				}
				s.transcript.Write(b[:n])
				s.transcript.Scrollback().DrainRendered(pushHistory)
			}
			s.ioSeq++
			s.info.Updated = time.Now().UnixMilli()
			s.signal()
			s.mu.Unlock()
		}
		if e != nil {
			break
		}
	}
	err := <-s.waited
	if s.transcript != nil {
		if pipe, ok := s.transcript.InputPipe().(io.Closer); ok {
			pipe.Close()
		}
	}
	if pipe, ok := s.vt.InputPipe().(io.Closer); ok {
		pipe.Close()
	}
	s.mu.Lock()
	s.file.Close()
	if err != nil {
		s.vt.WriteString("\r\n[srv] " + err.Error() + "\r\n")
	}
	s.info.Exited = true
	s.info.Updated = time.Now().UnixMilli()
	s.signal()
	s.mu.Unlock()
	close(s.done)
}
func (s *session) status() Info { s.mu.Lock(); defer s.mu.Unlock(); return s.info }
func (s *session) terminate() {
	s.procMu.Lock()
	if !s.finished {
		killPTYJobs(s.cmd.Process.Pid)
		if s.killGroup != nil {
			s.killGroup()
		}
		_ = syscall.Kill(-s.cmd.Process.Pid, syscall.SIGKILL)
		_ = syscall.Kill(s.cmd.Process.Pid, syscall.SIGKILL)
	}
	s.procMu.Unlock()
	select {
	case <-s.done:
	case <-time.After(600 * time.Millisecond):
		_ = s.file.SetReadDeadline(time.Now())
		<-s.done
	}
}

func (s *session) resize(cols, rows int) error {
	if cols < 20 || cols > 240 || rows < 6 || rows > 240 {
		return errors.New("invalid PTY size")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.info.Exited {
		return errors.New("session exited")
	}
	if cols == s.info.Cols && rows == s.info.Rows {
		return nil
	}
	if err := pty.Setsize(s.file, &pty.Winsize{Cols: uint16(cols), Rows: uint16(rows)}); err != nil {
		return err
	}
	s.vt.Resize(cols, rows)
	if s.transcript != nil {
		s.transcript.Resize(cols, rows)
	}
	s.info.Cols = cols
	s.info.Rows = rows
	s.previewValid = false
	s.signal()
	return nil
}
func (s *session) redraw() error {
	if err := s.write(input{"raw", "\x0c"}); err != nil {
		return err
	}
	s.procMu.Lock()
	defer s.procMu.Unlock()
	if s.finished {
		return errors.New("session exited")
	}
	pg, err := unix.IoctlGetInt(int(s.file.Fd()), unix.TIOCGPGRP)
	if err != nil || pg <= 0 {
		return errors.New("no active PTY process group")
	}
	return syscall.Kill(-pg, syscall.SIGWINCH)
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
	return s.writeOnce(in, "")
}
func (s *session) writeOnce(in input, key string) error {
	if len(in.Text) > 4<<20 {
		return errors.New("input too long")
	}
	s.inputMu.Lock()
	defer s.inputMu.Unlock()
	var digest [32]byte
	if key != "" {
		if !sessionID.MatchString(key) || in.Type != "prompt" {
			return errors.New("invalid prompt ID")
		}
		digest = sha256.Sum256([]byte(in.Text))
		s.receiptMu.Lock()
		prev, ok := s.receipts[key]
		s.receiptMu.Unlock()
		if ok {
			if prev != digest {
				return errors.New("prompt ID already used")
			}
			return nil
		}
	}
	if s.status().Exited {
		return errors.New("process exited")
	}
	var data string
	switch in.Type {
	case "raw":
		data = in.Text
	case "fast_cmd":
		if in.Text == "" || strings.ContainsAny(in.Text, "\x1b\x00") {
			return errors.New("invalid text")
		}
		data = strings.TrimRight(strings.ReplaceAll(in.Text, "\r\n", "\n"), "\r\n") + "\n"
	case "key":
		var ok bool
		data, ok = quickKeys[in.Text]
		if !ok {
			return errors.New("unknown key")
		}
	case "prompt", "paste":
		if in.Text == "" || strings.ContainsAny(in.Text, "\x1b\x00") {
			return errors.New("invalid text")
		}
		data = "\x1b[200~" + strings.ReplaceAll(in.Text, "\r\n", "\n") + "\x1b[201~"
	default:
		return errors.New("unknown input type")
	}
	if _, e := io.WriteString(s.file, data); e != nil {
		return e
	}
	if in.Type == "prompt" {
		select {
		case <-s.done:
			return io.EOF
		case <-time.After(50 * time.Millisecond):
		}
		_, e := io.WriteString(s.file, "\r")
		if e == nil && key != "" {
			s.receiptMu.Lock()
			s.receipts[key] = digest
			s.receiptMu.Unlock()
		}
		return e
	}
	return nil
}

// writePromptAsync validates and enqueues a fire-and-forget prompt in <20µs without ever
// blocking on inputMu (even while a previous prompt is settling), delivering bracketed paste
// + settle + CR asynchronously on a per-session FIFO worker serialized by inputMu.
func (s *session) writePromptAsync(text, key string) error {
	if len(text) > 4<<20 {
		return errors.New("input too long")
	}
	if text == "" || strings.ContainsAny(text, "\x1b\x00") {
		return errors.New("invalid text")
	}
	if s.status().Exited {
		return errors.New("process exited")
	}
	if key != "" {
		if !sessionID.MatchString(key) {
			return errors.New("invalid prompt ID")
		}
		digest := sha256.Sum256([]byte(text))
		s.receiptMu.Lock()
		if prev, ok := s.receipts[key]; ok {
			s.receiptMu.Unlock()
			if prev != digest {
				return errors.New("prompt ID already used")
			}
			return nil
		}
		s.receipts[key] = digest
		s.receiptMu.Unlock()
	}

	s.asyncMu.Lock()
	if s.asyncPromptCh == nil {
		s.asyncPromptCh = make(chan string, 64)
		go s.drainAsyncPrompts(s.asyncPromptCh)
	}
	ch := s.asyncPromptCh
	s.asyncMu.Unlock()

	select {
	case <-s.done:
		return errors.New("process exited")
	case ch <- text:
		return nil
	default:
		// Queue saturated: fall back cleanly to synchronous delivery.
		return s.writeOnce(input{Type: "prompt", Text: text}, "")
	}
}

func (s *session) drainAsyncPrompts(ch <-chan string) {
	for {
		select {
		case <-s.done:
			return
		case text := <-ch:
			s.inputMu.Lock()
			info := s.status()
			if !info.Exited {
				if info.Shell || strings.EqualFold(info.Agent, "shell") {
					cmdLine := strings.TrimRight(strings.ReplaceAll(text, "\r\n", "\n"), "\r\n") + "\n"
					_, _ = io.WriteString(s.file, cmdLine)
				} else {
					data := "\x1b[200~" + strings.ReplaceAll(text, "\r\n", "\n") + "\x1b[201~"
					if _, err := io.WriteString(s.file, data); err == nil {
						select {
						case <-s.done:
						case <-time.After(35 * time.Millisecond):
							_, _ = io.WriteString(s.file, "\r")
						}
					}
				}
			}
			s.inputMu.Unlock()
		}
	}
}

func (s *session) registerOSC52() {
	s.vt.RegisterOscHandler(52, func(data []byte) bool {
		if text, ok := clipboard.DecodeOSC52(data); ok {
			s.clipSeq++
			s.clipText = text
		}
		return true
	})
}

type streamScreen struct {
	alt, desktop bool
	noClipboard  bool
	cols, rows   int
	lines        []string
	clipSeq      uint64
	clipInit     bool
}
type frame struct {
	Seq       uint64   `json:"seq,omitempty"`
	Snapshot  bool     `json:"snapshot,omitempty"`
	History   []string `json:"history,omitempty"`
	Data      string   `json:"data"`
	Clipboard string   `json:"clipboard,omitempty"`
	Cols      int      `json:"cols"`
	Rows      int      `json:"rows"`
	Exited    bool     `json:"exited"`
}

func (s *session) frame(from uint64, first bool) (frame, uint64, <-chan struct{}) {
	return s.screenFrame(from, first, nil)
}
func (s *session) screenFrame(from uint64, first bool, client *streamScreen) (frame, uint64, <-chan struct{}) {
	s.mu.Lock()
	defer s.mu.Unlock()
	f := frame{Cols: s.info.Cols, Rows: s.info.Rows, Exited: s.info.Exited}
	var b strings.Builder
	alt := s.vt.IsAltScreen()
	if client != nil {
		first = first || alt != client.alt || f.Cols != client.cols || f.Rows != client.rows
		client.alt, client.cols, client.rows = alt, f.Cols, f.Rows
		if !client.noClipboard {
			if !client.clipInit {
				client.clipInit = true
				client.clipSeq = s.clipSeq
			} else if s.clipSeq != client.clipSeq {
				client.clipSeq = s.clipSeq
				f.Clipboard = s.clipText
			}
		}
	}
	if first || s.count-from > historyLines {
		from = s.count - min(uint64(historyLines), s.count)
		if client != nil {
			b.WriteString("\x1bc")
			f.Snapshot = true
			if alt {
				b.WriteString("\x1b[?1049h")
			}
		} else {
			b.WriteString("\x1b[H\x1b[2J\x1b[3J")
		}
		first = true
	}
	if client != nil {
		for _, m := range []int{1000, 1002, 1003, 1006, 2004} {
			if !(s.mouse[m] || m == 2004 && s.bracket) {
				fmt.Fprintf(&b, "\x1b[?%dl", m)
			}
		}
		for _, m := range []int{1000, 1002, 1003, 1006, 2004} {
			if s.mouse[m] || m == 2004 && s.bracket {
				fmt.Fprintf(&b, "\x1b[?%dh", m)
			}
		}
	}
	b.WriteString("\x1b[?2026h\x1b[?25l\x1b[?7l")
	repaint := first || from < s.count
	if client != nil && alt {
		for ; from < s.count; from++ {
			f.History = append(f.History, ansi.Strip(s.lines[from%historyLines]))
		}
	} else if first || from < s.count {
		if first && client != nil && s.count > from {
			maxInitLines := uint64(400)
			maxInitBytes := 64 << 10
			if client.desktop {
				maxInitLines = 1200
				maxInitBytes = 192 << 10
			}
			if s.count-from > maxInitLines {
				from = s.count - maxInitLines
			}
			usedBytes := 0
			trimmedFrom := s.count
			for i := s.count; i > from; i-- {
				lineBytes := len(s.lines[(i-1)%historyLines]) + 8
				if trimmedFrom < s.count && usedBytes+lineBytes > maxInitBytes {
					break
				}
				usedBytes += lineBytes
				trimmedFrom = i - 1
			}
			from = trimmedFrom
		}
		b.WriteString("\x1b[H")
		for ; from < s.count; from++ {
			b.WriteString("\x1b[2K")
			b.WriteString(s.lines[from%historyLines])
			b.WriteString("\x1b[0m\r\n")
		}
		b.WriteString(strings.Repeat("\x1b[2K\r\n", f.Rows-1))
	}
	lines := strings.Split(s.vt.Render(), "\n")
	if client != nil && client.desktop && alt && !repaint && len(client.lines) == len(lines) {
		writeAltScreenDiff(&b, client.lines, lines)
	} else {
		for row, line := range lines {
			if client != nil && !repaint && row < len(client.lines) && client.lines[row] == line {
				continue
			}
			fmt.Fprintf(&b, "\x1b[%d;1H\x1b[2K%s", row+1, line)
		}
	}
	if client != nil {
		client.lines = lines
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

func writeAltScreenDiff(b *strings.Builder, prev, curr []string) {
	top, bot := 0, len(curr)-1
	for top <= bot && prev[top] == curr[top] {
		top++
	}
	if top > bot {
		return
	}
	for bot >= top && prev[bot] == curr[bot] {
		bot--
	}
	span := bot - top + 1
	bestShift, bestScore := 0, 0
	if span >= 4 {
		rawSame := 0
		for r := top; r <= bot; r++ {
			if prev[r] == curr[r] {
				rawSame++
			}
		}
		maxShift := min(span/2, 24)
		for k := 1; k <= maxShift; k++ {
			for _, shift := range [2]int{k, -k} {
				matches, nonEmpty := 0, 0
				for r := top; r <= bot; r++ {
					src := r + shift
					if src >= top && src <= bot && prev[src] == curr[r] {
						matches++
						if curr[r] != "" {
							nonEmpty++
						}
					}
				}
				if nonEmpty >= 2 && matches > rawSame+2 && matches > bestScore {
					bestScore = matches
					bestShift = shift
				}
			}
		}
	}
	if bestShift == 0 {
		for r := top; r <= bot; r++ {
			if prev[r] == curr[r] {
				continue
			}
			fmt.Fprintf(b, "\x1b[%d;1H\x1b[2K%s", r+1, curr[r])
		}
		return
	}
	if bestShift > 0 {
		fmt.Fprintf(b, "\x1b[0m\x1b[%d;%dr\x1b[%dS\x1b[r", top+1, bot+1, bestShift)
	} else {
		fmt.Fprintf(b, "\x1b[0m\x1b[%d;%dr\x1b[%dT\x1b[r", top+1, bot+1, -bestShift)
	}
	for r := top; r <= bot; r++ {
		src := r + bestShift
		if src >= top && src <= bot && prev[src] == curr[r] {
			continue
		}
		fmt.Fprintf(b, "\x1b[%d;1H\x1b[2K%s", r+1, curr[r])
	}
}
