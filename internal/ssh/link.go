package ssh

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"regexp"
	"srv.local/launcher/internal/keyseq"
	"strings"
	"syscall"
	"time"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/ansi/parser"
	"github.com/charmbracelet/x/term"
	"github.com/creack/pty"
)

const frameInterval = time.Second / 60

type childEvent struct {
	c    *connection
	data []byte
	done bool
	err  error
}
type localInput []byte
type inputEnd struct{}
type connection struct {
	file   *os.File
	cmd    *exec.Cmd
	write  chan []byte
	cancel context.CancelFunc
}

func (c *connection) stop() {
	c.cancel()
	// A blocked writer must not retain this PTY or its children after hangup.
	syscall.Kill(-c.cmd.Process.Pid, syscall.SIGHUP)
	c.file.Close()
}
func connect(ctx context.Context, args []string, ws *pty.Winsize, events chan<- any) (*connection, error) {
	cmd := exec.Command(args[0], args[1:]...)
	f, err := pty.StartWithSize(cmd, ws)
	if err != nil {
		return nil, err
	}
	childCtx, cancel := context.WithCancel(ctx)
	c := &connection{f, cmd, make(chan []byte), cancel}
	send := func(v childEvent) {
		select {
		case events <- v:
		case <-childCtx.Done():
		}
	}
	go func() {
		buf := make([]byte, 32768)
		for {
			n, e := f.Read(buf)
			if n > 0 {
				send(childEvent{c: c, data: bytesCopy(buf[:n])})
			}
			if e != nil {
				break
			}
		}
		e := cmd.Wait()
		send(childEvent{c: c, done: true, err: e})
	}()
	go func() {
		for {
			select {
			case <-childCtx.Done():
				return
			case b := <-c.write:
				if _, e := f.Write(b); e != nil {
					// The prefix accepted by SSH may already have crossed the network.
					syscall.Kill(-cmd.Process.Pid, syscall.SIGHUP)
					return
				}
			}
		}
	}()
	return c, nil
}

type inputPacket struct {
	data  []byte
	draft string
}
type link struct {
	lastDraft, recoverDraft        string
	submitted, started             time.Time
	startup                        []byte
	trailer                        kittenTrailer
	restore                        []byte
	readyAt                        time.Time
	bootstrap                      bool
	job                            Job
	ctx                            context.Context
	events                         chan any
	ws                             *pty.Winsize
	child                          *connection
	keys, panelKeys                keyseq.Stream
	esc, panelEsc                  time.Time
	ready, loading, paste, gone    bool
	identity, nonce, stage, notice string
	markers                        wireMarkers
	parser                         *ansi.Parser
	prediction                     prediction
	queue                          []inputPacket
	queued, attempt, frame         int
	edit, draft                    *editor
	panel                          *localPanel
	retry, lastUI                  time.Time
	quit                           bool
}

func (l *link) start() error {
	l.started = time.Now()
	args, e := l.job.transport(l.nonce, l.identity)
	if e != nil {
		return e
	}
	l.bootstrap = l.identity == ""
	l.markers.tail = nil
	l.parser.Reset()
	l.child, e = connect(l.ctx, args, l.ws, l.events)
	return e
}
func (l *link) closePanel() {
	if l.panel != nil {
		l.panel.close()
		l.panel = nil
	}
	l.panelKeys = keyseq.Stream{}
}
func (l *link) showPanel() {
	if l.panel == nil {
		p, e := newPanel(l.ctx, l.events)
		if e != nil {
			l.notice = e.Error()
			fmt.Fprintf(os.Stderr, "\r\n[srv] %s\r\n", l.notice)
			return
		}
		l.panel = p
	}
	l.drawPanel()
}
func (l *link) drawPanel() {
	if l.panel != nil {
		l.panel.draw(panelFrame(int(l.ws.Cols), int(l.ws.Rows), l.attempt, l.queued, l.gone, l.notice, l.edit, l.panel.backdrop, time.Now()))
		l.lastUI = time.Now()
	}
}
func (l *link) stopLoader() {
	if l.loading {
		fmt.Print("\x1b[0m\x1b[H\x1b[2J\x1b[?25h")
		l.loading = false
	}
}
func (l *link) output(data []byte) {
	if len(data) == 0 {
		return
	}
	if l.loading {
		data = append(l.startup, data...)
		l.startup = nil
		save := []byte("\x1b[?s\x1b[>u\x1b[?19997h")
		request := []byte("\x1bP@kitty-ssh|")
		for len(data) > 0 {
			var n int
			switch {
			case bytes.HasPrefix(data, save):
				n = len(save)
			case bytes.HasPrefix(data, request):
				end := bytes.Index(data, []byte("\x1b\\"))
				if end < 0 && len(data) < 8192 {
					l.startup = bytesCopy(data)
					return
				}
				if end >= 0 {
					n = end + 2
					l.stage = "Передача окружения Kitty"
				}
			case bytes.HasPrefix(save, data) || bytes.HasPrefix(request, data):
				l.startup = bytesCopy(data)
				return
			}
			if n == 0 {
				l.stopLoader()
				break
			}
			os.Stdout.Write(data[:n])
			data = data[n:]
		}
		if len(data) == 0 {
			return
		}
	}
	l.prediction.clear(os.Stdout)
	l.prediction.output(data, time.Now())
	for _, b := range data {
		l.parser.Advance(b)
	}
	os.Stdout.Write(data)
}

