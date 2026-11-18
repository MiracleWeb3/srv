package ssh

import (
	"context"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/terminal"

	"strings"
	"time"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/term"
)

type overlayEvent struct {
	backdrop []string
	panel    *localPanel
	input    []byte
	err      error
	opened   bool
}
type localPanel struct {
	backdrop []string
	dir      string
	cancel   context.CancelFunc
	frames   chan string
	listener net.Listener
}

func newPanel(ctx context.Context, events chan<- any) (*localPanel, error) {
	id := terminal.PaneID()
	if id <= 0 {
		return nil, fmt.Errorf("локальная панель доступна внутри srv")
	}
	dir, e := os.MkdirTemp("", "srv-link-")
	if e != nil {
		return nil, e
	}
	addr := filepath.Join(dir, "ui")
	ln, e := net.Listen("unix", addr)
	if e != nil {
		os.RemoveAll(dir)
		return nil, e
	}
	ctx, cancel := context.WithCancel(ctx)
	p := &localPanel{dir: dir, cancel: cancel, frames: make(chan string, 1), listener: ln}
	bin, e := os.Executable()
	if e != nil {
		p.close()
		return nil, e
	}
	send := func(ev overlayEvent) {
		select {
		case events <- ev:
		case <-ctx.Done():
		}
	}
	go func() {
		// Preserve the visible source pane behind the local editor. Only plain screen
		// text is requested, never history or executable terminal sequences.
		if snapshot, err := terminal.Call(terminal.Request{Op: "screen", ID: id}); err == nil {
			send(overlayEvent{panel: p, backdrop: strings.Split(command.Clean(snapshot.Text), "\n")})
		}
		_, err := terminal.Call(terminal.Request{Op: "overlay", ID: id, Specs: []terminal.Spec{{Title: "Локальный ввод", Args: []string{bin, "link-panel", addr}}}})
		if err != nil {
			send(overlayEvent{panel: p, err: err})
		}
	}()
	go func() {
		conn, err := ln.Accept()
		if err != nil {
			return
		}
		defer conn.Close()
		defer send(overlayEvent{panel: p})
		stop := context.AfterFunc(ctx, func() { conn.Close() })
		defer stop()
		send(overlayEvent{panel: p, opened: true})
		go func() {
			for {
				select {
				case <-ctx.Done():
					return
				case frame := <-p.frames:
					if _, err := io.WriteString(conn, frame); err != nil {
						return
					}
				}
			}
		}()
		buf := make([]byte, 8192)
		for {
			n, e := conn.Read(buf)
			if n > 0 {
				send(overlayEvent{panel: p, input: bytesCopy(buf[:n])})
			}
			if e != nil {
				return
			}
		}
	}()
	return p, nil
}
func (p *localPanel) close() { p.cancel(); p.listener.Close(); os.RemoveAll(p.dir) }
func (p *localPanel) draw(frame string) {
	select {
	case <-p.frames:
	default:
	}
	select {
	case p.frames <- frame:
	default:
	}
}

// The overlay has its own screen and input modes. The remote TUI beneath it
// keeps rendering, including while the editor is open.
func LinkPanel(addr string) error {
	c, e := net.DialTimeout("unix", addr, 2*time.Second)
	if e != nil {
		return e
	}
	defer c.Close()
	fd := os.Stdin.Fd()
	st, e := term.MakeRaw(fd)
	if e != nil {
		return e
	}
	defer term.Restore(fd, st)
	fmt.Print("\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[>1u")
	defer fmt.Print("\x1b[<u\x1b[?2004l\x1b[?25h\x1b[?1049l")
	go io.Copy(c, os.Stdin)
	_, e = io.Copy(os.Stdout, c)
	return e
}
func textAt(x, y int, text string) string {
	return fmt.Sprintf("\x1b[%d;%dH%s", max(1, y), max(1, x), text)
}
func panelFrame(w, h, attempt, queued int, gone bool, notice string, edit *editor, backdrop []string, now time.Time) string {
	var b strings.Builder
	b.WriteString("\x1b[?2026h\x1b[H\x1b[2J\x1b[2m")
	for i, line := range backdrop[:min(len(backdrop), h)] {
		if line != "" {
			b.WriteString(textAt(1, i+1, ansi.Truncate(line, w, "")))
		}
	}
	b.WriteString("\x1b[0m")
	lineAt := func(x, y int, s string) string { return textAt(x, y, "\x1b[2K"+s) }
	width := max(1, w-2)
	if gone {
		b.WriteString(lineAt(2, 1, "SRV LINK · Соединение закрыто"))
	} else if attempt > 0 {
		spin := []rune("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")[(now.UnixMilli()/90)%10]
		b.WriteString(lineAt(2, 1, "\x1b[38;2;249;226;175m"+ansi.Truncate(fmt.Sprintf("%c Связь потеряна · dtach · попытка #%d", spin, attempt), width, "…")+"\x1b[0m"))
		b.WriteString(lineAt(2, 2, ansi.Truncate(fmt.Sprintf("Можно печатать · в очереди %d байт · Ctrl+] выйти", queued), width, "…")))
	}
	if notice != "" {
		b.WriteString(lineAt(2, 4, ansi.Truncate(notice, width, "…")))
	}
	if edit != nil {
		title := "LOCAL COMPOSE   Enter отправить · Shift+Enter строка · Esc отмена"
		// Wrap the editable buffer and keep its insertion point in the visible slice.
		span := max(128, width*12)
		before := string(edit.text[max(0, edit.cursor-span):edit.cursor])
		after := string(edit.text[edit.cursor:min(len(edit.text), edit.cursor+span)])
		rows := strings.Split(ansi.Hardwrap(before+"▏"+after, width, true), "\n")
		cursorRow := len(strings.Split(ansi.Hardwrap(before+"▏", width, true), "\n")) - 1
		cap := max(1, min(8, h-5))
		start := max(0, min(cursorRow-cap+1, len(rows)-cap))
		count := min(cap, len(rows))
		y := max(1, h-count)
		b.WriteString(lineAt(2, y, "\x1b[38;2;203;166;247m"+ansi.Truncate(title, width, "…")+"\x1b[0m"))
		for i := 0; i < count; i++ {
			b.WriteString(lineAt(2, y+i+1, rows[start+i]))
		}
	} else if attempt > 0 {
		b.WriteString(lineAt(2, h, "Alt+Space / Ctrl+G · локальный редактор"))
	}
	b.WriteString("\x1b[?2026l")
	return b.String()
}
func loader(w, h int, host, stage string, frame int, elapsed time.Duration) string {
	width := min(49, max(6, w-2))
	x := (w-width)/2 + 1
	y := max(1, h/2-2)
	inner := width - 2
	line := func(s string) string {
		s = ansi.Truncate(s, inner, "…")
		return "│" + s + strings.Repeat(" ", inner-ansi.StringWidth(s)) + "│"
	}
	bar := []rune("░░░░░░░░░░░░")
	for i := range bar {
		if (i+frame/2)%len(bar) < 4 {
			bar[i] = '▓'
		}
	}
	title := ansi.Truncate(" ✦ SRV LINK · "+host+" ", inner, "…")
	return "\x1b[38;2;137;180;250m" + textAt(x, y, "╭"+title+strings.Repeat("─", inner-ansi.StringWidth(title))+"╮") + textAt(x, y+1, line("  "+string(bar)+fmt.Sprintf("  TCP LowDelay · %d мс с начала", max(0, elapsed.Milliseconds())))) + textAt(x, y+2, line("  ▸ "+stage)) + textAt(x, y+3, "╰"+strings.Repeat("─", inner)+"╯") + "\x1b[0m"
}
