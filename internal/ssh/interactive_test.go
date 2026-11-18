package ssh

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// Exercise the shell program actually given to kitten ssh. Only the temporary
// bin directory is in PATH, so these tests cannot invoke a system package manager.
func TestRemoteLaunchFallbacks(t *testing.T) {
	for _, tc := range []struct {
		name, uid                                 string
		sudo, apt, failInstall, persistent, agent bool
	}{
		{"root install", "0", false, true, false, true, true},
		{"sudo install", "1000", true, true, false, true, true},
		{"apt failed, direct agent", "1000", true, true, true, true, true},
		{"no privileges, direct agent", "1000", false, true, false, true, true},
		{"no apt, missing agent", "0", false, false, false, true, false},
		{"direct missing agent", "1000", false, false, false, false, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			home := t.TempDir()
			bin := filepath.Join(home, "bin")
			dir := "project 'two words'"
			if err := os.Mkdir(bin, 0700); err != nil {
				t.Fatal(err)
			}
			if !tc.persistent {
				if err := os.Mkdir(filepath.Join(home, dir), 0700); err != nil {
					t.Fatal(err)
				}
			}
			shim := func(name, body string) {
				if err := os.WriteFile(filepath.Join(bin, name), []byte("#!/bin/sh\n"+body+"\n"), 0700); err != nil {
					t.Fatal(err)
				}
			}
			for _, name := range []string{"stat", "mkdir", "mktemp", "mv", "rm", "cat", "chmod"} {
				path, e := exec.LookPath(name)
				if e != nil {
					t.Fatal(e)
				}
				if e = os.Symlink(path, filepath.Join(bin, name)); e != nil {
					t.Fatal(e)
				}
			}
			// Return the simulated UID only for the package-manager decision.
			// private_dir later compares stat with id, so use the real UID there.
			shim("id", `if [ -e "$HOME/installed" ]; then exec /usr/bin/id "$@"; fi; echo `+tc.uid)
			shim("sleep", `echo "sleep $*" >> "$HOME/log"`)
			shim("login", `if [ "$1" = "-l" ]; then echo "terminal:$PWD"; exit 0; fi
[ "$1" = "-lic" ] || exit 2
shift; exec /bin/sh -c "$@"`)
			if tc.agent {
				shim("jcode", `echo "agent:$PWD:$1"`)
			}
			if tc.sudo {
				shim("sudo", `echo "sudo $*" >> "$HOME/log"; [ "$1" = "-n" ] || exit 1; shift; exec "$@"`)
			}
			if tc.apt {
				shim("apt-get", `echo "apt $*" >> "$HOME/log"
[ "$1" = update ] && exit 0
[ "$*" = 'install -y -qq dtach' ] || exit 2
[ ! -f "$HOME/fail" ] || exit 1
cat > "$HOME/bin/dtach" <<'DTACH'
#!/bin/sh
echo dtach >> "$HOME/log"
shift 6; exec "$@"
DTACH
chmod +x "$HOME/bin/dtach"; : > "$HOME/installed"`)
			}
			if tc.failInstall {
				if e := os.WriteFile(filepath.Join(home, "fail"), nil, 0600); e != nil {
					t.Fatal(e)
				}
			}
			job := Job{Host: "srv1", Dir: "~/" + dir, Name: "JCode", Args: []string{"jcode", "a b"}, Persistent: tc.persistent, CreateDir: tc.persistent}
			args, e := job.SSH()
			if e != nil {
				t.Fatal(e)
			}
			cmd := exec.Command("/bin/sh", "-c", args[len(args)-1])
			cmd.Env = []string{"HOME=" + home, "SHELL=" + filepath.Join(bin, "login"), "PATH=" + bin}
			out, e := cmd.CombinedOutput()
			if e != nil {
				t.Fatalf("%v: %s", e, out)
			}
			log, _ := os.ReadFile(filepath.Join(home, "log"))
			installed := tc.persistent && tc.apt && (tc.uid == "0" || tc.sudo) && !tc.failInstall
			expect := func(s, part string, want bool) {
				t.Helper()
				if strings.Contains(s, part) != want {
					t.Fatalf("contains %q should be %v: %s", part, want, s)
				}
			}
			expect(string(log), "apt update -qq", tc.persistent && tc.apt && (tc.uid == "0" || tc.sudo))
			expect(string(log), "sudo -n apt-get install", tc.sudo)
			expect(string(log), "\ndtach\n", installed)
			expect(string(log), "sleep 1", tc.persistent && !installed)
			expect(string(out), "запускаю сессию напрямую", tc.persistent && !installed)
			expect(string(out), "agent:"+filepath.Join(home, dir)+":a b", tc.agent)
			expect(string(out), "Команда jcode не найдена в PATH на srv1", !tc.agent)
			expect(string(out), "terminal:"+filepath.Join(home, dir), !tc.agent)
		})
	}
}
