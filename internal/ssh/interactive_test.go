package ssh

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// Run the actual remote shell program with a hermetic PATH and project directory.
func TestRemoteLaunchFallbacks(t *testing.T) {
	for _, tc := range []struct {
		name                   string
		auto, installed, agent bool
	}{
		{"available", true, true, true}, {"absent", true, false, true}, {"off", false, true, true}, {"missing agent", true, false, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			home := t.TempDir()
			bin := filepath.Join(home, "bin")
			if e := os.Mkdir(bin, 0700); e != nil {
				t.Fatal(e)
			}
			shim := func(name, body string) {
				t.Helper()
				if e := os.WriteFile(filepath.Join(bin, name), []byte("#!/bin/sh\n"+body+"\n"), 0700); e != nil {
					t.Fatal(e)
				}
			}
			for _, name := range []string{"id", "stat", "mkdir", "mktemp", "mv", "rm"} {
				path, e := exec.LookPath(name)
				if e != nil {
					t.Fatal(e)
				}
				if e = os.Symlink(path, filepath.Join(bin, name)); e != nil {
					t.Fatal(e)
				}
			}
			for _, name := range []string{"apt-get", "sudo", "sleep"} {
				shim(name, `echo unwanted >> "$HOME/log"; exit 1`)
			}
			shim("login", `if [ "$1" = "-l" ]; then echo "terminal:$PWD"; exit 0; fi
 [ "$1" = "-lic" ] || exit 2
 shift; exec /bin/sh -c "$@"`)
			if tc.installed {
				shim("dtach", `echo attached >> "$HOME/log"; shift 6; exec "$@"`)
			}
			if tc.agent {
				shim("editor", `echo "agent:$PWD:$1"`)
			}
			dir := "test 'project'"
			j := Job{Host: "demo", Dir: "~/" + dir, Name: "editor", Args: []string{"editor", "two words"}, Persistent: tc.auto, CreateDir: true}
			a, e := j.SSH()
			if e != nil {
				t.Fatal(e)
			}
			cmd := exec.Command("/bin/sh", "-c", a[len(a)-1])
			cmd.Env = []string{"HOME=" + home, "SHELL=" + filepath.Join(bin, "login"), "PATH=" + bin}
			out, e := cmd.CombinedOutput()
			if e != nil {
				t.Fatalf("%v: %s", e, out)
			}
			log, _ := os.ReadFile(filepath.Join(home, "log"))
			if strings.Contains(string(log), "unwanted") || strings.Contains(string(log), "attached") != (tc.auto && tc.installed) {
				t.Fatalf("calls: %q", log)
			}
			if strings.Contains(string(out), "dtach not found") {
				t.Fatalf("unexpected warning: %s", out)
			}
			want := "terminal:" + filepath.Join(home, dir)
			if tc.agent {
				want = "agent:" + filepath.Join(home, dir) + ":two words"
			}
			if !strings.Contains(string(out), want) {
				t.Fatalf("want %q, got %q", want, out)
			}
		})
	}
}
