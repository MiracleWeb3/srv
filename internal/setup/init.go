package setup

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"net"
	"net/netip"
	"os"
	"os/user"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"

	"gopkg.in/yaml.v3"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
)

var sshUser = regexp.MustCompile("^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$")
var sshHost = regexp.MustCompile("^[A-Za-z0-9_.:%-]+$")

func Init(in io.Reader, out io.Writer) error {
	path := config.DefaultPath()
	exists, err := configured(path)
	if err != nil {
		return err
	}
	if exists {
		fmt.Fprintln(out, "Настройки srv уже готовы:", path)
		return nil
	}

	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	reader := bufio.NewReader(in)
	ask := func(label, fallback string, valid func(string) bool) (string, error) {
		for {
			if fallback == "" {
				fmt.Fprintf(out, "%s: ", label)
			} else {
				fmt.Fprintf(out, "%s [%s]: ", label, fallback)
			}
			line, err := reader.ReadString('\n')
			if err != nil && (err != io.EOF || len(line) == 0) {
				return "", fmt.Errorf("настройка прервана: %w", err)
			}
			answer := strings.TrimSpace(line)
			if answer == "" {
				answer = fallback
			}
			if answer != "" && valid(answer) {
				return answer, nil
			}
			fmt.Fprintln(out, "Недопустимое значение. Попробуйте ещё раз.")
		}
	}

	fmt.Fprintln(out, "◆ srv · первый сервер")
	alias, err := ask("SSH-алиас", "work", config.Alias.MatchString)
	if err != nil {
		return err
	}
	address, err := ask("IP или имя хоста", "", func(value string) bool {
		_, _, ok := sshAddress(value)
		return ok
	})
	if err != nil {
		return err
	}
	defaultUser := ""
	if current, err := user.Current(); err == nil && sshUser.MatchString(current.Username) {
		defaultUser = current.Username
	}
	username, err := ask("SSH-пользователь", defaultUser, sshUser.MatchString)
	if err != nil {
		return err
	}
	project, err := ask("Папка проектов на сервере", "~", config.Valid)
	if err != nil {
		return err
	}

	host, port, _ := sshAddress(address)
	if err := initialize(path, home, alias, host, port, username, project); err != nil {
		return err
	}
	fmt.Fprintf(out, "Готово. Проверить доступ к серверу можно командой ssh %s\n", alias)
	return nil
}

// AddSSHHost parses target ("[user@]host[:port]") and registers alias in ~/.ssh/srv-hosts.conf.
func AddSSHHost(alias, target string) error {
	alias = strings.TrimSpace(alias)
	target = strings.TrimSpace(target)
	if !config.Alias.MatchString(alias) {
		return fmt.Errorf("некорректный SSH-алиас %q", alias)
	}
	username, address, hasUser := strings.Cut(target, "@")
	if !hasUser {
		address = target
		username = ""
		if cur, err := user.Current(); err == nil && sshUser.MatchString(cur.Username) {
			username = cur.Username
		}
	}
	username = strings.TrimSpace(username)
	address = strings.TrimSpace(address)
	if !sshUser.MatchString(username) {
		return errors.New("укажите SSH-пользователя в формате user@host[:port]")
	}
	host, port, ok := sshAddress(address)
	if !ok {
		return fmt.Errorf("некорректный адрес %q (ожидается user@host[:port])", target)
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	return writeSSHHost(home, alias, host, port, username)
}

func sshAddress(value string) (host, port string, ok bool) {
	host, port = value, "22"
	if name, number, err := net.SplitHostPort(value); err == nil {
		n, err := strconv.Atoi(number)
		if err != nil || n < 1 || n > 65535 {
			return "", "", false
		}
		host, port = name, strconv.Itoa(n)
	}
	if !sshHost.MatchString(host) || strings.HasPrefix(host, "-") {
		return "", "", false
	}
	if strings.ContainsAny(host, ":%") {
		_, err := netip.ParseAddr(host)
		return host, port, err == nil
	}
	return host, port, config.Alias.MatchString(strings.TrimSuffix(host, "."))
}

func configured(path string) (bool, error) {
	if _, err := os.Lstat(path); err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return false, nil
		}
		return false, err
	}
	_, err := config.Load(path)
	return true, err
}

