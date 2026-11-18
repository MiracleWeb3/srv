package kitty

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

var versionRE = regexp.MustCompile(`\bkitty\s+([0-9]+\.[0-9]+)(?:\.([0-9]+))?`)

func Version(ctx context.Context) (string, error) {
	b, e := exec.CommandContext(ctx, "kitty", "--version").CombinedOutput()
	if e != nil {
		return "", e
	}
	m := versionRE.FindStringSubmatch(string(b))
	if m == nil {
		return "", fmt.Errorf("kitty --version: %s", b)
	}
	return m[1], nil
}
func Warn(e error) {
	d, err := os.UserCacheDir()
	if err != nil {
		return
	}
	d = filepath.Join(d, "srv")
	if os.MkdirAll(d, 0700) != nil {
		return
	}
	f, err := os.OpenFile(filepath.Join(d, "warnings.log"), os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0600)
	if err == nil {
		defer f.Close()
		fmt.Fprintln(f, time.Now().Format(time.RFC3339), e)
	}
}

// Capability checks only inspect the published CLI grammar. They never target a user window.
func Capability(ctx context.Context, op string, flags ...string) error {
	b, e := exec.CommandContext(ctx, "kitten", "@", op, "--help").CombinedOutput()
	if e != nil {
		return fmt.Errorf("kitten @ %s --help: %w: %s", op, e, strings.TrimSpace(string(b)))
	}
	for _, f := range flags {
		if !strings.Contains(string(b), f) {
			return fmt.Errorf("kitten @ %s --help: флаг %s отсутствует", op, f)
		}
	}
	return nil
}
func ProbeSocket(ctx context.Context) error {
	s, e := Address()
	if e != nil {
		return e
	}
	b, e := exec.CommandContext(ctx, "kitten", "@", "--to", s, "ls").CombinedOutput()
	if e != nil {
		return fmt.Errorf("kitten @ ls: %w: %s", e, strings.TrimSpace(string(b)))
	}
	return ValidateList(b)
}
func ValidateList(b []byte) error {
	var tree []struct{ Tabs []Tab }
	if e := json.Unmarshal(b, &tree); e != nil {
		return fmt.Errorf("kitten @ ls: %w", e)
	}
	for _, w := range tree {
		for _, t := range w.Tabs {
			for _, p := range t.Windows {
				if t.ID > 0 && p.ID > 0 {
					return nil
				}
			}
		}
	}
	return errors.New("kitten @ ls: нет доступных id вкладок/окон")
}

type fields map[string]json.RawMessage

func (f fields) field(k string, v any) { _ = json.Unmarshal(f[k], v) }
func (f fields) id() int {
	var n int
	f.field("id", &n)
	if n == 0 {
		var s string
		f.field("id", &s)
		n, _ = strconv.Atoi(s)
	}
	return n
}
func (w *winJSON) UnmarshalJSON(b []byte) error {
	var f fields
	if json.Unmarshal(b, &f) != nil {
		return nil
	}
	w.ID = f.id()
	f.field("title", &w.Title)
	f.field("cmdline", &w.Cmdline)
	f.field("user_vars", &w.Vars)
	f.field("foreground_processes", &w.Foreground)
	return nil
}
func (t *Tab) UnmarshalJSON(b []byte) error {
	var f fields
	if json.Unmarshal(b, &f) != nil {
		return nil
	}
	t.ID = f.id()
	f.field("is_active", &t.Active)
	f.field("is_focused", &t.Focused)
	f.field("title", &t.Title)
	f.field("layout", &t.Layout)
	f.field("windows", &t.Windows)
	f.field("groups", &t.Groups)
	if len(t.Groups) == 0 {
		for _, p := range t.Windows {
			if p.ID > 0 {
				t.Groups = append(t.Groups, struct{ Windows []int }{[]int{p.ID}})
			}
		}
	}
	return nil
}

// Unmanaged native tabs can have arbitrary custom colors. Use a scoped marker
// in their title, and restore the exact cached title when the selector moves.
var marked = map[int][]string{}

func PreviewTab(old, id int) error {
	if restore, ok := marked[old]; ok {
		_, err := RC(restore...)
		if err != nil {
			Warn(err)
		}
		delete(marked, old)
	}
	if id == 0 {
		return nil
	}
	s, e := RC("ls")
	if e != nil {
		return e
	}
	var tree []struct{ Tabs []Tab }
	if e = json.Unmarshal([]byte(s), &tree); e != nil {
		return e
	}
	for _, w := range tree {
		for _, t := range w.Tabs {
			if t.ID == id {
				target := fmt.Sprintf("id:%d", id)
				if len(t.Windows) > 0 {
					if color := t.Windows[0].Vars["srv_color"]; len(color) == 7 {
						restore := colorArgs(target, color)
						if len(restore) > 0 {
							_, err := RC("set-tab-color", "--match", target, "active_bg=#f9e2af", "inactive_bg=#f9e2af", "inactive_fg=#11111b")
							if err == nil {
								marked[id] = restore
								return nil
							}
							Warn(err)
						}
					}
				}
				_, e = RC("set-tab-title", "--match", fmt.Sprintf("id:%d", id), "◆ "+t.Title)
				if e == nil {
					marked[id] = []string{"set-tab-title", "--match", target, t.Title}
				} else {
					Warn(e)
				}
				return nil
			}
		}
	}
	return nil
}
