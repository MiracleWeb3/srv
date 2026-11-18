package diagnostic

import (
	"context"
	"fmt"
	"github.com/creack/pty"
	"os"
	"os/exec"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/kitty"
	"srv.local/launcher/internal/terminal"
	"strings"
	"time"
)

type result struct{ label, detail, mark string }

func Run() error {
	ctx, cancel := context.WithTimeout(context.Background(), 950*time.Millisecond)
	defer cancel()
	fmt.Println("Engine ·", terminal.Label())
	type check struct {
		label    string
		fn       func() (string, error)
		optional bool
	}
	checks := []check{{"Встроенный PTY · вкладки / сплиты", func() (string, error) {
		a, b, e := pty.Open()
		if e == nil {
			a.Close()
			b.Close()
		}
		return "доступен", e
	}, false},
		{"CSI-u / SGR mouse / OSC 52", func() (string, error) {
			return "реализованы движком · приём зависит от профиля терминала", nil
		}, false},
		{"Image Paste", func() (string, error) {
			names := clipboard.Sources("png")
			if len(names) == 0 {
				return "", fmt.Errorf("источник PNG не найден в текущем графическом сеансе")
			}
			return strings.Join(names, ", "), nil
		}, true},
		{"OpenSSH ControlMaster", func() (string, error) {
			cfg, e := config.Load(config.DefaultPath())
			if e != nil {
				return "", e
			}
			host := cfg.Servers[0].Host
			b, e := exec.CommandContext(ctx, "ssh", "-G", host).Output()
			if e != nil {
				return "", e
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
		}, false},
	}
	if _, e := exec.LookPath("kitty"); e == nil {
		checks = append(checks, check{"Kitty CLI", func() (string, error) { return kitty.Version(ctx) }, true},
			check{"Kitty socket / JSON", func() (string, error) {
				if os.Getenv("KITTY_LISTEN_ON") == "" {
					return "", fmt.Errorf("KITTY_LISTEN_ON не задан")
				}
				return "kitten @ ls", kitty.ProbeSocket(ctx)
			}, true})
		for _, v := range [][]string{{"detach-window", "--target-tab", "--match"}, {"set-tab-color", "--match"}, {"send-text", "--match", "--bracketed-paste"}} {
			a := v
			checks = append(checks, check{"Kitty " + a[0], func() (string, error) { return "CLI dry-run (--help)", kitty.Capability(ctx, a[0], a[1:]...) }, true})
		}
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
			r = result{checks[i].label, "таймаут 950 ms", "×"}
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
