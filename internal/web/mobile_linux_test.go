//go:build linux

package web

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	"srv.local/launcher/internal/config"
)

func TestCloseJobsAndMobileSnapshot(t *testing.T) {
	dir := t.TempDir()
	script := `stty raw -echo
set -m
(trap '' HUP; exec sleep 60) </dev/null >/dev/null 2>&1 &
echo $! > child
printf '\033[?1049h\033[?1000h\033[?1006h\033[?2004hMOBILE READY'
cat > captured`
	cmd := exec.Command("/bin/bash", "-c", script)
	cmd.Dir = dir
	s, err := spawn(Launch{Dir: dir, Cols: 80, Rows: 24}, cmd)
	if err != nil {
		t.Fatal(err)
	}
	defer s.terminate()
	deadline := time.Now().Add(3 * time.Second)
	for {
		f, _, _ := s.screenFrame(0, true, &mobileScreen{})
		if strings.Contains(f.Data, "MOBILE READY") {
			for _, mode := range []string{"\x1bc", "\x1b[?1049h", "\x1b[?1000h", "\x1b[?1006h", "\x1b[?2004h"} {
				if !strings.Contains(f.Data[:strings.Index(f.Data, "MOBILE READY")], mode) {
					t.Fatalf("missing replay %q", mode)
				}
			}
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("PTY startup")
		}
		time.Sleep(10 * time.Millisecond)
	}
	if e := s.resize(100, 40); e != nil {
		t.Fatal(e)
	}
	if e := s.resize(100, 40); e != nil {
		t.Fatal(e)
	}
	f, _, _ := s.screenFrame(0, true, &mobileScreen{})
	if f.Cols != 100 || f.Rows != 40 {
		t.Fatal("resize not propagated")
	}
	key := strings.Repeat("a", 32)
	for range 2 {
		if e := s.writeOnce(input{"prompt", "once"}, key); e != nil {
			t.Fatal(e)
		}
	}
	if e := s.writeOnce(input{"prompt", "different"}, key); e == nil {
		t.Fatal("conflicting replay")
	}
	b, err := os.ReadFile(filepath.Join(dir, "child"))
	if err != nil {
		t.Fatal(err)
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(b)))
	if err != nil {
		t.Fatal(err)
	}
	s.terminate()
	captured, err := os.ReadFile(filepath.Join(dir, "captured"))
	if err != nil || strings.Count(string(captured), "once") != 1 {
		t.Fatal("duplicate or missing prompt")
	}
	deadline = time.Now().Add(2 * time.Second)
	for {
		data, err := os.ReadFile(fmt.Sprintf("/proc/%d/stat", pid))
		if os.IsNotExist(err) || strings.Contains(string(data), ") Z ") {
			break
		}
		if time.Now().After(deadline) {
			syscall.Kill(pid, syscall.SIGKILL)
			t.Fatal("job outlived closed session")
		}
		time.Sleep(15 * time.Millisecond)
	}
}

func TestLocalLoginHome(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SHELL", "/bin/bash")
	if err := os.WriteFile(filepath.Join(home, ".bash_profile"), []byte("export SRV_TEST_PROFILE=from-login\n"), 0600); err != nil {
		t.Fatal(err)
	}
	c := config.Config{}
	h := newHub(c)
	h.agents[0].Command = []string{"/bin/sh", "-c", `printf '%s\n%s' "$PWD" "$SRV_TEST_PROFILE" > proof`}
	sess, err := h.start(Launch{Host: "local", Agent: h.agents[0].ID})
	if err != nil {
		t.Fatal(err)
	}
	defer h.remove(sess.status().ID)
	select {
	case <-sess.done:
	case <-time.After(4 * time.Second):
		t.Fatal("login timed out")
	}
	b, err := os.ReadFile(filepath.Join(home, "proof"))
	if err != nil || string(b) != home+"\nfrom-login" {
		t.Fatalf("wrong HOME, cwd or login profile: %v", err)
	}
}
