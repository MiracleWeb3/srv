package kitty

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"srv.local/launcher/internal/command"
)

type Tab struct {
	Active, Focused bool
	ID              int
	Title, Layout   string
	Groups          []struct{ Windows []int }
	Windows         []winJSON
}

func (t Tab) Summary() string {
	var titles []string
	for _, g := range t.Groups {
		if len(g.Windows) == 0 {
			continue
		}
		for _, w := range t.Windows {
			if w.ID != g.Windows[0] {
				continue
			}
			label := w.Title
			if dir := w.Vars["srv_dir"]; dir != "" {
				label = dir
			}
			titles = append(titles, strings.Join(strings.Fields(command.Clean(label)), " "))
			break
		}
	}
	return strings.Join(titles, " · ")
}

type Screen struct {
	Source Tab
	Tabs   []Tab
}

func ScreenFor(id string) (Screen, error) {
	if !ID.MatchString(id) {
		return Screen{}, errors.New("неверный ID окна")
	}
	s, e := RC("ls")
	if e != nil {
		return Screen{}, e
	}
	var screens []struct{ Tabs []Tab }
	if e = json.Unmarshal([]byte(s), &screens); e != nil {
		return Screen{}, e
	}
	for _, screen := range screens {
		for _, t := range screen.Tabs {
			for _, w := range t.Windows {
				if strconv.Itoa(w.ID) == id {
					return Screen{t, screen.Tabs}, nil
				}
			}
		}
	}
	return Screen{}, errors.New("исходное окно уже закрыто")
}

type Choice struct {
	Action   string
	Target   int
	Position string
}

func Menu(id string) error {
	if !ID.MatchString(id) {
		return errors.New("неверный ID окна")
	}
	dir, e := os.MkdirTemp("", "srv-menu-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(dir)
	file := filepath.Join(dir, "choice")
	bin, e := os.Executable()
	if e != nil {
		return e
	}
	src := "id:" + id
	status, e := call(24*time.Hour, "launch", "--type=overlay", "--title", "Меню окна", "--source-window", src, "--match", "window_id:"+id, "--wait-for-child-to-exit", bin, "window-menu", id, file)
	if e != nil {
		return e
	}
	data, e := os.ReadFile(file)
	if os.IsNotExist(e) && status == "0" {
		return nil
	}
	if e != nil {
		return fmt.Errorf("меню завершилось (%s): %w", status, e)
	}
	var c Choice
	if e = json.Unmarshal(data, &c); e != nil {
		return e
	}
	return applyChoice(id, c)
}
func applyChoice(id string, c Choice) error {
	screen, e := ScreenFor(id)
	if e != nil {
		return e
	}
	src := "id:" + id
	tab := "window_id:" + id
	run := func(args ...string) error { _, e := RC(args...); return e }
	switch c.Action {
	case "copy":
		return run("action", "--match", src, "copy_to_clipboard")
	case "paste":
		return run("action", "--match", src, "paste_from_clipboard")
	case "interrupt":
		return run("send-key", "--match", src, "ctrl+c")
	case "clear":
		return run("action", "--match", src, "clear_terminal", "clear active")
	case "new":
		return run("launch", "--match", tab, "--type=tab")
	case "split":
		if e = run("goto-layout", "--match", tab, "splits"); e != nil {
			return e
		}
		if e = run("focus-window", "--match", src); e != nil {
			return e
		}
		return run("launch", "--match", tab, "--type=window", "--location=vsplit")
	case "swap":
		if e = run("focus-window", "--match", src); e != nil {
			return e
		}
		return run("action", "--match", src, "swap_with_window")
	case "zoom":
		return run("action", "--match", src, "toggle_layout", "stack")
	case "detach":
		if len(screen.Source.Groups) < 2 {
			return errors.New("во вкладке осталось одно окно")
		}
		return run("detach-window", "--match", src, "--target-tab", "new")
	case "move":
		dest := ""
		for _, t := range screen.Tabs {
			if t.ID == c.Target && t.ID != screen.Source.ID && len(t.Groups) > 0 && len(t.Groups[0].Windows) > 0 {
				// Kitty falls back to matching window IDs when a tab ID disappears.
				dest = fmt.Sprintf("id:%d and window_id:%d", t.ID, t.Groups[0].Windows[0])
				break
			}
		}
		if dest == "" {
			return errors.New("целевая вкладка уже недоступна")
		}
		layout := "splits"
		switch c.Position {
		case "grid":
			layout = "grid"
		case "right", "bottom":
		default:
			return errors.New("неизвестная позиция")
		}
		if e = run("goto-layout", "--match", dest, layout); e != nil {
			return e
		}
		if e = run("detach-window", "--match", src, "--target-tab", dest); e != nil {
			return e
		}
		if e = run("focus-window", "--match", src); e != nil {
			return e
		}
		if c.Position != "grid" {
			return run("action", "--match", src, "layout_action", "move_to_screen_edge", c.Position)
		}
	case "gather":
		if e = run("goto-layout", "--match", tab, "grid"); e != nil {
			return e
		}
		moved := 0
		for _, t := range screen.Tabs {
			if t.ID == screen.Source.ID {
				continue
			}
			for _, g := range t.Groups {
				if len(g.Windows) == 0 {
					continue
				}
				// Only move a group's base window. Kitty moves attached overlays with it.
				if e = run("detach-window", "--match", fmt.Sprintf("id:%d", g.Windows[0]), "--target-tab", tab); e != nil {
					return fmt.Errorf("Перенесено окон: %d · %w", moved, e)
				}
				moved++
			}
		}
		if e = run("focus-window", "--match", src); e != nil {
			return e
		}
		return run("action", "--match", src, "reset_window_sizes")
	default:
		return fmt.Errorf("неизвестное действие %q", c.Action)
	}
	return nil
}
