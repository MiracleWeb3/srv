package ssh

import (
	"context"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"strconv"
	"strings"
	"time"
)

type Meta struct {
	Address, User, Mark string
	Latency             time.Duration
	PID                 int
	Ports               map[int]bool
}

var pidPattern = regexp.MustCompile(`pid=([0-9]+)`)

func SupportsControlMaster() bool { return runtime.GOOS != "windows" }

// ClientArgs builds an OpenSSH invocation for a new connection.
func ClientArgs() []string {
	if !SupportsControlMaster() {
		return []string{"ssh.exe", "-oServerAliveInterval=3", "-oServerAliveCountMax=3"}
	}
	return []string{"ssh"}
}

func Master(host string) int {
	if !SupportsControlMaster() {
		return 0
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	b, e := exec.CommandContext(ctx, "ssh", "-O", "check", host).CombinedOutput()
	if e != nil {
		return 0
	}
	m := pidPattern.FindSubmatch(b)
	if len(m) != 2 {
		return 0
	}
	pid, _ := strconv.Atoi(string(m[1]))
	return pid
}
func Probe(h config.Server) Meta {
	m := Meta{Mark: "?", Ports: map[int]bool{}}
	s, e := command.Run(3*time.Second, nil, append(ClientArgs(), "-G", h.Host)...)
	if e != nil {
		return m
	}
	v := map[string]string{}
	for _, l := range strings.Split(s, "\n") {
		k, a, _ := strings.Cut(l, " ")
		v[k] = strings.TrimSpace(a)
	}
	m.User = v["user"]
	m.Address = net.JoinHostPort(v["hostname"], v["port"])
	m.Mark = "○"
	if (v["proxyjump"] != "" && v["proxyjump"] != "none") || (v["proxycommand"] != "" && v["proxycommand"] != "none") {
		m.Mark = "↗"
	} else {
		start := time.Now()
		c, e := net.DialTimeout("tcp", m.Address, 200*time.Millisecond)
		if e == nil {
			m.Mark = "●"
			m.Latency = time.Since(start)
			m.Address = c.RemoteAddr().String()
			c.Close()
		}
	}
	m.PID = Master(h.Host)
	if m.PID > 0 {
		m.Ports = forwarded(m.PID)
	}
	return m
}

// A listener belongs to this exact master only if its kernel socket inode
// occurs among that process's file descriptors. Other apps can use the same ports.
func forwarded(pid int) map[int]bool {
	out := map[int]bool{}
	fds, _ := filepath.Glob(fmt.Sprintf("/proc/%d/fd/*", pid))
	inodes := map[string]bool{}
	for _, fd := range fds {
		v, _ := os.Readlink(fd)
		if strings.HasPrefix(v, "socket:[") {
			inodes[strings.TrimSuffix(v[8:], "]")] = true
		}
	}
	data, _ := os.ReadFile("/proc/net/tcp")
	for _, l := range strings.Split(string(data), "\n") {
		f := strings.Fields(l)
		if len(f) < 10 || f[3] != "0A" || !inodes[f[9]] {
			continue
		}
		ip, p, _ := strings.Cut(f[1], ":")
		if ip == "0100007F" {
			n, _ := strconv.ParseInt(p, 16, 32)
			out[int(n)] = true
		}
	}
	return out
}
func Ensure(host string) error {
	if !SupportsControlMaster() {
		_, err := command.Run(9*time.Second, nil, append(ClientArgs(), "-nT", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oConnectTimeout=4", host, "true")...)
		return err
	}
	if Master(host) > 0 {
		return nil
	}
	settings, e := command.Run(3*time.Second, nil, "ssh", "-G", host)
	if e != nil {
		return e
	}
	hasPath := false
	for _, line := range strings.Split(settings, "\n") {
		if v, ok := strings.CutPrefix(line, "controlpath "); ok && v != "none" && v != "" {
			hasPath = true
			break
		}
	}
	if !hasPath {
		return fmt.Errorf("у %s нужен ControlPath, см. ssh-mux.conf", host)
	}
	// A short session lets OpenSSH arbitrate concurrent clients. A second
	// client that loses the control-socket race also exits after true.
	_, e = command.Run(9*time.Second, nil, "ssh", "-nT", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oConnectTimeout=4", "-oControlMaster=auto", "-oControlPersist=30m", host, "true")
	if e == nil && Master(host) == 0 {
		return fmt.Errorf("у %s нужен ControlPath, см. ssh-mux.conf", host)
	}
	return e
}
func Tunnel(host string, port int) error {
	if !SupportsControlMaster() {
		return fmt.Errorf("на Windows для перенаправления порта используйте отдельное подключение ssh.exe -N -L")
	}
	if e := Ensure(host); e != nil {
		return e
	}
	op := "forward"
	if forwarded(Master(host))[port] {
		op = "cancel"
	}
	spec := fmt.Sprintf("127.0.0.1:%d:127.0.0.1:%d", port, port)
	_, e := command.Run(6*time.Second, nil, "ssh", "-O", op, "-L", spec, host)
	return e
}
func Script(h, script string, argv ...string) (string, error) {
	c := append(ClientArgs(), "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oConnectTimeout=4", h, command.Line(append([]string{"bash", "-s", "--"}, argv...)...))
	return command.Run(25*time.Second, strings.NewReader(script), c...)
}

const resolve = `resolve(){ case "$1" in '~'|'') printf '%s' "$HOME";; '~/'*) printf '%s/%s' "$HOME" "${1:2}";; /*) printf '%s' "$1";; *) printf '%s/%s' "$HOME" "$1";; esac; }
`

func Exec(h, dir, line string) (string, error) {
	// Send the user's command only to the explicitly selected host and project.
	return Script(h, resolve+`cd -- "$(resolve "$1")" || exit 1
exec "$SHELL" -lc "$2" 2>&1`, dir, line)
}
