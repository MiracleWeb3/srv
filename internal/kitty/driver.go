package kitty

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/terminal"
	"strconv"
	"strings"
)

type KittyDriver struct {
	Config      config.Config
	highlighted int
}

var _ terminal.Driver = (*KittyDriver)(nil)

func (*KittyDriver) Name() string { return "Kitty IPC" }
func (*KittyDriver) Capabilities() terminal.Features {
	return terminal.Features{Tabs: true, Splits: true, Move: true, Mouse: true, Keyboard: true, Clipboard: true}
}
func (d *KittyDriver) ListTabs() ([]terminal.Tab, error) {
	data, e := RC("ls")
	if e != nil {
		return nil, e
	}
	var tree []struct{ Tabs []Tab }
	if e = json.Unmarshal([]byte(data), &tree); e != nil {
		return nil, e
	}
	var out []terminal.Tab
	for _, osw := range tree {
		for _, t := range osw.Tabs {
			if t.ID <= 0 {
				continue
			}
			tab := terminal.Tab{ID: t.ID, Title: t.Title, Active: t.Focused || t.Active}
			for _, w := range t.Windows {
				if w.ID <= 0 {
					continue
				}
				h := peer(w, d.Config)
				host := h
				if tagged, ok := d.Config.Host(w.Vars["srv_host"]); host == "" && ok {
					host = tagged.Host
				}
				tab.Panes = append(tab.Panes, terminal.Pane{ID: w.ID, Host: host, Peer: h, Dir: w.Vars["srv_dir"], Agent: w.Vars["srv_agent"], Socket: w.Vars["srv_socket"], Title: strings.Join(strings.Fields(command.Clean(w.Title)), " ")})
			}
			out = append(out, tab)
		}
	}
	return out, nil
}
func nativeAction(args ...string) error    { _, e := RC(args...); return e }
func match(id int) string                  { return "id:" + strconv.Itoa(id) }
func (*KittyDriver) FocusTab(i int) error  { return nativeAction("focus-tab", "--match", match(i)) }
func (*KittyDriver) FocusPane(i int) error { return nativeAction("focus-window", "--match", match(i)) }
func (*KittyDriver) ClosePane(i int) error { return nativeAction("close-window", "--match", match(i)) }
func (*KittyDriver) DetachToNewTab(i int) error {
	return nativeAction("detach-window", "--match", match(i), "--target-tab", "new")
}
func (*KittyDriver) MergeIntoTab(i, t int) error {
	return applyChoice(strconv.Itoa(i), Choice{Action: "move", Target: t, Position: "grid"})
}
func (d *KittyDriver) HighlightTab(t int) error {
	e := PreviewTab(d.highlighted, t)
	if e == nil {
		d.highlighted = t
	}
	return e
}
func (*KittyDriver) SendText(i int, s string) error {
	return nativeAction("send-text", "--match", match(i), "--bracketed-paste=auto", "--", s)
}
func (*KittyDriver) SetTabTitle(i int, s string) error {
	return nativeAction("set-tab-title", "--match", match(i), s)
}
func colorArgs(tab, color string) []string {
	n, e := strconv.ParseUint(strings.TrimPrefix(color, "#"), 16, 32)
	if e != nil {
		return nil
	}
	ink := "#171820"
	if 299*(n>>16)+587*((n>>8)&255)+114*(n&255) < 135000 {
		ink = "#f5f5fa"
	}
	return []string{"set-tab-color", "--match", tab, "active_bg=" + color, "active_fg=" + ink, "inactive_fg=" + color, "inactive_bg=#252532"}
}
func optional(a ...string) {
	if len(a) > 0 {
		if err := nativeAction(a...); err != nil {
			Warn(err)
		}
	}
}
func (d *KittyDriver) launch(split bool, specs []terminal.Spec) (int, error) {
	if len(specs) == 0 {
		return 0, errors.New("нет проектов")
	}
	src := os.Getenv("KITTY_WINDOW_ID")
	if !ID.MatchString(src) {
		return 0, errors.New("нет исходного KITTY_WINDOW_ID")
	}
	first := 0
	for i, s := range specs {
		a := []string{"launch", "--match", "window_id:" + src, "--title", s.Title}
		if i == 0 && !split {
			a = append(a, "--type=tab", "--tab-title", s.Title)
		} else {
			location := "split"
			switch s.Placement {
			case "vsplit", "hsplit":
				location = s.Placement
			}
			if i > 0 {
				if specs[0].Ratio > 0 {
					location = "vsplit"
					a = append(a, "--bias", strconv.Itoa(int((1-specs[0].Ratio)*100+.5)))
				} else {
					location = "last"
				}
			}
			a = append(a, "--type=window", "--location="+location)
		}
		for _, pair := range [][2]string{{"srv_host", s.Host}, {"srv_dir", s.Dir}, {"srv_agent", s.Agent}, {"srv_socket", s.Socket}, {"srv_color", s.Color}} {
			if pair[1] != "" {
				a = append(a, "--var", pair[0]+"="+pair[1])
			}
		}
		result, e := RC(append(a, s.Args...)...)
		if e != nil {
			return first, fmt.Errorf("открыто окон %d: %w", i, e)
		}
		id, e := strconv.Atoi(result)
		if e != nil || id < 1 {
			return first, fmt.Errorf("kitten @ launch: ожидается ID окна, ответ %q", result)
		}
		if i == 0 {
			first = id
			src = result
			if !split {
				tab := "window_id:" + src
				optional(colorArgs(tab, s.Color)...)
				if len(specs) > 1 {
					layout := "grid"
					if s.Ratio > 0 {
						layout = "splits"
					}
					optional("goto-layout", "--match", tab, layout)
				}
			}
		}
	}
	if len(specs) > 1 {
		optional("focus-window", "--match", match(first))
	}
	return first, nil
}
func (d *KittyDriver) LaunchTab(s ...terminal.Spec) (int, error)   { return d.launch(false, s) }
func (d *KittyDriver) LaunchSplit(s ...terminal.Spec) (int, error) { return d.launch(true, s) }
