package main

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"path"

	"github.com/charmbracelet/x/term"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/diagnostic"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/mcp"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/onboard"
	"srv.local/launcher/internal/panel"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/setup"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
	"srv.local/launcher/internal/ui"
	"srv.local/launcher/internal/updater"
	"srv.local/launcher/internal/web"
	"srv.local/launcher/internal/workspace"
	"strconv"
)

func run(args []string) (int, error) {
	mode := "start"
	if len(args) > 0 {
		mode = args[0]
		args = args[1:]
	}
	switch mode {
	case "session":
		return 0, web.Session(args)
	case "web":
		return 0, web.Run(args)
	case "deploy-web":
		return 0, web.Deploy(args)
	case "deploy-node":
		return 0, web.DeployNode(args)
	case "add-server":
		return 0, onboard.RunCLI(args, os.Stdout)
	case "panel":
		return 0, panel.RunCLI(args)
	case "update":
		return 0, updater.RunCLI(args, os.Stdout)
	case "mcp":
		return 0, mcp.RunCLI(args, os.Stdin, os.Stdout, os.Stderr)
	case "exec":
		return mcp.RunExecCLI(args, os.Stdout, os.Stderr)
	case "edit":
		return 0, mcp.RunEditCLI(args, os.Stdin, os.Stdout)
	case "push", "pull":
		return 0, mcp.RunTransferCLI(mode, args, os.Stdout)
	case "sync":
		return 0, mcp.RunSyncCLI(args, os.Stdout)
	case "join":
		return 0, nodeclient.Join(args, config.DefaultPath(), os.Stdout)
	case "access":
		for _, a := range args {
			if a == "--web" || a == "-web" {
				return 0, panel.RunCLI(nil)
			}
		}
		if host, explicitUI, tui := parseAccessTUI(args); tui {
			tty := term.IsTerminal(os.Stdin.Fd()) && term.IsTerminal(os.Stdout.Fd())
			if tty {
				c, e := config.Load(config.DefaultPath())
				if e != nil {
					return 1, e
				}
				return 0, ui.RunAccess(c, host)
			}
			if explicitUI {
				return 1, errors.New("interactive mode srv access ui requires a terminal")
			}
		}
		return 0, nodeclient.AccessCLI(args, config.DefaultPath(), os.Stdout)
	case "pick":
		return ui.Run(config.Config{}, "", true)
	case "menu":
		_, e := terminal.Call(terminal.Request{Op: "menu", ID: terminal.PaneID()})
		return 0, e
	case "hosts":
		c, e := config.Load(config.DefaultPath())
		if e != nil {
			return 1, e
		}
		for _, h := range c.Servers {
			fmt.Println(h.Host)
		}
		return 0, nil
	case "doctor":
		return 0, diagnostic.Run()
	case "init":
		if len(args) == 0 {
			return 0, setup.Init(os.Stdin, os.Stdout)
		}
	case "setup":
		if len(args) == 1 {
			return 0, setup.Run(args[0])
		}
	case "start":
		if len(args) == 0 {
			if _, err := os.Lstat(config.DefaultPath()); errors.Is(err, os.ErrNotExist) {
				if !term.IsTerminal(os.Stdin.Fd()) {
					return 1, errors.New("open a terminal and run srv init")
				}
				if err := setup.Init(os.Stdin, os.Stdout); err != nil {
					return 1, err
				}
			} else if err != nil {
				return 1, err
			}
			return 0, workspace.Run(nil)
		}
		if args[0] == "--" && len(args) > 1 {
			return 0, workspace.Run(args[1:])
		}
	case "ls":
		tabs, e := (terminal.BuiltinMuxDriver{}).ListTabs()
		if e != nil {
			return 1, e
		}
		return 0, json.NewEncoder(os.Stdout).Encode(tabs)
	case "tab", "split":
		if len(args) > 0 {
			if args[0] == "--" {
				args = args[1:]
			}
			if len(args) > 0 {
				_, e := terminal.Call(terminal.Request{Op: "launch", Split: mode == "split", Specs: []terminal.Spec{{Title: args[0], Args: args}}})
				return 0, e
			}
		}
	case "link-panel":
		if len(args) == 1 {
			return 0, ssh.LinkPanel(args[0])
		}
	case "run":
		var j ssh.Job
		f := flag.NewFlagSet("run", flag.ContinueOnError)
		f.StringVar(&j.Host, "host", "", "SSH alias")
		f.StringVar(&j.Dir, "dir", "~", "remote directory")
		f.StringVar(&j.Name, "name", "Shell", "preset")
		f.BoolVar(&j.Persistent, "persistent", true, "compatibility flag; new remote sessions are always persistent")
		f.BoolVar(&j.CreateDir, "mkdir", false, "create the selected project directory")
		f.StringVar(&j.Attach, "attach", "", "socket")
		if e := f.Parse(args); e != nil {
			return 1, e
		}
		j.Args = f.Args()
		if j.Attach != "" {
			return 0, j.Run()
		}
		if !config.Alias.MatchString(j.Host) {
			return 1, errors.New("srv run: SSH alias (-host) is required")
		}
		if j.Name == "Shell" && len(j.Args) > 0 {
			j.Name = path.Base(j.Args[0])
		}
		var size ptyio.Size
		if terminal.Socket() == "" {
			var err error
			size, err = ptyio.ScreenSize()
			if err != nil {
				return 1, err
			}
		}
		var h config.Server
		if cfg, err := config.Load(config.DefaultPath()); err == nil {
			if found, ok := cfg.Host(j.Host); ok {
				h = found
			}
		}
		row, err := launcher.CreateSession(h, j, size)
		if err != nil {
			return 1, err
		}
		spec := terminal.Spec{Title: j.Host + " · " + j.Name, Host: j.Host, Dir: j.Dir, Agent: j.Name, SessionID: row.ID}
		if terminal.Socket() != "" {
			_, err = (terminal.BuiltinMuxDriver{}).LaunchCurrent(spec)
			return 0, err
		}
		return 0, workspace.RunSpec(spec)
	case "wizard", "paste-img", "paste-image":
		path := config.DefaultPath()
		c, e := config.Load(path)
		if e != nil {
			return 1, e
		}
		if mode == "paste-img" || mode == "paste-image" {
			id := strconv.Itoa(terminal.PaneID())
			if len(args) == 1 {
				id = args[0]
			}
			return 0, launcher.PasteImage(id, c)
		}
		if len(args) == 1 && args[0] == "--grid" {
			return ui.RunBoard(c, path)
		}
		if len(args) == 1 && args[0] == "--tab" {
			return ui.RunTab(c, path)
		}
		return ui.Run(c, path, false)
	case "--help", "-h":
		fmt.Println("srv [start] [-- command ...] · exec [--host H] [--dir D] [--argv] [--json] -- cmd · edit [--host H] path target replacement · push/pull [--host H] src dst · sync push|pull [--host H] [--delete] local_dir remote_dir · mcp [install|config|export-schemas] · update [--all|--desktop|--cli|--check] · panel · add-server · init · join · access · session · web · deploy-web · deploy-node · doctor")
		return 0, nil
	}
	return 1, errors.New("usage: srv [start]")
}

func parseAccessTUI(args []string) (host string, explicitUI, ok bool) {
	var pos []string
	for i := 0; i < len(args); i++ {
		arg := args[i]
		switch {
		case arg == "--host" || arg == "-host":
			if i+1 >= len(args) {
				return "", false, false
			}
			i++
			host = args[i]
		case len(arg) > 7 && arg[:7] == "--host=":
			host = arg[7:]
		case len(arg) > 6 && arg[:6] == "-host=":
			host = arg[6:]
		case len(arg) > 0 && arg[0] == '-':
			return "", false, false
		default:
			pos = append(pos, arg)
		}
	}
	if len(pos) == 0 {
		return host, false, true
	}
	if len(pos) == 1 && pos[0] == "ui" {
		return host, true, true
	}
	return "", false, false
}
func main() {
	code, e := run(os.Args[1:])
	if e != nil {
		fmt.Fprintln(os.Stderr, "srv:", e)
		code = 1
	}
	os.Exit(code)
}
