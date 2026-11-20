//go:build !windows

package web

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

func TestDesktopAlternateScreenKeepsHistoryBetweenFrames(t *testing.T) {
	screen := vt.NewEmulator(30, 3)
	screen.SetScrollbackSize(5000)
	apply := func(f frame) {
		t.Helper()
		var b bytes.Buffer
		if err := writeDesktopFrame(&b, f); err != nil {
			t.Fatal(err)
		}
		screen.Write(b.Bytes())
	}
	history := func() string {
		var lines []string
		for _, l := range screen.Scrollback().Lines() {
			lines = append(lines, l.String())
		}
		return strings.Join(lines, ",")
	}
	snapshot := frame{Snapshot: true, Rows: 3, History: []string{"first", "second"}, Data: "\x1bc\x1b[?1049hSTART"}
	apply(snapshot)
	apply(frame{Rows: 3, History: []string{"third"}, Data: "\x1b[HNOW\x1b[?2026l"})
	if !screen.IsAltScreen() || screen.CellAt(0, 0).Content != "N" || history() != "first,second,third" {
		t.Fatalf("after live delta: screen %q, history %q", screen.String(), history())
	}
	apply(snapshot)
	if !screen.IsAltScreen() || history() != "first,second" {
		t.Fatalf("snapshot added duplicate history: %q", history())
	}
}

func TestDesktopScreenOmitsUnchangedRows(t *testing.T) {
	s := &session{
		info: Info{Launch: Launch{Cols: 30, Rows: 6}},
		vt:   vt.NewEmulator(30, 6),
	}
	client := &streamScreen{desktop: true}
	s.vt.WriteString("unchanged\x1b[2;1Hold")
	first, seq, _ := s.screenFrame(0, true, client)
	if !first.Snapshot || !strings.Contains(first.Data, "unchanged") {
		t.Fatalf("incomplete initial snapshot: %+v", first)
	}
	s.vt.WriteString("\x1b[2;1Hnew")
	next, _, _ := s.screenFrame(seq, false, client)
	if next.Snapshot || strings.Contains(next.Data, "unchanged") || !strings.Contains(next.Data, "\x1b[2;1H\x1b[2Knew") {
		t.Fatalf("unexpected desktop delta: %+v", next)
	}
	s.vt.WriteString("\x1b[?1049hfull screen")
	next, _, _ = s.screenFrame(seq, false, client)
	if !next.Snapshot || !strings.Contains(next.Data, "full screen") {
		t.Fatalf("alternate screen did not send a fresh snapshot: %+v", next)
	}
}

func TestDesktopLaunchKeepsArgumentsAndPreparesOMX(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")
	profile := `codex() {
  test -d "$HOME/.omx/instances" || return 42
  printf 'wrapper:%s:%s:%s\n' "$#" "$1" "$2" > "$HOME/args"
}`
	if err := os.WriteFile(filepath.Join(home, ".bash_profile"), []byte(profile), 0600); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{})
	l := Launch{Host: "local", Dir: "~", Agent: "Custom Codex"}
	p, err := h.startSession(l, &desktopLaunch{Launch: l, Args: []string{"codex", "one two", "three'four"}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { h.remove(p.info.ID) })
	select {
	case <-p.done:
	case <-time.After(3 * time.Second):
		t.Fatal("desktop agent exited but its session stayed open")
	}
	if len(h.list()) != 0 {
		t.Fatal("completed desktop session is still listed")
	}
	data, err := os.ReadFile(filepath.Join(home, "args"))
	if err != nil || string(data) != "wrapper:2:one two:three'four\n" {
		t.Fatalf("the original shell invocation was changed: %q, %v", data, err)
	}

	shell := Launch{Host: "local", Dir: "~", Agent: "Shell"}
	s, err := h.startSession(shell, &desktopLaunch{Launch: shell})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { h.remove(s.info.ID) })
	if err := s.write(input{"raw", "printf '%s' ok > \"$HOME/shell-check\"; exit\r"}); err != nil {
		t.Fatal(err)
	}
	select {
	case <-s.done:
	case <-time.After(3 * time.Second):
		t.Fatal("desktop login shell did not accept input")
	}
	data, err = os.ReadFile(filepath.Join(home, "shell-check"))
	if err != nil || string(data) != "ok" {
		t.Fatalf("the desktop shell did not run inside the shared hub: %q, %v", data, err)
	}
}

func waitForShell(t *testing.T, p *session) {
	t.Helper()
	deadline := time.Now().Add(4 * time.Second)
	for !p.status().Shell {
		if p.status().Exited || time.Now().After(deadline) {
			t.Fatal("agent did not return to the shell")
		}
		time.Sleep(15 * time.Millisecond)
	}
}

func TestAgentExitRestoresTerminalModes(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")
	h := newHub(config.Config{})
	launch := Launch{Host: "local", Agent: h.agents[0].ID, Dir: "~"}
	h.agents[0].Command = []string{
		"/bin/sh", "-c", `stty raw -echo; printf '\033[?1049h\033[?25l\033[?2004h\033[>31u'; exit 1`,
	}
	s, err := h.start(launch)
	if err != nil {
		t.Fatal(err)
	}
	defer h.remove(s.status().ID)
	waitForShell(t, s)
	s.mu.Lock()
	restored := !s.vt.IsAltScreen() && !s.vt.CursorHidden() && !s.bracket && s.keyboard == 0
	s.mu.Unlock()
	if !restored {
		t.Fatal("the shell inherited the agent's terminal modes")
	}
	if err := s.write(input{"raw", "printf 'ready' > shell-ready\r"}); err != nil {
		t.Fatal(err)
	}
	until := time.Now().Add(3 * time.Second)
	for time.Now().Before(until) {
		if data, err := os.ReadFile(filepath.Join(home, "shell-ready")); err == nil && string(data) == "ready" {
			return
		}
		time.Sleep(20 * time.Millisecond)
	}
	t.Fatal("shell did not accept keyboard input after agent exit")
}

