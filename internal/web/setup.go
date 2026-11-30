//go:build !windows

package web

import (
	"bytes"
	"context"
	"debug/buildinfo"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/skip2/go-qrcode"
	"gopkg.in/yaml.v3"
	"srv.local/launcher/deploy"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
)

type settings struct {
	DomainEntry bool   `yaml:"domain_entry,omitempty"`
	Domain      string `yaml:"domain"`
	Path        string `yaml:"path"`
	Key         string `yaml:"key"`
	TeamKey     string `yaml:"team_key,omitempty"`
	Signing     string `yaml:"signing_secret"`
	Listen      string `yaml:"listen"`
}

func (c settings) address() string {
	root := "https://" + c.Domain + "/"
	if c.DomainEntry {
		return root
	}
	return root + c.Path + "/"
}
func settingsPath() string {
	if p := os.Getenv("SRV_WEB_SETTINGS"); filepath.IsAbs(p) {
		return p
	}
	return filepath.Join(filepath.Dir(config.DefaultPath()), "web.yaml")
}
func socketPath() string {
	if p := os.Getenv("SRV_WEB_CONTROL"); filepath.IsAbs(p) {
		return p
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, ".srv-web", "sessions.sock")
}

var domainPattern = regexp.MustCompile(`^(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$`)

