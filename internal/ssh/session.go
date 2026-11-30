package ssh

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"os/exec"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

var managedID = regexp.MustCompile(`^[a-f0-9]{32}$`)

func sessionArgs(host string, args ...string) []string {
	client := append(ClientArgs(), "-T", "-oBatchMode=yes", "-oConnectTimeout=4", "-oClearAllForwardings=yes", "--", host)
	remote := `if command -v srv >/dev/null 2>&1; then srv_bin=$(command -v srv); elif [ -x "$HOME/.local/bin/srv" ]; then srv_bin="$HOME/.local/bin/srv"; elif [ -x /usr/local/lib/srv-web/srv ]; then srv_bin=/usr/local/lib/srv-web/srv; else printf 'srv: серверный бинарник не найден\n' >&2; exit 127; fi; exec "$srv_bin" session `
	return append(client, remote+command.Line(args...))
}

func SessionCommand(host string, args ...string) []string { return sessionArgs(host, args...) }

func sessionCall(timeout time.Duration, host string, result any, args ...string) error {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	argv := sessionArgs(host, args...)
	cmd := exec.CommandContext(ctx, argv[0], argv[1:]...)
	data, err := cmd.Output()
	if err != nil {
		detail := ""
		if exit, ok := err.(*exec.ExitError); ok {
			detail = strings.TrimSpace(command.Clean(string(exit.Stderr)))
		}
		if ctx.Err() != nil {
			return fmt.Errorf("%s: srv session %s: %w", host, args[0], ctx.Err())
		}
		if detail != "" {
			return fmt.Errorf("%s: %s", host, detail)
		}
		return fmt.Errorf("%s: srv session %s: %w", host, args[0], err)
	}
	if result != nil {
		if err := json.Unmarshal(data, result); err != nil {
			return fmt.Errorf("%s: ответ srv session %s: %w", host, args[0], err)
		}
	}
	return nil
}

func ListSessions(host string) ([]sessionwire.Info, error) {
	var rows []sessionwire.Info
	err := sessionCall(8*time.Second, host, &rows, "list", "--json")
	return rows, err
}
func PreviewSessions(host string) ([]sessionwire.Info, error) {
	var rows []sessionwire.Info
	err := sessionCall(8*time.Second, host, &rows, "list", "--json", "--preview")
	if err != nil && strings.Contains(err.Error(), "flag provided but not defined") {
		return ListSessions(host)
	}
	return rows, err
}
func ChangeSession(host, id, op string) error {
	if !managedID.MatchString(id) {
		return fmt.Errorf("неверный ID сессии")
	}
	return sessionCall(12*time.Second, host, nil, op, id)
}

func RenameSession(host, id, name string) error {
	if !managedID.MatchString(id) {
		return fmt.Errorf("неверный ID сессии")
	}
	err := sessionCall(12*time.Second, host, nil, "rename", id, "--name", name)
	if err != nil && (strings.Contains(err.Error(), "неизвестная команда") || strings.Contains(err.Error(), "404")) {
		return fmt.Errorf("%s: для переименования сессий обновите srv на сервере", host)
	}
	return err
}

func (j Job) createSessionOptions(size ptyio.Size) []string {
	args := []string{"create", "--dir", j.Dir, "--agent", j.Name, "--json", "--desktop"}
	if strings.TrimSpace(j.SessionName) != "" {
		args = append(args, "--name", strings.TrimSpace(j.SessionName))
	}
	if j.CreateDir {
		args = append(args, "--mkdir")
	}
	if size.Cols > 0 && size.Rows > 0 {
		size := sessionwire.Size(size.Cols, size.Rows)
		args = append(args, "--cols", strconv.Itoa(size.Cols), "--rows", strconv.Itoa(size.Rows))
	}
	if len(j.Args) != 0 {
		args = append(append(args, "--"), j.Args...)
	}
	return args
}

func (j Job) SessionPreview() []string {
	return SessionCommand(j.Host, j.createSessionOptions(ptyio.Size{})...)
}