func initialize(path, home, alias, host, port, username, project string) error {
	cfg := config.Config{
		Theme: "auto", Persistent: true, CopyOnSelect: true, FullAccess: true,
		Servers: []config.Server{{Host: alias, Color: "#909090", Dir: project,
			Projects: []config.Project{{Name: "Проекты", Dir: project}}, Roots: []string{project}}},
	}
	for _, agent := range agents.Defaults() {
		cfg.Presets = append(cfg.Presets, config.Preset{Agent: agent.ID, Name: agent.Name})
	}
	cfg.Presets = append(cfg.Presets, config.Preset{Name: "Shell"})
	data, err := yaml.Marshal(cfg)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		return err
	}
	return config.WithLock(path, func() error {
		if exists, err := configured(path); exists || err != nil {
			return err
		}
		if err := writeSSHHost(home, alias, host, port, username); err != nil {
			return err
		}
		return config.Atomic(path, data)
	})
}

const sshInclude = "Include ~/.ssh/srv-hosts.conf"

func writeSSHHost(home, alias, host, port, username string) error {
	dir := filepath.Join(home, ".ssh")
	controlDir := dir
	if runtime.GOOS != "windows" {
		controlDir = filepath.Join(dir, "srv-control")
	}
	if err := os.MkdirAll(controlDir, 0700); err != nil {
		return err
	}
	managed := filepath.Join(dir, "srv-hosts.conf")
	return config.WithLock(managed, func() error {
		hosts, managedTarget, err := sshFile(managed)
		if err != nil {
			return err
		}
		current, mainTarget, err := sshFile(filepath.Join(dir, "config"))
		if err != nil {
			return err
		}
		entry := fmt.Sprintf("Host %s\n    HostName %s\n    User %s\n    Port %s\n", alias, host, username, port)
		if runtime.GOOS == "windows" {
			entry += "    ServerAliveInterval 3\n    ServerAliveCountMax 3\n"
		} else {
			entry += "    IPQoS lowdelay\n    ControlMaster auto\n    ControlPersist 30m\n    ControlPath ~/.ssh/srv-control/%C\n"
		}
		// Keep retries idempotent if writing the application config failed last time.
		if !strings.HasPrefix(string(hosts), entry+"\n") {
			if definesAlias(hosts, alias) || definesAlias(current, alias) {
				return fmt.Errorf("SSH-алиас %q уже задан, выберите другое имя", alias)
			}
			if err := config.Atomic(managedTarget, append([]byte(entry+"\n"), hosts...)); err != nil {
				return err
			}
		}
		if hasGlobalInclude(current) {
			return nil
		}
		return config.Atomic(mainTarget, append([]byte(sshInclude+"\nHost *\n\n"), current...))
	})
}

func sshFile(path string) ([]byte, string, error) {
	info, err := os.Lstat(path)
	if errors.Is(err, os.ErrNotExist) {
		return nil, path, nil
	}
	if err != nil {
		return nil, path, err
	}
	if info.Mode()&os.ModeSymlink != 0 {
		path, err = filepath.EvalSymlinks(path)
		if err != nil {
			return nil, path, err
		}
		info, err = os.Stat(path)
		if err != nil {
			return nil, path, err
		}
	}
	if !info.Mode().IsRegular() {
		return nil, path, fmt.Errorf("%s: ожидается обычный файл", path)
	}
	data, err := os.ReadFile(path)
	return data, path, err
}

func sshFields(line string) []string {
	line, _, _ = strings.Cut(line, "#")
	return strings.FieldsFunc(line, func(r rune) bool {
		return r == ' ' || r == '\t' || r == '\r' || r == '='
	})
}

func definesAlias(data []byte, alias string) bool {
	for _, line := range strings.Split(string(data), "\n") {
		fields := sshFields(line)
		if len(fields) == 0 || !strings.EqualFold(fields[0], "Host") {
			continue
		}
		for _, field := range fields[1:] {
			if strings.EqualFold(strings.Trim(field, "\""), alias) {
				return true
			}
		}
	}
	return false
}

func hasGlobalInclude(data []byte) bool {
	for _, line := range strings.Split(string(data), "\n") {
		fields := sshFields(line)
		if len(fields) == 0 {
			continue
		}
		if strings.EqualFold(fields[0], "Include") && len(fields) > 1 {
			switch strings.Trim(fields[1], "\"") {
			case "~/.ssh/srv-hosts.conf", "srv-hosts.conf", "./srv-hosts.conf":
				return true
			}
		}
		return false
	}
	return false
}
