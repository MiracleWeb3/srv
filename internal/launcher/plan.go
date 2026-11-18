package launcher

import (
	"crypto/rand"
	"encoding/hex"
	"srv.local/launcher/internal/kitty"

	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"

	"strings"
	"time"
)

type Window struct {
	ID, Tab                         int
	Host, Dir, Agent, Title, Socket string
	Peer                            string
}

func Token() string {
	var b [4]byte
	if _, e := rand.Read(b[:]); e != nil {
		panic(e)
	}
	return time.Now().Format("1504") + "-" + hex.EncodeToString(b[:])
}

var unsafeSlug = regexp.MustCompile(`[^A-Za-z0-9_-]+`)

func slug(s string) string {
	s = strings.Trim(unsafeSlug.ReplaceAllString(s, "-"), "-")
	if s == "" {
		s = "repo"
	}
	return s[:min(36, len(s))]
}

var Layouts = []string{"Single", "Current", "Split 65/35"}

type Plan struct {
	WebID                                string
	Extra                                []Plan
	Host                                 config.Server
	Job                                  ssh.Job
	Repo, Branch, Layout, Bin, Placement string
}

func NewPlan(h config.Server, project config.Project, p config.Preset, layout, token string, persist, tree bool) Plan {
	dir := project.Dir
	repo := dir
	branch := ""
	if tree {
		branch = "wt-" + slug(p.Name) + "-" + token
		repoName := filepath.Base(repo)
		if repoName == "~" || repoName == "." || repoName == "/" {
			repoName = project.Name
		}
		dir = "/tmp/wt-" + slug(repoName) + "-" + token
	}
	bin, _ := os.Executable()
	placement := "tab"
	if layout == "Current" {
		placement = "split"
	}
	return Plan{
		Host: h, Repo: repo, Branch: branch, Layout: layout, Bin: bin, Placement: placement,
		Job: ssh.Job{Host: h.Host, Name: p.Name, Dir: dir, Persistent: persist, CreateDir: !tree && (len(p.Command) > 0 || h.IsPinned(repo)), Args: p.Command},
	}
}
func (p Plan) shell() ssh.Job {
	return ssh.Job{Host: p.Host.Host, Dir: p.Job.Dir, Name: "Shell", Persistent: p.Job.Persistent, CreateDir: p.Job.CreateDir}
}

var TerminalItems = []string{"Копировать выделенное", "Вставить", "Прервать · Ctrl+C", "Очистить экран", "Новая вкладка", "Разделить окно"}

func Notify(msg string) error {
	if terminal.Socket() != "" {
		_, e := terminal.Call(terminal.Request{Op: "notify", Text: msg})
		return e
	}
	f, e := os.OpenFile("/dev/tty", os.O_WRONLY, 0)
	if e != nil {
		return e
	}
	defer f.Close()
	_, e = fmt.Fprintf(f, "\x1b]99;f=c3J2;%s\x1b\\", strings.Join(strings.Fields(command.Clean(msg)), " "))
	return e
}
func Copy(s string) error {
	if terminal.Socket() != "" {
		_, e := terminal.Call(terminal.Request{Op: "copy", Text: s})
		return e
	}
	fmt.Print(clipboard.OSC52(s))
	_ = clipboard.Copy(s)
	return nil
}
func (p Plan) execute(preview bool) (string, error) {
	var specs []terminal.Spec
	var lines []string
	appendJob := func(plan Plan, j ssh.Job) {
		title := filepath.Base(j.Dir)
		if title == "~" || title == "/" {
			title = j.Host
		}
		s := terminal.Spec{Color: p.Host.Color, Placement: p.Placement, Host: j.Host, Dir: j.Dir, Agent: j.Name, Title: title + " · " + j.Name, Args: j.Local(p.Bin)}
		if j.Persistent || j.Attach != "" {
			s.Socket = j.Socket()
		}
		if plan.webJob(j) {
			s.Args = plan.jobArgs(j)
			s.Socket = ""
		}
		specs = append(specs, s)
		lines = append(lines, command.Line(s.Args...))
	}
	ratio := 0.
	for _, plan := range append([]Plan{p}, p.Extra...) {
		if plan.Branch != "" {
			if preview {
				lines = append(lines, "Git worktree · "+plan.Job.Dir)
			} else if e := ssh.CreateTree(plan.Job.Host, plan.Repo, plan.Job.Dir, plan.Branch, plan.Host.IsPinned(plan.Repo)); e != nil {
				return "", e
			}
		}
		appendJob(plan, plan.Job)
	}
	if len(p.Extra) == 0 && p.Layout == "Split 65/35" {
		appendJob(p, p.shell())
		ratio = .65
	}
	if preview {
		return strings.Join(lines, "\n"), nil
	}
	specs[0].Ratio = ratio
	d := driver(config.Config{})
	var e error
	if p.Placement == "tab" {
		_, e = d.LaunchTab(specs...)
	} else {
		_, e = d.LaunchSplit(specs...)
	}
	return "", e
}

func (p Plan) webJob(j ssh.Job) bool {
	return p.Host.WebSessions && (p.WebID != "" || len(j.Args) > 0 && j.Attach == "")
}
func (p Plan) jobArgs(j ssh.Job) []string {
	if !p.webJob(j) {
		return j.Local(p.Bin)
	}
	remote := "new --attach --host local --dir " + command.Quote(j.Dir) + " --agent " + command.Quote(j.Name)
	if p.WebID != "" {
		remote = "attach " + command.Quote(p.WebID)
	}
	return []string{"ssh", "-tt", "-oEscapeChar=none", j.Host, `exec "$HOME/.local/bin/srv" web ` + remote}
}
func (p Plan) First() []string { return p.jobArgs(p.Job) }
func (p Plan) Preview() string { s, _ := p.execute(true); return s }
func (p Plan) Run() error      { _, e := p.execute(false); return e }
func driver(c config.Config) terminal.Driver {
	if terminal.Socket() != "" {
		return terminal.BuiltinMuxDriver{}
	}
	return &kitty.KittyDriver{Config: c}
}
func Windows(c config.Config) ([]Window, error) {
	tabs, e := driver(c).ListTabs()
	var out []Window
	for _, t := range tabs {
		for _, p := range t.Panes {
			if _, ok := c.Host(p.Host); ok {
				out = append(out, Window{ID: p.ID, Tab: t.ID, Host: p.Host, Peer: p.Peer, Dir: p.Dir, Agent: p.Agent, Title: p.Title, Socket: p.Socket})
			}
		}
	}
	return out, e
}
func Focus(w Window) error    { return driver(config.Config{}).FocusPane(w.ID) }
func CloseWindow(i int) error { return driver(config.Config{}).ClosePane(i) }