func validDomain(domain string) bool {
	host := domain
	if strings.Contains(domain, ":") {
		var port string
		var e error
		host, port, e = net.SplitHostPort(domain)
		n, pe := strconv.Atoi(port)
		if e != nil || pe != nil || n < 1 || n > 65535 {
			return false
		}
	}
	return domainPattern.MatchString(host) && len(host) <= 253
}
func (c settings) validate() error {
	if !validDomain(c.Domain) {
		return errors.New("invalid domain name")
	}
	if !regexp.MustCompile(`^[a-z0-9]{12,96}$`).MatchString(c.Path) || len(c.Key) < 16 || len(c.Key) > 1024 || !config.Valid(c.Key) || len(c.Signing) < 32 {
		return errors.New("check web.yaml secrets (key must be at least 16 characters)")
	}
	if c.TeamKey != "" && (len(c.TeamKey) < 16 || c.TeamKey == c.Key || !config.Valid(c.TeamKey)) {
		return errors.New("a separate team_key of at least 16 characters is required")
	}
	return loopback(c.Listen)
}
func loadSettings() (settings, error) {
	var c settings
	p := settingsPath()
	st, e := os.Lstat(p)
	if e != nil {
		return c, e
	}
	if !st.Mode().IsRegular() || st.Mode().Perm()&0077 != 0 {
		return c, fmt.Errorf("%s must be a regular file with 0600 permissions", p)
	}
	b, e := os.ReadFile(p)
	if e != nil {
		return c, e
	}
	d := yaml.NewDecoder(bytes.NewReader(b))
	d.KnownFields(true)
	if e = d.Decode(&c); e != nil {
		return c, e
	}
	return c, c.validate()
}
func externalDomain() (string, error) {
	// Prefer an assigned public address; NAT hosts can use the IPv4-only endpoint.
	addrs, _ := net.InterfaceAddrs()
	for _, a := range addrs {
		ip, _, _ := net.ParseCIDR(a.String())
		if ip.To4() != nil && ip.IsGlobalUnicast() && !ip.IsPrivate() {
			return "srv." + ip.String() + ".sslip.io", nil
		}
	}
	client := http.Client{Timeout: 4 * time.Second}
	r, e := client.Get("https://api4.ipify.org")
	if e == nil {
		defer r.Body.Close()
		b, _ := io.ReadAll(io.LimitReader(r.Body, 64))
		if ip := net.ParseIP(strings.TrimSpace(string(b))); r.StatusCode == 200 && ip.To4() != nil {
			return "srv." + ip.String() + ".sslip.io", nil
		}
	}
	return "", errors.New("failed to detect IPv4, specify --domain")
}
func directRun(name string, args ...string) error {
	c := exec.Command(name, args...)
	c.Stdout = os.Stdout
	c.Stderr = os.Stderr
	c.Stdin = os.Stdin
	return c.Run()
}
func block(domain, listen string) string {
	return fmt.Sprintf("%s {\n    reverse_proxy %s\n}\n", domain, listen)
}
func setup(args []string) error {
	f := flag.NewFlagSet("srv web setup", flag.ContinueOnError)
	teamAccess := f.Bool("team-access", false, "create separate owner and team keys")
	entry := f.Bool("domain-entry", false, "serve workspace at the root URL")
	domain := f.String("domain", "", "site domain")
	key := f.String("key", "", "key (at least 16 characters)")
	listen := f.String("listen", "", "loopback address")
	apply := f.Bool("apply-caddy", false, "validate, add site, and reload Caddy")
	only := f.Bool("config-only", false, "config and QR only")
	if e := f.Parse(args); e != nil {
		return e
	}
	if f.NArg() != 0 {
		return errors.New("unexpected arguments")
	}
	if *apply && *only {
		return errors.New("--config-only and --apply-caddy are mutually exclusive")
	}
	if runtime.GOOS != "linux" && !*only {
		return errors.New("service requires Linux/systemd")
	}
	if os.Geteuid() == 0 && !*only {
		return errors.New("run setup from the project owner account with user systemd")
	}
	if e := os.MkdirAll(filepath.Dir(settingsPath()), 0700); e != nil {
		return e
	}
	lock, e := os.OpenFile(settingsPath()+".lock", os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lock.Close()
	if e = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX); e != nil {
		return e
	}
	c, e := loadSettings()
	if os.IsNotExist(e) {
		c = settings{Path: secret(16), Key: secret(32), Signing: secret(32), Listen: "127.0.0.1:8787"}
	} else if e != nil {
		return e
	}
	if *teamAccess && c.TeamKey == "" {
		c.TeamKey = secret(12)
		c.Key = secret(12)
		c.Signing = secret(32)
	}
	if *entry {
		c.DomainEntry = true
	}
	if *domain != "" {
		c.Domain = *domain
	}
	if c.Domain == "" {
		c.Domain, e = externalDomain()
		if e != nil {
			return e
		}
	}
	if *key != "" && *key != c.Key {
		c.Key = *key
		c.Signing = secret(32)
	}
	if *listen != "" {
		c.Listen = *listen
	}
	if e = c.validate(); e != nil {
		return e
	}
	b, e := yaml.Marshal(c)
	if e != nil {
		return e
	}
	if e = os.MkdirAll(filepath.Dir(settingsPath()), 0700); e != nil {
		return e
	}
	if e = config.Atomic(settingsPath(), b); e != nil {
		return e
	}
	bin, e := os.Executable()
	if e != nil {
		return e
	}
	if !*only {
		unitPath := filepath.Join(filepath.Dir(filepath.Dir(config.DefaultPath())), "systemd", "user", "srv-web.service")
		// DefaultPath ends in srv/config.yaml. Unit files live under the XDG config root.
		escaped := strings.NewReplacer("%", "%%", "$", "$$", "\\", "\\\\", "\"", "\\\"").Replace(bin)
		unit := "[Unit]\nDescription=SRV mobile workspace\nAfter=network.target\n\n[Service]\nUser=%u\nWorkingDirectory=%h\nExecStart=\"" + escaped + "\" web\nRestart=always\nRestartSec=3\nUMask=0077\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n"
		if e = os.MkdirAll(filepath.Dir(unitPath), 0700); e != nil {
			return e
		}
		if e = config.Atomic(unitPath, []byte(unit)); e != nil {
			return e
		}
		if e = directRun("loginctl", "enable-linger", strconv.Itoa(os.Getuid())); e != nil {
			return fmt.Errorf("enable-linger (autostart without login): %w", e)
		}
		if e = directRun("systemctl", "--user", "daemon-reload"); e != nil {
			return e
		}
		if e = directRun("systemctl", "--user", "enable", "--now", "srv-web.service"); e != nil {
			return e
		}
	}
	if !*only {
		deadline := time.Now().Add(4 * time.Second)
		for {
			e = localCall("POST", "reload", nil, nil)
			if e == nil {
				break
			}
			if time.Now().After(deadline) {
				return fmt.Errorf("srv-web.service: %w", e)
			}
			time.Sleep(100 * time.Millisecond)
		}
	}
	if *apply {
		if e = directRun("sudo", "--", bin, "web", "apply-proxy", c.Domain, c.Listen); e != nil {
			return e
		}
	}
	fmt.Println(block(c.Domain, c.Listen))
	return printAccessQR(c)
}
func printAccessQR(c settings) error {
	link := c.address() + "?key=" + url.QueryEscape(c.Key)
	qr, err := qrcode.New(link, qrcode.Medium)
	if err != nil {
		return err
	}
	fmt.Printf("%s\n%s", link, qr.ToSmallString(false))
	return nil
}
func applyProxy(domain, listen string) error {
	if !validDomain(domain) {
		return errors.New("invalid domain")
	}
	if e := loopback(listen); e != nil {
		return e
	}
	return applyProxyFile("/etc/caddy/Caddyfile", domain, listen)
}
func applyProxyFile(name, domain, listen string) error {
	lock, e := os.OpenFile(name+".srv.lock", os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lock.Close()
	if e = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX); e != nil {
		return e
	}
	st, e := os.Lstat(name)
	if e != nil {
		return e
	}
	if !st.Mode().IsRegular() {
		return errors.New("Caddyfile must be a regular file")
	}
	before, e := os.ReadFile(name)
	if e != nil {
		return e
	}
	snippet := block(domain, listen)
	if strings.Contains("\n"+string(before), "\n"+snippet) {
		return nil
	}
	if strings.Contains(string(before), domain) {
		return errors.New("domain already appears in Caddyfile; check the existing block")
	}
	tmp, e := os.CreateTemp(filepath.Dir(name), ".srv-caddy-*")
	if e != nil {
		return e
	}
	defer os.Remove(tmp.Name())
	if _, e = tmp.Write(append(append([]byte{}, before...), []byte("\n"+snippet)...)); e != nil {
		tmp.Close()
		return e
	}
	if stat, ok := st.Sys().(*syscall.Stat_t); ok {
		e = tmp.Chown(int(stat.Uid), int(stat.Gid))
	}
	if e == nil {
		e = tmp.Chmod(st.Mode().Perm())
	}
	ce := tmp.Close()
	if e != nil {
		return e
	}
	if ce != nil {
		return ce
	}
	if e = directRun("caddy", "validate", "--config", tmp.Name(), "--adapter", "caddyfile"); e != nil {
		return e
	}
	backup := name + ".srv-" + time.Now().UTC().Format("20060102T150405.000000000Z") + ".bak"
	if e = os.Link(name, backup); e != nil {
		return e
	}
	if e = os.Rename(tmp.Name(), name); e != nil {
		return e
	}
	if e = directRun("caddy", "reload", "--config", name, "--adapter", "caddyfile"); e != nil {
		if re := os.Rename(backup, name); re != nil {
			return fmt.Errorf("reload: %v; restore %s: %w", e, backup, re)
		}
		return e
	}
	fmt.Println("Backup saved to", backup)
	return nil
}
func Deploy(args []string) error {
	if len(args) < 1 || !config.Alias.MatchString(args[0]) {
		return errors.New("srv deploy-web SSH_ALIAS [--domain name] [--apply-caddy]")
	}
	host := args[0]
	f := flag.NewFlagSet("srv deploy-web", flag.ContinueOnError)
	binary := f.String("binary", "", "prebuilt binary for Linux server")
	entry := f.Bool("domain-entry", false, "serve workspace at the root URL")
	domain := f.String("domain", "", "site domain")
	listen := f.String("listen", "", "local address")
	apply := f.Bool("apply-caddy", false, "update Caddy")
	only := f.Bool("config-only", false, "prepare files without starting service")
	if e := f.Parse(args[1:]); e != nil {
		return e
	}
	if f.NArg() != 0 {
		return errors.New("unexpected arguments")
	}
	if *domain != "" && !validDomain(*domain) {
		return errors.New("invalid domain")
	}
	if *listen != "" {
		if e := loopback(*listen); e != nil {
			return e
		}
	}
	if *only && *apply {
		return errors.New("--config-only and --apply-caddy are mutually exclusive")
	}
	var options []string
	if *entry {
		options = append(options, "--domain-entry")
	}
	if *domain != "" {
		options = append(options, "--domain", *domain)
	}
	if *listen != "" {
		options = append(options, "--listen", *listen)
	}
	if *apply {
		options = append(options, "--apply-caddy")
	}
	if *only {
		options = append(options, "--config-only")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	probe := "uname -sm"
	if !*only {
		probe = `test "$(id -u)" = 0 && command -v systemctl >/dev/null && uname -sm`
	}
	out, e := exec.CommandContext(ctx, "ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, probe).Output()
	if e != nil {
		return fmt.Errorf("check SSH, user account, and systemd: %w", e)
	}
	arch := map[string]string{"Linux x86_64": "amd64", "Linux aarch64": "arm64"}[strings.TrimSpace(string(out))]
	bin := *binary
	if bin == "" {
		bin, e = os.Executable()
		if e != nil {
			return e
		}
	}
	info, e := buildinfo.ReadFile(bin)
	if e != nil {
		return e
	}
	target := map[string]string{}
	for _, v := range info.Settings {
		target[v.Key] = v.Value
	}
	if info.Path != "srv.local/launcher/cmd/srv" || arch == "" || target["GOOS"] != "linux" || target["GOARCH"] != arch {
		return fmt.Errorf("specify --binary with an srv build for Linux/%s", arch)
	}
	file, e := os.Open(bin)
	if e != nil {
		return e
	}
	defer file.Close()
	install := `set -eu; umask 077; mkdir -p "$HOME/.local/bin"; dst=$(mktemp "$HOME/.local/bin/.srv.XXXXXXXX"); trap 'rm -f -- "$dst"' EXIT; cat > "$dst"; chmod 755 "$dst"; mv -- "$dst" "$HOME/.local/bin/srv"`
	c := exec.Command("ssh", "-oBatchMode=yes", host, install)
	c.Stdin = file
	c.Stderr = os.Stderr
	if e = c.Run(); e != nil {
		return e
	}
	if e = directRun("ssh", "-t", host, `exec "$HOME/.local/bin/srv" web setup `+command.Line(options...)); e != nil {
		return e
	}
	if !*only {
		return config.EnableWebSessions(config.DefaultPath(), host)
	}
	return nil
}

func parseNodeJoinLine(output string) (string, bool) {
	for _, line := range strings.Split(output, "\n") {
		line = strings.TrimSpace(line)
		if val, ok := strings.CutPrefix(line, "SRV_NODE_JOIN="); ok && strings.HasPrefix(val, "https://") {
			return val, true
		}
	}
	return "", false
}

// DeployNode uploads the Linux srv binary and bootstraps multi-worker isolation
// (srv-personal + --admin-socket, srv-worker@.service, srv-public, nftables, Caddy)
// on a root-accessible Linux host via embedded deploy/srv-node.sh.
func DeployNode(args []string) error {
	if len(args) < 1 || !config.Alias.MatchString(args[0]) {
		return errors.New("srv deploy-node SSH_ALIAS [--domain name] [--binary path] [--alias name]")
	}
	host := args[0]
	f := flag.NewFlagSet("srv deploy-node", flag.ContinueOnError)
	binary := f.String("binary", "", "prebuilt binary for Linux server")
	domain := f.String("domain", "", "site domain")
	alias := f.String("alias", "", "local node alias in config.yaml")
	if e := f.Parse(args[1:]); e != nil {
		return e
	}
	if f.NArg() != 0 {
		return errors.New("unexpected arguments")
	}
	if *domain != "" && !validDomain(*domain) {
		return errors.New("invalid domain")
	}
	localAlias := host
	if *alias != "" {
		if !config.Alias.MatchString(*alias) {
			return errors.New("invalid --alias")
		}
		localAlias = *alias
	}

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	probe := `test "$(id -u)" = 0 && command -v systemctl >/dev/null && uname -sm`
	out, e := exec.CommandContext(ctx, "ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, probe).Output()
	if e != nil {
		return fmt.Errorf("check root SSH and systemd on %s: %w", host, e)
	}
	arch := map[string]string{"Linux x86_64": "amd64", "Linux aarch64": "arm64"}[strings.TrimSpace(string(out))]
	bin := *binary
	if bin == "" {
		bin, e = os.Executable()
		if e != nil {
			return e
		}
	}
	info, e := buildinfo.ReadFile(bin)
	if e != nil {
		return e
	}
	target := map[string]string{}
	for _, v := range info.Settings {
		target[v.Key] = v.Value
	}
	if info.Path != "srv.local/launcher/cmd/srv" || arch == "" || target["GOOS"] != "linux" || target["GOARCH"] != arch {
		return fmt.Errorf("specify --binary with an srv build for Linux/%s", arch)
	}

	file, e := os.Open(bin)
	if e != nil {
		return e
	}
	defer file.Close()
	installBin := `set -eu; umask 077; install -d -m 0755 /usr/local/lib/srv-web; dst=$(mktemp /usr/local/lib/srv-web/.srv.XXXXXXXX); trap 'rm -f -- "$dst"' EXIT; cat > "$dst"; chmod 755 "$dst"; mv -- "$dst" /usr/local/lib/srv-web/srv`
	upload := exec.Command("ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, installBin)
	upload.Stdin = file
	upload.Stderr = os.Stderr
	if e = upload.Run(); e != nil {
		return fmt.Errorf("uploading binary to %s: %w", host, e)
	}

	remoteCmd := "sh -s --"
	if *domain != "" {
		remoteCmd += " " + command.Quote(*domain)
	}
	var stdoutBuf bytes.Buffer
	bootstrap := exec.Command("ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, remoteCmd)
	bootstrap.Stdin = strings.NewReader(deploy.NodeScript)
	bootstrap.Stdout = io.MultiWriter(os.Stdout, &stdoutBuf)
	bootstrap.Stderr = os.Stderr
	if e = bootstrap.Run(); e != nil {
		return fmt.Errorf("configuring node %s: %w", host, e)
	}

	if joinURL, ok := parseNodeJoinLine(stdoutBuf.String()); ok {
		if self, err := os.Executable(); err == nil {
			reg := exec.Command(self, "join", joinURL, "--alias", localAlias)
			reg.Stdout = os.Stdout
			reg.Stderr = os.Stderr
			if err := reg.Run(); err == nil {
				return nil
			}
		}
		fmt.Fprintf(os.Stderr, "Node ready. To connect from desktop run:\n  srv join '%s' --alias %s\n", joinURL, localAlias)
	}
	return config.EnableWebSessions(config.DefaultPath(), localAlias)
}
