package diagnostic

import (
	"context"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
	"srv.local/launcher/internal/web"
	"strings"
	"time"
)

type result struct{ label, detail, mark string }

func Run() error {
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
	defer cancel()
	fmt.Println("Engine ·", terminal.Label())
	cfg, configErr := config.Load(config.DefaultPath())
	_, statErr := os.Lstat(config.DefaultPath())
	needsInit := os.IsNotExist(statErr)
	type check struct {
		label    string
		fn       func() (string, error)
		optional bool
	}
	sshLabel := "OpenSSH ControlMaster"
	if !ssh.SupportsControlMaster() {
		sshLabel = "OpenSSH · Windows"
	}
	checks := []check{{"Встроенный PTY · вкладки / сплиты", func() (string, error) {
		return "доступен", ptyio.Check()
	}, false},
		{"Буфер обмена", func() (string, error) {
			read, write := clipboard.Sources("read"), clipboard.Sources("write")
			if len(read) == 0 || len(write) == 0 {
				return "", fmt.Errorf("OSC 52 доступен; системный буфер не найден")
			}
			return "OSC 52 · " + strings.Join(write, ", ") + " / " + strings.Join(read, ", "), nil
		}, true},
		{"srv web", func() (string, error) { return webHealth(ctx) }, true},
		{"Реестр ИИ-агентов", func() (string, error) {
			registry := agents.Defaults()
			var installed []string
			for _, agent := range registry {
				if _, err := exec.LookPath(agent.Command[0]); err == nil {
					installed = append(installed, agent.Name)
				}
			}
			if len(installed) == 0 {
				return fmt.Sprintf("%d пресетов · команды доступны на SSH-хостах при установке", len(registry)), nil
			}
			return fmt.Sprintf("%d пресетов · локально: %s", len(registry), strings.Join(installed, ", ")), nil
		}, false},
		{sshLabel, func() (string, error) {
			client := ssh.ClientArgs()
			if _, err := exec.LookPath(client[0]); err != nil {
				return "", err
			}
			if needsInit {
				return "", fmt.Errorf("ожидает srv init")
			}
			if configErr != nil {
				return "", configErr
			}
			host := cfg.Servers[0].Host
			b, e := exec.CommandContext(ctx, client[0], append(client[1:], "-G", host)...).Output()
			if e != nil {
				return "", e
			}
			if !ssh.SupportsControlMaster() {
				return host + " · прямое подключение, ServerAliveInterval=3, ServerAliveCountMax=3", nil
			}
			text := string(b)
			if !(strings.Contains(text, "\ncontrolmaster auto") || strings.Contains(text, "\ncontrolmaster true") || strings.Contains(text, "\ncontrolmaster yes")) || !strings.Contains(text, "\ncontrolpath ") {
				return "", fmt.Errorf("%s · проверьте ControlMaster и ControlPath", host)
			}
			b, e = exec.CommandContext(ctx, "ssh", "-O", "check", host).CombinedOutput()
			if e != nil {
				return host + " · настроен, активного соединения нет", nil
			}
			return host + " · " + strings.TrimSpace(string(b)), nil
		}, needsInit},
	}
	ch := make(chan struct {
		i int
		r result
	}, len(checks))
	for i, v := range checks {
		go func(i int, v check) {
			s, e := v.fn()
			r := result{label: v.label, detail: s, mark: "✓"}
			if e != nil {
				r.detail = e.Error()
				r.mark = "×"
				if v.optional {
					r.mark = "·"
				}
			}
			ch <- struct {
				i int
				r result
			}{i, r}
		}(i, v)
	}
	out := make([]result, len(checks))
	for n := 0; n < len(checks); n++ {
		select {
		case a := <-ch:
			out[a.i] = a.r
		case <-ctx.Done():
			n = len(checks)
		}
	}
	var failed bool
	for i, r := range out {
		if r.mark == "" {
			r = result{checks[i].label, "таймаут 4 с", "×"}
			if checks[i].optional {
				r.mark = "·"
			}
		}
		fmt.Printf("[%s] %s — %s\n", r.mark, r.label, r.detail)
		failed = failed || r.mark == "×"
	}
	if failed {
		return fmt.Errorf("обнаружена проблема в основной конфигурации")
	}
	return nil
}

func webHealth(ctx context.Context) (string, error) {
	if raw := os.Getenv("SRV_WEB_URL"); raw != "" {
		endpoint, err := url.Parse(raw)
		if err != nil || endpoint.Scheme != "https" || endpoint.Host == "" || endpoint.User != nil || endpoint.RawQuery != "" || endpoint.Fragment != "" {
			return "", fmt.Errorf("SRV_WEB_URL: укажите HTTPS-адрес входа")
		}
		request, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint.String(), nil)
		if err != nil {
			return "", fmt.Errorf("недействительный адрес srv web")
		}
		client := http.Client{CheckRedirect: func(next *http.Request, _ []*http.Request) error {
			if next.URL.Scheme != "https" || next.URL.Host != endpoint.Host {
				return http.ErrUseLastResponse
			}
			return nil
		}}
		res, err := client.Do(request)
		if err != nil {
			return "", fmt.Errorf("HTTPS недоступен (%s)", endpoint.Host)
		}
		defer res.Body.Close()
		body, err := io.ReadAll(io.LimitReader(res.Body, 64<<10))
		if err != nil || res.StatusCode != http.StatusOK || !strings.Contains(string(body), "SRV · Рабочее пространство") {
			return "", fmt.Errorf("страница входа srv web недоступна (%s)", endpoint.Host)
		}
		return endpoint.Host + " · HTTPS доступен", nil
	}
	if err := web.CheckLocal(ctx); err == nil {
		return "локальный сервис доступен", nil
	}
	cfg, err := config.Load(config.DefaultPath())
	if err == nil {
		for _, host := range cfg.Servers {
			if host.WebSessions {
				client := ssh.ClientArgs()
				cmd := exec.CommandContext(ctx, client[0], append(client[1:], "-oBatchMode=yes", host.Host, "~/.local/bin/srv web ls")...)
				if err := cmd.Run(); err != nil {
					return "", fmt.Errorf("%s · srv web недоступен по SSH", host.Host)
				}
				return host.Host + " · сервис доступен по SSH", nil
			}
		}
	}
	return "", fmt.Errorf("локального сервиса нет; для проверки HTTPS задайте SRV_WEB_URL")
}
