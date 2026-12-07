//go:build !windows

package web

import (
	"bufio"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

func TestSessionForwardsOSC52ClipboardToWritableClients(t *testing.T) {
	s := &session{
		info: Info{Launch: Launch{Cols: 40, Rows: 6}},
		vt:   vt.NewEmulator(40, 6),
	}
	s.registerOSC52()

	// Pre-existing clipboard write before client connects must not replay on initial attach.
	s.vt.WriteString("\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte("stale")) + "\x07")

	writable := &streamScreen{desktop: true}
	readOnly := &streamScreen{desktop: true, noClipboard: true}
	f0, seq, _ := s.screenFrame(0, true, writable)
	if f0.Clipboard != "" {
		t.Fatalf("initial snapshot replayed stale clipboard %q", f0.Clipboard)
	}
	_, _, _ = s.screenFrame(0, true, readOnly)

	// New OSC 52 from agent reaches writable clients (and writeDesktopFrame emits OSC 52),
	// never read-only viewers, and repeats cleanly when copying the same text again.
	full := "note: top\n- Relax\nStep 4."
	s.vt.WriteString("\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte(full)) + "\x07")
	f1, seq, _ := s.screenFrame(seq, false, writable)
	if f1.Clipboard != full {
		t.Fatalf("writable frame clipboard = %q, want %q", f1.Clipboard, full)
	}
	ro1, _, _ := s.screenFrame(seq, false, readOnly)
	if ro1.Clipboard != "" {
		t.Fatalf("read-only viewer received clipboard %q", ro1.Clipboard)
	}
	var wire bytes.Buffer
	if err := writeDesktopFrame(&wire, f1); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(wire.String(), clipboard.OSC52(full)) {
		t.Fatalf("writeDesktopFrame omitted OSC 52 sequence: %q", wire.String())
	}

	// Next frame with no new OSC 52 must not re-send clipboard; another copy of the same text must.
	f2, seq, _ := s.screenFrame(seq, false, writable)
	if f2.Clipboard != "" {
		t.Fatalf("frame without new OSC 52 re-sent clipboard %q", f2.Clipboard)
	}
	s.vt.WriteString("\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte(full)) + "\x07")
	f3, _, _ := s.screenFrame(seq, false, writable)
	if f3.Clipboard != full {
		t.Fatalf("repeat copy of same text was dropped: %q", f3.Clipboard)
	}
}

func TestDesktopAltScreenScrollUsesDECSTBMShift(t *testing.T) {
	const w, h = 60, 14
	s := &session{
		info: Info{Launch: Launch{Cols: w, Rows: h}},
		vt:   vt.NewEmulator(w, h),
	}
	client := &streamScreen{desktop: true}
	dst := vt.NewEmulator(w, h)
	apply := func(f frame) {
		t.Helper()
		var buf bytes.Buffer
		if err := writeDesktopFrame(&buf, f); err != nil {
			t.Fatal(err)
		}
		dst.Write(buf.Bytes())
	}
	draw := func(offset int) {
		var b strings.Builder
		b.WriteString("\x1b[?1049h\x1b[1;1H\x1b[2K\x1b[48;2;40;40;40mheader\x1b[0m")
		for r := 1; r <= 11; r++ {
			fmt.Fprintf(&b, "\x1b[%d;1H\x1b[2K\x1b[38;2;200;200;200mitem %03d body\x1b[0m", r+1, offset+r)
		}
		b.WriteString("\x1b[13;1H\x1b[2Kfooter-1\x1b[14;1H\x1b[2Kfooter-2")
		s.vt.WriteString(b.String())
	}

	draw(10)
	f0, seq, _ := s.screenFrame(0, true, client)
	apply(f0)

	// Scroll up by 3 lines inside rows 2..12: must emit DECSTBM + 3S and match s.vt exactly.
	draw(13)
	fUp, seq, _ := s.screenFrame(seq, false, client)
	if !strings.Contains(fUp.Data, "\x1b[2;12r\x1b[3S\x1b[r") {
		t.Fatalf("scroll-up frame did not use DECSTBM shift: %q", fUp.Data)
	}
	if strings.Contains(fUp.Data, "item 016") {
		t.Fatalf("scroll-up frame resent already-visible shifted row: %q", fUp.Data)
	}
	apply(fUp)
	if dst.Render() != s.vt.Render() || dst.ScrollbackLen() != 0 {
		t.Fatalf("scroll-up mismatch or scrollback=%d", dst.ScrollbackLen())
	}

	// Scroll down by 2 lines: must emit DECSTBM + 2T and match s.vt exactly.
	draw(11)
	fDown, _, _ := s.screenFrame(seq, false, client)
	if !strings.Contains(fDown.Data, "\x1b[2;12r\x1b[2T\x1b[r") {
		t.Fatalf("scroll-down frame did not use DECSTBM shift: %q", fDown.Data)
	}
	apply(fDown)
	if dst.Render() != s.vt.Render() || dst.ScrollbackLen() != 0 {
		t.Fatalf("scroll-down mismatch or scrollback=%d", dst.ScrollbackLen())
	}
}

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

func TestDesktopInitialSnapshotCapsPrimaryHistory(t *testing.T) {
	s := &session{
		info: Info{Launch: Launch{Cols: 80, Rows: 10}},
		vt:   vt.NewEmulator(80, 10),
	}
	for i := range historyLines {
		s.lines[i] = fmt.Sprintf("hist-%04d-%s", i, strings.Repeat("x", 180))
	}
	s.count = historyLines
	s.vt.WriteString("VISIBLE PROMPT")

	f, nextSeq, _ := s.screenFrame(0, true, &streamScreen{desktop: true})
	if nextSeq != historyLines {
		t.Fatalf("nextSeq = %d, want %d", nextSeq, historyLines)
	}
	if len(f.Data) > 220<<10 {
		t.Fatalf("desktop initial snapshot too large: %d bytes", len(f.Data))
	}
	if !strings.Contains(f.Data, "hist-5999-") || strings.Contains(f.Data, "hist-0000-") {
		t.Fatalf("expected recent trimmed history, got len=%d", len(f.Data))
	}
	if !strings.Contains(f.Data, "VISIBLE PROMPT") {
		t.Fatalf("missing visible screen content in snapshot")
	}
}

func TestMobileStreamDiffAndSnapshotCap(t *testing.T) {
	s := &session{
		info: Info{Launch: Launch{Cols: 80, Rows: 10}},
		vt:   vt.NewEmulator(80, 10),
	}
	for i := range historyLines {
		s.lines[i] = fmt.Sprintf("hist-%04d-%s", i, strings.Repeat("m", 180))
	}
	s.count = historyLines
	s.vt.WriteString("row1-steady\x1b[2;1Hrow2-before")

	client := &streamScreen{desktop: false}
	first, seq, _ := s.screenFrame(0, true, client)
	if !first.Snapshot {
		t.Fatalf("expected initial mobile snapshot")
	}
	if len(first.Data) > 80<<10 {
		t.Fatalf("mobile initial snapshot too large: %d bytes", len(first.Data))
	}
	if !strings.Contains(first.Data, "hist-5999-") || strings.Contains(first.Data, "hist-0000-") {
		t.Fatalf("expected trimmed recent history on mobile, got len=%d", len(first.Data))
	}

	s.vt.WriteString("\x1b[2;1Hrow2-after ")
	next, _, _ := s.screenFrame(seq, false, client)
	if next.Snapshot {
		t.Fatalf("expected incremental mobile diff frame, got full snapshot")
	}
	if strings.Contains(next.Data, "row1-steady") {
		t.Fatalf("unchanged row was resent to mobile: %q", next.Data)
	}
	if !strings.Contains(next.Data, "row2-after") {
		t.Fatalf("changed row missing from mobile diff: %q", next.Data)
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
	inputrc := filepath.Join(home, ".inputrc")
	// Bash 5.1+ / Readline 8.1+ enables DEC mode 2004 (\x1b[?2004h) on prompt init by default;
	// disable it in this test's isolated HOME so we assert that finish_shell() cleared the agent's mode.
	if err := os.WriteFile(inputrc, []byte("set enable-bracketed-paste off\n"), 0600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HOME", home)
	t.Setenv("INPUTRC", inputrc)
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
	alt, hidden, bracket, keyboard := s.vt.IsAltScreen(), s.vt.CursorHidden(), s.bracket, s.keyboard
	s.mu.Unlock()
	if alt || hidden || bracket || keyboard != 0 {
		t.Fatalf("the shell inherited the agent's terminal modes (alt=%v hidden=%v bracket=%v keyboard=%d)", alt, hidden, bracket, keyboard)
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

func TestNoFallbackShellHeaderExitsSessionAndNotifiesOnAgentExit(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	t.Setenv("SRV_PTY_CGROUP", "")

	quickAgent := filepath.Join(home, "quick-agent")
	if err := os.WriteFile(quickAgent, []byte("#!/bin/sh\nexit 0\n"), 0o700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "claude", Command: []string{quickAgent}}}})
	notified := make(chan struct{}, 4)
	h.onChange = func() {
		select {
		case notified <- struct{}{}:
		default:
		}
	}
	cfg := settings{
		Domain:  "example.test",
		Path:    "ownerpath123456",
		Key:     "owner-secret-key-123456",
		Signing: "signing-secret-at-least-32-chars!!",
	}
	s := &server{cfg: cfg, h: h, failures: map[string]attempt{}, retire: make(chan struct{})}

	req := httptest.NewRequest(http.MethodPost, "https://"+cfg.Domain+"/api/sessions", strings.NewReader(`{"host":"local","dir":"~","agent":"claude"}`))
	req.Header.Set("Authorization", "Bearer "+cfg.Key)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Srv-No-Fallback-Shell", "1")
	w := httptest.NewRecorder()
	s.handler(false).ServeHTTP(w, req)
	var sess Info
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &sess) != nil {
		t.Fatalf("POST /api/sessions = %d body=%s", w.Code, w.Body.String())
	}

	// Session must exit cleanly and be forgotten without dropping into finish_shell.
	deadline := time.Now().Add(4 * time.Second)
	for h.get(sess.ID) != nil {
		if time.Now().After(deadline) {
			t.Fatalf("expected agent exit to close session %s instead of dropping into shell", sess.ID)
		}
		time.Sleep(20 * time.Millisecond)
	}
	select {
	case <-notified:
	case <-time.After(time.Second):
		t.Fatal("expected forgetFinished to trigger onChange notification")
	}
}