var socketIdentity = regexp.MustCompile("^[0-9a-f]{64}$")

func (l *link) mark(kind string) {
	switch {
	case kind == "setup":
		l.stage = "Проверка dtach и запуск сессии"
		return
	case kind == "gone" && l.attempt > 0:
		l.gone = true
		l.notice = "Исходная сессия завершена · R новый вход с черновиком · Ctrl+] выход"
		l.showPanel()
		return
	case strings.HasPrefix(kind, "dtach:") && socketIdentity.MatchString(kind[6:]):
		if l.identity != "" && l.identity != kind[6:] {
			if l.child != nil {
				l.child.stop()
				l.child = nil
			}
			l.mark("gone")
			return
		}
		l.identity = kind[6:]
	case kind == "direct" && l.identity == "":
	default:
		return
	}
	l.ready = true
	l.notice = ""
	l.attempt = 0
	l.retry = time.Time{}
	l.readyAt = time.Now()
	if l.edit == nil && l.draft != nil && len(l.draft.text) > 0 {
		l.edit = l.draft
		if l.recoverDraft != "" {
			l.notice = "Ctrl+R · вернуть текст с неизвестным статусом доставки"
		}
		l.draft = nil
		l.showPanel()
	}
	if l.edit == nil {
		l.closePanel()
	} else {
		l.drawPanel()
	}
}
func (l *link) enqueue(b []byte, draft string) {
	if len(b) == 0 {
		return
	}
	// Byte slices handed to the transport are removed exactly once. Queue items
	// staying here have never been submitted to an SSH client.
	l.queue = append(l.queue, inputPacket{data: bytesCopy(b), draft: draft})
	l.queued += len(b)
}
func (l *link) key(b []byte, pasted bool) {
	if l.gone && l.child == nil && l.edit == nil && !pasted && (string(b) == "r" || string(b) == "R") {
		// A replacement shell must never receive keystrokes buffered for the old process.
		draft := &editor{}
		for _, part := range l.queue {
			text := strings.ReplaceAll(strings.ReplaceAll(string(part.data), "\x1b[200~", ""), "\x1b[201~", "")
			draft.key([]byte(ansi.Strip(text)), true)
		}
		if l.draft != nil {
			draft.insert(string(l.draft.text))
		}
		l.draft = draft
		l.queue = nil
		l.queued = 0
		l.attempt = 0
		l.gone = false
		l.identity = ""
		if len(l.restore) > 0 {
			os.Stdout.Write(l.restore)
			l.restore = nil
		}
		l.closePanel()
		l.paste = false
		l.notice = ""
		l.loading = true
		l.stage = "Новое SSH-соединение"
		fmt.Print("\x1b[?25l")
		if e := l.start(); e != nil {
			l.disconnected(e)
		}
		return
	}
	s := string(b)
	if l.attempt > 0 && !pasted && (s == "\x1d" || s == "\x1b[93;5u") {
		l.quit = true
		return
	}
	if !pasted && (s == "\x1b[32;3:3u" || s == "\x1b[103;5:3u") {
		return
	}
	if l.edit != nil {
		if !pasted && (s == "\x12" || s == "\x1b[114;5u") && l.recoverDraft != "" {
			l.edit.insert(l.recoverDraft)
			l.recoverDraft = ""
			l.notice = ""
			return
		}
		submit, cancel := l.edit.key(b, pasted)
		if submit {
			text := string(l.edit.text)
			if text != "" {
				if l.paste {
					text = "\x1b[200~" + text + "\x1b[201~"
				}
				l.enqueue([]byte(text+"\r"), string(l.edit.text))
			}
		}
		if submit || cancel {
			l.edit = nil
			if l.attempt == 0 {
				l.closePanel()
			}
		}
		return
	}
	if !pasted && isCompose(s) {
		l.edit = l.draft
		l.draft = nil
		if l.edit == nil {
			l.edit = &editor{}
		}
		l.prediction.reset()
		l.prediction.clear(os.Stdout)
		l.showPanel()
		if l.panel == nil {
			l.edit = nil
		}
		return
	}
	if l.ready && !pasted {
		l.prediction.typed(b, time.Now())
	} else {
		l.prediction.reset()
	}
	l.enqueue(b, "")
}
func (l *link) input(b []byte, fromPanel bool) {
	if l.attempt == 0 && !l.ready {
		// This path also carries host verification, authentication and the SSH
		// kitten's binary bootstrap replies. Never inspect or predict their contents.
		l.enqueue(b, "")
		return
	}
	stream, deadline := &l.keys, &l.esc
	if fromPanel {
		stream, deadline = &l.panelKeys, &l.panelEsc
	}
	stream.Feed(b, l.key)
	if stream.Escape() {
		*deadline = time.Now().Add(20 * time.Millisecond)
	}
	l.drawPanel()
}
func (l *link) refresh(now time.Time) {
	for i, k := range []*keyseq.Stream{&l.keys, &l.panelKeys} {
		due := l.esc
		if i == 1 {
			due = l.panelEsc
		}
		if !now.Before(due) {
			k.FlushEscape(l.key)
		}
	}
	if l.loading && l.ready && now.Sub(l.readyAt) > 250*time.Millisecond {
		l.stopLoader()
		if len(l.startup) > 0 {
			os.Stdout.Write(l.startup)
			l.startup = nil
		}
	}
	if l.loading && l.parser.State() == parser.GroundState {
		fmt.Print(loader(int(l.ws.Cols), int(l.ws.Rows), l.job.Host, l.stage, l.frame, now.Sub(l.started)))
		l.frame++
	}
	if len(l.prediction.pending) > 0 && now.Sub(l.prediction.first) > 2*time.Second {
		l.prediction.reset()
	}
	if l.ready && l.parser.State() == parser.GroundState && l.edit == nil {
		l.prediction.render(os.Stdout, l.prediction.desired(now))
	}
	if l.attempt > 0 && now.Sub(l.lastUI) >= 100*time.Millisecond {
		l.drawPanel()
	}
}
func (l *link) disconnected(err error) error {
	wasReady := l.ready
	l.ready = false
	l.prediction.clear(os.Stdout)
	l.prediction.reset()
	if wasReady && time.Since(l.submitted) < 30*time.Second {
		l.recoverDraft = l.lastDraft
	}
	l.lastDraft = ""
	if l.gone {
		return nil
	}
	if err == nil && l.attempt == 0 {
		l.quit = true
		return err
	}
	if l.identity == "" {
		var exit *exec.ExitError
		if wasReady && errors.As(err, &exit) && exit.ExitCode() >= 0 && exit.ExitCode() != 255 {
			l.quit = true
			return err
		}
		if !wasReady && l.attempt == 0 {
			l.queue = nil
			l.queued = 0
		} // bootstrap and auth input are never drafts.
		l.stopLoader()
		l.gone = true
		l.attempt = 1
		l.notice = "Соединение закрыто · R новый вход · Ctrl+] выход"
		l.showPanel()
		return nil
	}
	if wasReady {
		l.notice = "Ввод перед обрывом мог дойти · после подключения проверьте экран"
	}
	l.attempt++
	wait := time.Second << min(l.attempt-1, 3)
	l.retry = time.Now().Add(wait)
	l.showPanel()
	return nil
}
func (l *link) loop() error {
	sig := make(chan os.Signal, 4)
	signal.Notify(sig, syscall.SIGWINCH, syscall.SIGHUP, syscall.SIGTERM, os.Interrupt)
	defer signal.Stop(sig)
	start := time.Now()
	l.started = start
	fmt.Print("\x1b[?25l\x1b[H\x1b[2J")
	l.loading = true
	l.refresh(start)
	defer l.stopLoader()
	defer func() {
		if len(l.restore) > 0 {
			os.Stdout.Write(l.restore)
		}
	}()
	if e := l.start(); e != nil {
		return e
	}
	defer func() {
		if l.child != nil {
			l.child.stop()
		}
		l.closePanel()
		l.prediction.clear(os.Stdout)
	}()
	tick := time.NewTicker(frameInterval)
	defer tick.Stop()
	for !l.quit {
		var writer chan []byte
		var head []byte
		if l.child != nil && len(l.queue) > 0 && (l.ready || l.attempt == 0) {
			writer = l.child.write
			head = l.queue[0].data
		}
		var frames <-chan time.Time
		if l.loading || l.attempt > 0 || l.keys.Pending() || l.panelKeys.Pending() || len(l.prediction.pending) > 0 {
			frames = tick.C
		}
		select {
		case writer <- head:
			l.queued -= len(head)
			if l.queue[0].draft != "" {
				l.lastDraft = l.queue[0].draft
				l.submitted = time.Now()
			}
			l.queue[0] = inputPacket{}
			l.queue = l.queue[1:]
		case now := <-frames:
			l.refresh(now)
			if l.child == nil && !l.gone && !l.retry.IsZero() && !now.Before(l.retry) {
				l.retry = time.Time{}
				if e := l.start(); e != nil {
					l.disconnected(e)
				}
			}
		case s := <-sig:
			if s != syscall.SIGWINCH {
				return nil
			}
			if size, e := pty.GetsizeFull(os.Stdin); e == nil {
				l.ws = size
				if l.child != nil {
					pty.Setsize(l.child.file, size)
				}
				l.drawPanel()
			}
		case v := <-l.events:
			switch e := v.(type) {
			case inputEnd:
				return nil
			case localInput:
				l.input(e, false)
			case overlayEvent:
				if e.panel != l.panel {
					continue
				}
				if e.backdrop != nil {
					l.panel.backdrop = e.backdrop
					l.drawPanel()
					continue
				}
				if e.opened {
					l.drawPanel()
				} else if e.input != nil {
					l.input(e.input, true)
				} else {
					l.closePanel()
					if e.err != nil {
						fmt.Fprintf(os.Stderr, "\r\n[srv] %s\r\n", e.err)
					}
					if l.edit != nil {
						l.notice = "Черновик сохранён · Alt+Space открыть"
						l.editHidden()
					}
				}
			case childEvent:
				if e.c != l.child {
					continue
				}
				if !e.done {
					if l.bootstrap && (l.job.Persistent || l.job.Attach != "") {
						l.trailer.feed(e.data, func(b []byte) { l.markers.feed(b, l.output, l.mark) })
					} else {
						l.markers.feed(e.data, l.output, l.mark)
					}
					break
				}
				if tail := l.trailer.tail; len(tail) > 0 {
					if l.identity != "" && e.err != nil && strings.HasPrefix(string(tail), string(kittenRestore)) {
						l.restore = bytesCopy(tail)
					} else {
						l.markers.feed(tail, l.output, l.mark)
					}
					l.trailer.tail = nil
				}
				if len(l.markers.tail) > 0 {
					l.output(l.markers.tail)
					l.markers.tail = nil
				}
				l.child.cancel()
				l.child.file.Close()
				l.child = nil
				if err := l.disconnected(e.err); err != nil {
					return err
				}
			}
		}
		if l.ready && l.edit == nil && l.parser.State() == parser.GroundState {
			l.prediction.render(os.Stdout, l.prediction.desired(time.Now()))
		}
	}
	return nil
}

