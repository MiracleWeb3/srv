//go:build !windows

package web

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

func Session(args []string) error {
	if len(args) == 0 {
		return errors.New("srv session list | create | attach | kill | daemon")
	}
	verb := args[0]
	args = args[1:]
	if verb == "daemon" {
		if len(args) != 0 {
			return errors.New("srv session daemon")
		}
		return runSessionDaemon()
	}
	f := flag.NewFlagSet("srv session "+verb, flag.ContinueOnError)
	var l Launch
	var jsonOutput *bool
	var id string
	var desktop, createDir, preview bool
	switch verb {
	case "list":
		jsonOutput = f.Bool("json", false, "JSON")
		f.BoolVar(&preview, "preview", false, "добавить последние строки вывода")
	case "create":
		l.Host = "local"
		f.StringVar(&l.Dir, "dir", "~", "папка")
		f.StringVar(&l.Agent, "agent", "claude", "агент из реестра сервера")
		f.StringVar(&l.Name, "name", "", "имя сессии")
		f.IntVar(&l.Cols, "cols", 0, "колонки")
		f.IntVar(&l.Rows, "rows", 0, "строки")
		f.BoolVar(&desktop, "desktop", false, "использовать точные аргументы команды после --")
		f.BoolVar(&createDir, "mkdir", false, "создать рабочую папку при необходимости")
		jsonOutput = f.Bool("json", false, "JSON")
	case "attach", "kill", "shell", "restart", "share", "unshare", "rename":
		if len(args) == 0 || !sessionID.MatchString(args[0]) {
			return errors.New("требуется ID из srv session list")
		}
		id, args = args[0], args[1:]
		if verb == "attach" {
			f.IntVar(&l.Cols, "cols", 0, "колонки")
			f.IntVar(&l.Rows, "rows", 0, "строки")
		}
		if verb == "rename" {
			f.StringVar(&l.Name, "name", "", "новое имя сессии")
		}
	default:
		return fmt.Errorf("неизвестная команда session %q", verb)
	}
	if err := f.Parse(args); err != nil {
		return err
	}
	if verb == "rename" && l.Name == "" && f.NArg() > 0 {
		l.Name = strings.Join(f.Args(), " ")
	} else if f.NArg() != 0 && (verb != "create" || !desktop) {
		return errors.New("лишние аргументы srv session")
	}
	if err := ensureSessionDaemon(); err != nil {
		return err
	}
	encode := json.NewEncoder(os.Stdout)
	switch verb {
	case "list":
		rows := []Info{}
		path := "sessions"
		if preview {
			path += "?preview=1"
		}
		if err := localCall(http.MethodGet, path, nil, &rows); err != nil {
			return err
		}
		if *jsonOutput {
			return encode.Encode(rows)
		}
		for _, row := range rows {
			if row.Name != "" {
				fmt.Printf("%s  %s  %s  %s\n", row.ID, row.Name, row.Agent, row.Dir)
			} else {
				fmt.Printf("%s  %s  %s\n", row.ID, row.Agent, row.Dir)
			}
		}
		return nil
	case "create":
		var row Info
		if err := createSession(l, desktop, createDir, f.Args(), &row); err != nil {
			return err
		}
		if *jsonOutput {
			return encode.Encode(row)
		}
		fmt.Println(row.ID)
		return nil
	case "kill":
		return localCall(http.MethodPost, "sessions/"+id+"/close", nil, nil)
	case "shell", "restart":
		return localCall(http.MethodPost, "sessions/"+id+"/"+verb, struct{}{}, nil)
	case "share", "unshare":
		return localCall(http.MethodPost, "sessions/"+id+"/visibility", map[string]bool{"shared": verb == "share"}, nil)
	case "rename":
		return localCall(http.MethodPost, "sessions/"+id+"/name", map[string]string{"name": l.Name}, nil)
	default:
		return attachFramed(id, l.Cols, l.Rows, os.Stdin, os.Stdout)
	}
}

func createSession(l Launch, desktop, createDir bool, args []string, row *Info) error {
	if desktop {
		err := localCall(http.MethodPost, "desktop-session", desktopLaunch{l, args, createDir}, row)
		var response *localHTTPError
		if !errors.As(err, &response) || response.code != http.StatusNotFound {
			return err
		}
		// A still-running worker can use its original registry until it is
		// restarted. Never replace a custom command with a different one.
		a, ok := agents.Lookup(l.Agent)
		if !ok || !slices.Equal(a.Command, args) {
			return errors.New("для этой команды требуется обновить серверный менеджер сессий")
		}
		l.Agent = a.ID
	}
	// This also covers named launches through older workers.
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Join(home, ".omx", "instances"), 0700); err != nil {
		return fmt.Errorf("подготовка ~/.omx/instances: %w", err)
	}
	return localCall(http.MethodPost, "sessions", l, row)
}

func checkSessionDaemon(timeout time.Duration) error {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	return CheckLocal(ctx)
}