func (j Job) CreateSession(size ptyio.Size) (sessionwire.Info, error) {
	var row sessionwire.Info
	err := sessionCall(18*time.Second, j.Host, &row, j.createSessionOptions(size)...)
	if err == nil && !managedID.MatchString(row.ID) {
		err = fmt.Errorf("%s: сервер вернул неверный ID сессии", j.Host)
	}
	return row, err
}

func KillSession(host, id string) error {
	if !managedID.MatchString(id) {
		return fmt.Errorf("неверный ID сессии")
	}
	return sessionCall(18*time.Second, host, nil, "kill", id)
}

// Attachment owns one SSH process and no server process. Unlike a local PTY,
// this transport sends all resizes over the same stdio stream as keyboard input.
type Attachment struct {
	stdout   *os.File
	cmd      *exec.Cmd
	stdin    io.WriteCloser
	input    chan sessionwire.Input
	sizes    chan sessionwire.Input
	done     chan struct{}
	stop     sync.Once
	resizeMu sync.Mutex
	stderr   bytes.Buffer
}

func AttachSession(host, id string, initial ptyio.Size) (*Attachment, error) {
	if !managedID.MatchString(id) {
		return nil, fmt.Errorf("неверный ID сессии")
	}
	size := sessionwire.Size(initial.Cols, initial.Rows)
	argv := sessionArgs(host, "attach", id, "--cols", strconv.Itoa(size.Cols), "--rows", strconv.Itoa(size.Rows))
	cmd := exec.Command(argv[0], argv[1:]...)
	a := &Attachment{cmd: cmd, input: make(chan sessionwire.Input, 64), sizes: make(chan sessionwire.Input, 1), done: make(chan struct{})}
	cmd.Stderr = &a.stderr
	cmd.WaitDelay = 250 * time.Millisecond
	var err error
	if a.stdin, err = cmd.StdinPipe(); err != nil {
		return nil, err
	}
	// Own the pipe explicitly so the process can be reaped while the mux
	// drains its final output, even if another process inherited the writer.
	stdout, writer, err := os.Pipe()
	if err != nil {
		a.stdin.Close()
		return nil, err
	}
	a.stdout, cmd.Stdout = stdout, writer
	defer writer.Close()
	if err = cmd.Start(); err != nil {
		a.stdin.Close()
		stdout.Close()
		return nil, err
	}
	go a.send()
	return a, nil
}

func (a *Attachment) send() {
	defer a.stdin.Close()
	encode := json.NewEncoder(a.stdin)
	for {
		var packet sessionwire.Input
		select {
		case <-a.done:
			return
		case packet = <-a.sizes:
		case packet = <-a.input:
		}
		if encode.Encode(packet) != nil {
			return
		}
	}
}

func (a *Attachment) Write(data []byte) (int, error) {
	const chunk = 24 << 10
	total := 0
	for len(data) > 0 {
		n := min(len(data), chunk)
		packet := sessionwire.Input{Type: "input", Data: bytes.Clone(data[:n])}
		select {
		case <-a.done:
			return total, io.ErrClosedPipe
		case a.input <- packet:
		}
		data = data[n:]
		total += n
	}
	return total, nil
}

func (a *Attachment) Resize(size ptyio.Size) error {
	a.resizeMu.Lock()
	defer a.resizeMu.Unlock()
	select {
	case <-a.sizes:
	default:
	}
	select {
	case <-a.done:
		return io.ErrClosedPipe
	case a.sizes <- sessionwire.Size(size.Cols, size.Rows):
		return nil
	}
}

func (a *Attachment) PID() int { return a.cmd.Process.Pid }

func (a *Attachment) Read(b []byte) (int, error) { return a.stdout.Read(b) }

func (a *Attachment) Close() error {
	a.stop.Do(func() { close(a.done) })
	_ = a.cmd.Process.Kill()
	_ = a.stdout.Close()
	return nil
}

func (a *Attachment) Wait() error {
	err := a.cmd.Wait()
	a.stop.Do(func() { close(a.done) })
	if err != nil {
		if detail := strings.TrimSpace(command.Clean(a.stderr.String())); detail != "" {
			return fmt.Errorf("%s", detail)
		}
	}
	return err
}