// Closing a native overlay explicitly cancels editing; unsent text stays local.
func (l *link) editHidden() { l.draft = l.edit; l.edit = nil }

func (j Job) Run() error {
	if _, err := j.SSH(); err != nil {
		return err
	}
	if !term.IsTerminal(os.Stdin.Fd()) || !term.IsTerminal(os.Stdout.Fd()) {
		return errors.New("srv run требует интерактивный терминал Kitty")
	}
	ws, e := pty.GetsizeFull(os.Stdin)
	if e != nil {
		return e
	}
	var secret [16]byte
	if _, e = rand.Read(secret[:]); e != nil {
		return e
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	l := &link{job: j, ctx: ctx, events: make(chan any, 48), ws: ws, nonce: hex.EncodeToString(secret[:]), stage: "SSH · соединение и аутентификация"}
	l.markers.prefix = []byte("\x1b]777;srv-" + l.nonce + ";")
	l.prediction.imageID = binary.BigEndian.Uint32(secret[:4]) | 1
	l.parser = ansi.NewParser()
	l.parser.SetDataSize(256)
	l.parser.SetHandler(ansi.Handler{HandleCsi: func(cmd ansi.Cmd, ps ansi.Params) {
		if cmd.Prefix() == '?' && (cmd.Final() == 'h' || cmd.Final() == 'l') {
			for _, p := range ps {
				if p.Param(0) == 2004 {
					l.paste = cmd.Final() == 'h'
				}
			}
		}
	}})
	saved, e := term.MakeRaw(os.Stdin.Fd())
	if e != nil {
		return e
	}
	defer term.Restore(os.Stdin.Fd(), saved)
	go func() {
		buf := make([]byte, 16384)
		for {
			n, err := os.Stdin.Read(buf)
			if n > 0 {
				select {
				case l.events <- localInput(bytesCopy(buf[:n])):
				case <-ctx.Done():
					return
				}
			}
			if err != nil {
				select {
				case l.events <- inputEnd{}:
				case <-ctx.Done():
				}
				return
			}
		}
	}()
	return l.loop()
}
