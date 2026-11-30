package launcher

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"

	"fmt"
	"os"
	"path"
	"regexp"
	"runtime"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"

	"strings"
	"time"
)

type Window struct {
	ID, Tab                         int
	Host, Dir, Agent, Title, Socket string
	Peer                            string
	SessionID                       string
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
	SessionID                            string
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
		repoName := path.Base(repo)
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
	tty := "/dev/tty"
	if runtime.GOOS == "windows" {
		tty = "CONOUT$"
	}
	f, e := os.OpenFile(tty, os.O_WRONLY, 0)
	if e != nil {
		return e
	}
	defer f.Close()
	_, e = fmt.Fprintf(f, "\x1b]9;%s\x07", strings.Join(strings.Fields(command.Clean(msg)), " "))
	return e
}
func writeTTYOSC52(s string) bool {
	tty := "/dev/tty"
	if runtime.GOOS == "windows" {
		return false
	}
	f, err := os.OpenFile(tty, os.O_WRONLY, 0)
	if err != nil {
		return false
	}
	defer f.Close()
	_, err = f.WriteString(clipboard.OSC52(s))
	return err == nil
}

func Copy(s string) error {
	if terminal.Socket() != "" {
		_, e := terminal.Call(terminal.Request{Op: "copy", Text: s})
		return e
	}
	oscOK := writeTTYOSC52(s)
	if err := clipboard.Copy(s); err != nil {
		if oscOK {
			return nil
		}
		fmt.Print(clipboard.OSC52(s))
		return fmt.Errorf("запрос отправлен терминалу, буфер не подтверждён: %w", err)
	}
	return nil
}
// CreateSession creates a managed remote session using nodeclient for HTTPS
// node servers or legacy SSH for SSH-only aliases.
func CreateSession(h config.Server, j ssh.Job, size ptyio.Size) (sessionwire.Info, error) {
	if h.IsNode() {
		ctx, cancel := context.WithTimeout(context.Background(), 18*time.Second)
		defer cancel()
		return nodeclient.For(h).CreateSession(ctx, nodeclient.CreateRequest{
			Host:      "local",
			Dir:       j.Dir,
			Agent:     j.Name,
			Name:      j.SessionName,
			Cols:      size.Cols,
			Rows:      size.Rows,
			Args:      j.Args,
			CreateDir: j.CreateDir,
		})
	}
	return j.CreateSession(size)
}

func (p Plan) execute(preview bool) (string, error) {
	var specs []terminal.Spec
	var lines []string
	appendJob := func(plan Plan, j ssh.Job) error {
		title := path.Base(j.Dir)
		if title == "~" || title == "/" {
			title = j.Host
		}
		displayTitle := title + " · " + j.Name
		if strings.TrimSpace(j.SessionName) != "" {
			displayTitle = strings.TrimSpace(j.SessionName)
		}
		s := terminal.Spec{Color: plan.Host.Color, Placement: p.Placement, Host: j.Host, Dir: j.Dir, Agent: j.Name, Title: displayTitle}
		if plan.managed(j) {
			s.SessionID = plan.SessionID
			if !preview && s.SessionID == "" {
				row, err := CreateSession(plan.Host, j, ptyio.Size{})
				if err != nil {
					return err
				}
				s.SessionID = row.ID
				if strings.TrimSpace(row.Name) != "" {
					s.Title = strings.TrimSpace(row.Name)
				}
			}
		} else {
			s.Args = j.Local(p.Bin)
			if j.Persistent || j.Attach != "" {
				s.Socket = j.Socket()
			}
		}
		specs = append(specs, s)
		if preview {
			lines = append(lines, command.Line(plan.jobArgs(j)...))
		}
		return nil
	}
	ratio := 0.
	for _, plan := range append([]Plan{p}, p.Extra...) {
		if plan.Branch != "" {
			if preview {
				lines = append(lines, "Git worktree · "+plan.Job.Dir)
			} else if plan.Host.IsNode() {
				return "", errors.New("Git worktree через SSH недоступен для HTTPS-узла")
			} else if e := ssh.CreateTree(plan.Job.Host, plan.Repo, plan.Job.Dir, plan.Branch, plan.Host.IsPinned(plan.Repo)); e != nil {
				return "", e
			}
		}
		if e := appendJob(plan, plan.Job); e != nil {
			return "", e
		}
	}
	if len(p.Extra) == 0 && p.Layout == "Split 65/35" {
		shellPlan := p
		shellPlan.SessionID = ""
		if e := appendJob(shellPlan, p.shell()); e != nil {
			return "", e
		}
		ratio = .65
	}
	if preview {
		return strings.Join(lines, "\n"), nil
	}
	specs[0].Ratio = ratio
	d := (terminal.BuiltinMuxDriver{})
	var e error
	switch p.Placement {
	case "tab":
		_, e = d.LaunchTab(specs...)
	case "current":
		_, e = d.LaunchCurrent(specs...)
	default:
		_, e = d.LaunchSplit(specs...)
	}
	return "", e
}

func (p Plan) managed(j ssh.Job) bool {
	return p.Host.IsNode() || p.SessionID != "" || j.Attach == ""
}
func (p Plan) jobArgs(j ssh.Job) []string {
	if p.Host.IsNode() {
		base := strings.TrimRight(p.Host.URL, "/")
		if p.SessionID != "" {
			return []string{"WS", base + "/api/sessions/" + p.SessionID + "/stream"}
		}
		return []string{"POST", base + "/api/sessions", j.Dir, j.Name}
	}
	if !p.managed(j) {
		return j.Local(p.Bin)
	}
	if p.SessionID != "" {
		return ssh.SessionCommand(j.Host, "attach", p.SessionID)
	}
	return j.SessionPreview()
}
func (p Plan) First() []string { return p.jobArgs(p.Job) }
func (p Plan) Preview() string { s, _ := p.execute(true); return s }
func (p Plan) Run() error      { _, e := p.execute(false); return e }
func Windows(c config.Config) ([]Window, error) {
	tabs, e := (terminal.BuiltinMuxDriver{}).ListTabs()
	var out []Window
	for _, t := range tabs {
		for _, p := range t.Panes {
			if _, ok := c.Host(p.Host); ok {
				out = append(out, Window{ID: p.ID, Tab: t.ID, Host: p.Host, Peer: p.Peer, Dir: p.Dir, Agent: p.Agent, Title: p.Title, Socket: p.Socket, SessionID: p.SessionID})
			}
		}
	}
	return out, e
}
func Focus(w Window) error    { return (terminal.BuiltinMuxDriver{}).FocusPane(w.ID) }
func CloseWindow(i int) error { return (terminal.BuiltinMuxDriver{}).ClosePane(i) }