func TestSessionAttachRestoresAndLeavesPTYRunning(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_WEB_CONTROL", filepath.Join(home, "ipc", "sessions.sock"))
	t.Setenv("SRV_PTY_CGROUP", "")
	if err := os.WriteFile(filepath.Join(home, ".bash_profile"), []byte("export TEST_LOGIN=srv-profile\n"), 0600); err != nil {
		t.Fatal(err)
	}
	project := filepath.Join(home, "agent project")
	script := `printf '\033[?1049h'
for ((i=1;i<=5100;i++)); do printf 'line%04d\r\n' "$i"; done
printf 'READY %s\r\n' "$TEST_LOGIN"
while IFS= read -r line; do printf 'LIVE %s %s\r\n' "$line" "$(stty size)"; done`
	hub := newHub(config.Config{Presets: []config.Preset{{Name: "test-agent", Command: []string{"/bin/bash", "-c", script}}}})
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() { done <- serveZone(ctx, settings{}, hub, zones{localOnly: true}) }()
	t.Cleanup(func() {
		cancel()
		if err := <-done; err != nil {
			t.Error(err)
		}
	})

	until := time.Now().Add(5 * time.Second)
	for checkSessionDaemon(100*time.Millisecond) != nil {
		if time.Now().After(until) {
			t.Fatal("session daemon did not start")
		}
		time.Sleep(10 * time.Millisecond)
	}
	var row Info
	if err := localCall(http.MethodPost, "sessions", Launch{Host: "local", Dir: project, Agent: "test-agent", Cols: 80, Rows: 25}, &row); err != nil {
		t.Fatal(err)
	}
	p := hub.get(row.ID)
	pid := p.cmd.Process.Pid
	for {
		p.mu.Lock()
		ready := strings.Contains(p.vt.Render(), "READY srv-profile") && p.count >= 5000
		p.mu.Unlock()
		if ready {
			break
		}
		if time.Now().After(until) {
			t.Fatal("fixture did not produce alternate-screen history")
		}
		time.Sleep(10 * time.Millisecond)
	}
	connect := func() (*io.PipeWriter, *bufio.Reader, <-chan error) {
		client, input := io.Pipe()
		console, output := io.Pipe()
		finished := make(chan error, 1)
		go func() {
			err := attachFramed(row.ID, 0, 0, client, output)
			output.CloseWithError(err)
			client.Close()
			finished <- err
		}()
		t.Cleanup(func() { input.Close(); console.Close() })
		return input, bufio.NewReader(console), finished
	}
	readTo := func(console *bufio.Reader, token string) string {
		type received struct {
			value string
			err   error
		}
		check := make(chan received, 1)
		go func() {
			var out strings.Builder
			match := 0
			for {
				b, err := console.ReadByte()
				if err != nil {
					check <- received{out.String(), err}
					return
				}
				out.WriteByte(b)
				if b == token[match] {
					match++
					if match == len(token) {
						check <- received{out.String(), nil}
						return
					}
				} else if b == token[0] {
					match = 1
				} else {
					match = 0
				}
			}
		}()
		select {
		case got := <-check:
			if got.err != nil {
				t.Fatalf("expected %q: %v", token, got.err)
			}
			return got.value
		case <-time.After(4 * time.Second):
			t.Fatalf("missing %q from PTY", token)
			return ""
		}
	}
	input, console, closed := connect()
	got := readTo(console, "READY srv-profile")
	if !strings.Contains(got, "line0101") || !strings.Contains(got, "\x1b[?1049h") {
		t.Fatal("truncated initial history or missing alternate screen")
	}
	input.Close()
	if err := <-closed; err != nil {
		t.Fatal(err)
	}

	var rows []Info
	if err := localCall(http.MethodGet, "sessions", nil, &rows); err != nil || len(rows) != 1 || rows[0].Exited || hub.get(row.ID).cmd.Process.Pid != pid {
		t.Fatalf("PTY did not survive the viewer: rows=%+v err=%v", rows, err)
	}
	input, console, closed = connect()
	readTo(console, "READY srv-profile")
	encoder := json.NewEncoder(input)
	if err := encoder.Encode(sessionwire.Size(101, 31)); err != nil {
		t.Fatal(err)
	}
	if err := encoder.Encode(sessionwire.Input{Type: "input", Data: []byte("is-alive\r")}); err != nil {
		t.Fatal(err)
	}
	readTo(console, "LIVE is-alive 31 101")
	input.Close()
	if err := <-closed; err != nil {
		t.Fatal(err)
	}
	if err := localCall(http.MethodPost, "sessions/"+row.ID+"/close", nil, nil); err != nil || hub.get(row.ID) != nil {
		t.Fatalf("kill did not remove the PTY: %v", err)
	}
}