func ensureSessionDaemon() error {
	managedUnit := ""
	if os.Getenv("SRV_WEB_CONTROL") == "" && os.Geteuid() == 0 {
		home, _ := os.UserHomeDir()
		personal := filepath.Join(home, ".srv-personal")
		if st, err := os.Stat(personal); err == nil && st.IsDir() && st.Mode().Perm() == 0700 {
			os.Setenv("SRV_WEB_CONTROL", filepath.Join(personal, "control.sock"))
			managedUnit = "srv-personal.service"
		}
	}
	if checkSessionDaemon(300*time.Millisecond) == nil {
		return nil
	}
	if managedUnit != "" {
		ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
		defer cancel()
		if out, err := exec.CommandContext(ctx, "systemctl", "start", managedUnit).CombinedOutput(); err != nil {
			return fmt.Errorf("%s: %w: %s", managedUnit, err, strings.TrimSpace(string(out)))
		}
	} else if os.Getenv("SRV_WEB_CONTROL") != "" {
		return fmt.Errorf("сервис сессий недоступен: %s", socketPath())
	} else if err := startSessionDaemon(); err != nil {
		return err
	}
	deadline := time.Now().Add(5 * time.Second)
	for time.Now().Before(deadline) {
		if checkSessionDaemon(200*time.Millisecond) == nil {
			return nil
		}
		time.Sleep(40 * time.Millisecond)
	}
	return fmt.Errorf("демон сессий не открыл %s; см. daemon.log рядом с сокетом", socketPath())
}

func startSessionDaemon() error {
	bin, err := os.Executable()
	if err != nil {
		return err
	}
	dir := filepath.Dir(socketPath())
	if err = os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	if fi, err := os.Lstat(dir); err != nil || !fi.IsDir() || fi.Mode().Perm() != 0700 {
		return fmt.Errorf("%s требует права 0700", dir)
	}
	log, err := os.OpenFile(filepath.Join(dir, "daemon.log"), os.O_WRONLY|os.O_CREATE|os.O_APPEND|syscall.O_NOFOLLOW, 0600)
	if err != nil {
		return err
	}
	defer log.Close()
	cmd := exec.Command(bin, "session", "daemon")
	cmd.Stdout, cmd.Stderr = log, log
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	if err := cmd.Start(); err != nil {
		return err
	}
	return cmd.Process.Release()
}

func runSessionDaemon() error {
	// If web is already configured, start the same web service and PTY hub.
	if _, err := loadSettings(); err == nil {
		return Run(nil)
	} else if !os.IsNotExist(err) {
		return err
	}
	loadLoginPaths()
	c, err := config.Load(config.DefaultPath())
	if err != nil && !os.IsNotExist(err) {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	return serveZone(ctx, settings{}, newHub(c), zones{localOnly: true})
}

func attachFramed(id string, cols, rows int, in io.Reader, out io.Writer) error {
	endpoint := "sessions/" + id
	resize := func(cols, rows int) error {
		size := sessionwire.Size(cols, rows)
		return localCall(http.MethodPost, endpoint+"/resize", struct{ Cols, Rows int }{size.Cols, size.Rows}, nil)
	}
	if cols > 0 && rows > 0 {
		// Completed sessions still have a snapshot. An exited PTY may reject resize.
		_ = resize(cols, rows)
	}
	d := websocket.Dialer{NetDialContext: dialLocal, HandshakeTimeout: 4 * time.Second}
	ws, res, err := d.Dial("ws://unix/api/"+endpoint+"/stream?v=2&client=desktop", nil)
	if err != nil {
		if res != nil {
			res.Body.Close()
			return fmt.Errorf("сессия %s: %s", id, res.Status)
		}
		return err
	}
	defer ws.Close()
	ctx, cancel := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGHUP)
	defer cancel()
	go func() { <-ctx.Done(); ws.Close() }()
	// Deliver the initial snapshot even to viewers with a closed stdin.
	var first frame
	if err := ws.ReadJSON(&first); err != nil {
		return err
	}
	if err := writeDesktopFrame(out, first); err != nil || first.Exited {
		return err
	}
	go func() {
		defer cancel()
		reader := bufio.NewScanner(in)
		reader.Buffer(make([]byte, 4096), 192<<10)
		for reader.Scan() {
			var v sessionwire.Input
			if json.Unmarshal(reader.Bytes(), &v) != nil {
				return
			}
			switch v.Type {
			case "input":
				if len(v.Data) > 128<<10 || ws.WriteMessage(websocket.BinaryMessage, v.Data) != nil {
					return
				}
			case "resize":
				_ = resize(v.Cols, v.Rows)
			default:
				return
			}
		}
	}()
	for {
		var f frame
		if err = ws.ReadJSON(&f); err != nil {
			if ctx.Err() != nil {
				return nil
			}
			return err
		}
		if err = writeDesktopFrame(out, f); err != nil {
			return err
		}
		if f.Exited {
			return nil
		}
	}
}

func writeDesktopFrame(out io.Writer, f frame) error {
	data := f.Data
	var prefix strings.Builder
	if f.Snapshot && strings.HasPrefix(data, "\x1bc") {
		// Replace the previous snapshot, including history, on a resize.
		prefix.WriteString("\x1b[?1049l\x1bc\x1b[3J")
		data = data[2:]
	} else if len(f.History) > 0 {
		// Alternate-screen deltas carry newly scrolled rows separately. Append
		// them to primary history before repainting the alternate screen.
		prefix.WriteString("\x1b[?2026h\x1b[?1049l")
		data = "\x1b[?1049h" + data
	}
	if len(f.History) > 0 {
		prefix.WriteString("\x1b[?7l\x1b[H")
		for _, line := range f.History[max(0, len(f.History)-5000):] {
			prefix.WriteString("\x1b[2K")
			prefix.WriteString(line)
			prefix.WriteString("\r\n")
		}
		prefix.WriteString(strings.Repeat("\x1b[2K\r\n", max(0, f.Rows-1)))
	}
	prefix.WriteString(data)
	if f.Clipboard != "" {
		prefix.WriteString(clipboard.OSC52(f.Clipboard))
	}
	_, err := io.WriteString(out, prefix.String())
	return err
}
