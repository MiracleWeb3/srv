package nodeclient

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"strings"
	"text/tabwriter"
	"time"

	"srv.local/launcher/internal/config"
)

func selectNode(configPath, hostAlias string) (config.Server, error) {
	if configPath == "" {
		configPath = config.DefaultPath()
	}
	cfg, err := config.Load(configPath)
	if err != nil {
		return config.Server{}, err
	}
	if hostAlias != "" {
		h, ok := cfg.Host(hostAlias)
		if !ok {
			return config.Server{}, fmt.Errorf("сервер %q не найден в конфиге", hostAlias)
		}
		if !h.IsNode() {
			return config.Server{}, fmt.Errorf("сервер %q не подключён как HTTPS-узел (выполните srv join)", hostAlias)
		}
		return h, nil
	}
	for _, h := range cfg.Servers {
		if h.IsNode() {
			return h, nil
		}
	}
	return config.Server{}, errors.New("нет подключённых HTTPS-узлов; сначала выполните srv join <link>")
}

// reorderFlags moves flags ahead of positional args so flags like --host or --purge
// work both before and after subcommand arguments.
func reorderFlags(args []string, boolFlags map[string]bool) []string {
	var flags, positional []string
	for i := 0; i < len(args); i++ {
		arg := args[i]
		if arg == "--" {
			positional = append(positional, args[i+1:]...)
			break
		}
		if strings.HasPrefix(arg, "-") && len(arg) > 1 {
			flags = append(flags, arg)
			name := strings.TrimLeft(arg, "-")
			if strings.Contains(name, "=") {
				continue
			}
			if !boolFlags[name] && i+1 < len(args) {
				i++
				flags = append(flags, args[i])
			}
			continue
		}
		positional = append(positional, arg)
	}
	return append(flags, positional...)
}

func splitCSV(raw string) []string {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return []string{}
	}
	parts := strings.Split(raw, ",")
	out := make([]string, 0, len(parts))
	for _, p := range parts {
		if s := strings.TrimSpace(p); s != "" {
			out = append(out, s)
		}
	}
	return out
}

// AccessCLI implements `srv access list|add|set|pause|resume|kick|rotate|rm [--host alias]`.
func AccessCLI(args []string, configPath string, out io.Writer) error {
	if out == nil {
		out = io.Discard
	}
	var hostAlias string
	// Extract global --host if passed before the subcommand.
	var rest []string
	for i := 0; i < len(args); i++ {
		arg := args[i]
		if len(rest) == 0 {
			if arg == "--host" || arg == "-host" {
				if i+1 >= len(args) {
					return errors.New("флагу --host требуется значение")
				}
				i++
				hostAlias = strings.TrimSpace(args[i])
				continue
			}
			if strings.HasPrefix(arg, "--host=") {
				hostAlias = strings.TrimSpace(strings.TrimPrefix(arg, "--host="))
				continue
			}
			if strings.HasPrefix(arg, "-host=") {
				hostAlias = strings.TrimSpace(strings.TrimPrefix(arg, "-host="))
				continue
			}
		}
		rest = append(rest, arg)
	}
	if len(rest) == 0 {
		return errors.New("использование: srv access list|add|set|pause|resume|kick|rotate|rm [--host alias]")
	}
	verb, subArgs := rest[0], rest[1:]

	fs := flag.NewFlagSet("srv access "+verb, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	var (
		subHost           string
		jsonOut           bool
		label             string
		status            string
		agentsCSV         string
		isolatedAgentsCSV string
		dirsCSV           string
		shellFlag         bool
		readOnly          bool
		desktop           bool
		web               bool
		noDesktop         bool
		noWeb             bool
		maxSessions       int
		memoryMB          int
		ramMB             int
		cpuPct            int
		purge             bool
		expiresIn         time.Duration
	)
	fs.StringVar(&subHost, "host", hostAlias, "node alias")
	boolFlags := map[string]bool{"json": true}

	switch verb {
	case "list":
		fs.BoolVar(&jsonOut, "json", false, "JSON")
	case "add":
		fs.BoolVar(&jsonOut, "json", false, "JSON")
		fs.StringVar(&label, "label", "", "label")
		fs.StringVar(&agentsCSV, "agents", "", "comma-separated agents")
		fs.StringVar(&isolatedAgentsCSV, "isolated-agents", "", "comma-separated isolated agents")
		fs.StringVar(&dirsCSV, "dirs", "", "comma-separated dirs")
		fs.BoolVar(&shellFlag, "shell", false, "allow shell")
		fs.BoolVar(&readOnly, "read-only", false, "read-only")
		fs.BoolVar(&desktop, "desktop", true, "allow desktop")
		fs.BoolVar(&web, "web", true, "allow web")
		fs.BoolVar(&noDesktop, "no-desktop", false, "disable desktop")
		fs.BoolVar(&noWeb, "no-web", false, "disable web")
		fs.IntVar(&maxSessions, "max-sessions", 0, "max sessions")
		fs.IntVar(&memoryMB, "memory", 0, "memory MB")
		fs.IntVar(&ramMB, "ram", 0, "memory MB")
		fs.IntVar(&cpuPct, "cpu", 0, "CPU percent")
		fs.DurationVar(&expiresIn, "expires-in", 0, "expiry duration")
		for _, k := range []string{"shell", "read-only", "desktop", "web", "no-desktop", "no-web"} {
			boolFlags[k] = true
		}
	case "set":
		fs.BoolVar(&jsonOut, "json", false, "JSON")
		fs.StringVar(&label, "label", "", "label")
		fs.StringVar(&status, "status", "", "status")
		fs.StringVar(&agentsCSV, "agents", "", "comma-separated agents")
		fs.StringVar(&isolatedAgentsCSV, "isolated-agents", "", "comma-separated isolated agents")
		fs.StringVar(&dirsCSV, "dirs", "", "comma-separated dirs")
		fs.BoolVar(&shellFlag, "shell", false, "allow shell")
		fs.BoolVar(&readOnly, "read-only", false, "read-only")
		fs.BoolVar(&desktop, "desktop", true, "allow desktop")
		fs.BoolVar(&web, "web", true, "allow web")
		fs.BoolVar(&noDesktop, "no-desktop", false, "disable desktop")
		fs.BoolVar(&noWeb, "no-web", false, "disable web")
		fs.IntVar(&maxSessions, "max-sessions", 0, "max sessions")
		fs.IntVar(&memoryMB, "memory", 0, "memory MB")
		fs.IntVar(&ramMB, "ram", 0, "memory MB")
		fs.IntVar(&cpuPct, "cpu", 0, "CPU percent")
		fs.DurationVar(&expiresIn, "expires-in", 0, "expiry duration")
		for _, k := range []string{"shell", "read-only", "desktop", "web", "no-desktop", "no-web"} {
			boolFlags[k] = true
		}
	case "pause", "resume", "kick":
		fs.BoolVar(&jsonOut, "json", false, "JSON")
	case "rotate":
		fs.BoolVar(&jsonOut, "json", false, "JSON")
	case "rm":
		fs.BoolVar(&purge, "purge", false, "purge worker files")
		boolFlags["purge"] = true
	default:
		return fmt.Errorf("неизвестная команда access %q", verb)
	}

	if err := fs.Parse(reorderFlags(subArgs, boolFlags)); err != nil {
		return err
	}
	if subHost != "" {
		hostAlias = subHost
	}
	visited := map[string]bool{}
	fs.Visit(func(f *flag.Flag) { visited[f.Name] = true })

	srv, err := selectNode(configPath, hostAlias)
	if err != nil {
		return err
	}
	client := For(srv)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	requireID := func() (string, error) {
		if fs.NArg() != 1 {
			return "", fmt.Errorf("использование: srv access %s <id>", verb)
		}
		id := fs.Arg(0)
		if !workerIDPattern.MatchString(id) {
			return "", fmt.Errorf("недопустимый идентификатор воркера %q", id)
		}
		return id, nil
	}

	switch verb {
	case "list":
		if fs.NArg() != 0 {
			return errors.New("использование: srv access list [--host alias] [--json]")
		}
		grants, err := client.ListGrants(ctx)
		if err != nil {
			return err
		}
		if jsonOut {
			return json.NewEncoder(out).Encode(grants)
		}
		if len(grants) == 0 {
			fmt.Fprintln(out, "Нет доступов")
			return nil
		}
		tw := tabwriter.NewWriter(out, 0, 2, 2, ' ', 0)
		fmt.Fprintln(tw, "ID\tSTATUS\tSESSIONS\tAGENTS\tDIRS\tLIMITS\tLABEL")
		for _, g := range grants {
			agentsStr := "*"
			if g.AllowedAgents != nil {
				if len(g.AllowedAgents) == 0 {
					agentsStr = "none"
				} else {
					agentsStr = strings.Join(g.AllowedAgents, ",")
				}
			}
			if len(g.IsolatedAgents) > 0 {
				agentsStr += " [iso:" + strings.Join(g.IsolatedAgents, ",") + "]"
			}
			dirsStr := "~"
			if len(g.AllowedDirs) > 0 {
				dirsStr = strings.Join(g.AllowedDirs, ",")
			}
			limits := "-"
			if g.MemoryMB > 0 || g.CPUPercent > 0 {
				limits = fmt.Sprintf("%dMB/%d%%", g.MemoryMB, g.CPUPercent)
			}
			fmt.Fprintf(tw, "%s\t%s\t%d\t%s\t%s\t%s\t%s\n", g.ID, g.Status, g.Sessions, agentsStr, dirsStr, limits, g.Label)
		}
		return tw.Flush()

	case "add":
		id, err := requireID()
		if err != nil {
			return err
		}
		if noDesktop {
			desktop = false
		}
		if noWeb {
			web = false
		}
		mem := memoryMB
		if ramMB > 0 && mem == 0 {
			mem = ramMB
		}
		req := CreateGrantRequest{
			ID:           id,
			Label:        label,
			ReadOnly:     &readOnly,
			AllowDesktop: &desktop,
			AllowWeb:     &web,
			AllowShell:   &shellFlag,
			MaxSessions:  maxSessions,
			MemoryMB:     mem,
			CPUPercent:   cpuPct,
		}
		if visited["agents"] {
			list := splitCSV(agentsCSV)
			req.AllowedAgents = &list
		}
		if visited["isolated-agents"] {
			req.IsolatedAgents = splitCSV(isolatedAgentsCSV)
		}
		if visited["dirs"] {
			req.AllowedDirs = splitCSV(dirsCSV)
		}
		if expiresIn > 0 {
			req.ExpiresAt = time.Now().Add(expiresIn).Unix()
		}
		g, err := client.CreateGrant(ctx, req)
		if err != nil {
			return err
		}
		if jsonOut {
			return json.NewEncoder(out).Encode(g)
		}
		printGrantInvite(out, "Создан доступ", g)
		return nil

	case "set":
		id, err := requireID()
		if err != nil {
			return err
		}
		var req UpdateGrantRequest
		if visited["label"] {
			req.Label = &label
		}
		if visited["status"] {
			req.Status = &status
		}
		if visited["read-only"] {
			req.ReadOnly = &readOnly
		}
		if visited["shell"] {
			req.AllowShell = &shellFlag
		}
		if visited["no-desktop"] && noDesktop {
			v := false
			req.AllowDesktop = &v
		} else if visited["desktop"] {
			req.AllowDesktop = &desktop
		}
		if visited["no-web"] && noWeb {
			v := false
			req.AllowWeb = &v
		} else if visited["web"] {
			req.AllowWeb = &web
		}
		if visited["agents"] {
			list := splitCSV(agentsCSV)
			req.AllowedAgents = &list
		}
		if visited["isolated-agents"] {
			list := splitCSV(isolatedAgentsCSV)
			req.IsolatedAgents = &list
		}
		if visited["dirs"] {
			list := splitCSV(dirsCSV)
			req.AllowedDirs = &list
		}
		if visited["max-sessions"] {
			req.MaxSessions = &maxSessions
		}
		if visited["memory"] {
			req.MemoryMB = &memoryMB
		} else if visited["ram"] {
			req.MemoryMB = &ramMB
		}
		if visited["cpu"] {
			req.CPUPercent = &cpuPct
		}
		if visited["expires-in"] {
			var exp int64
			if expiresIn > 0 {
				exp = time.Now().Add(expiresIn).Unix()
			}
			req.ExpiresAt = &exp
		}
		g, err := client.UpdateGrant(ctx, id, req)
		if err != nil {
			return err
		}
		if jsonOut {
			return json.NewEncoder(out).Encode(g)
		}
		fmt.Fprintf(out, "Обновлён доступ %s (статус: %s)\n", g.ID, g.Status)
		return nil

	case "pause", "resume":
		id, err := requireID()
		if err != nil {
			return err
		}
		nextStatus := "paused"
		if verb == "resume" {
			nextStatus = "active"
		}
		g, err := client.UpdateGrant(ctx, id, UpdateGrantRequest{Status: &nextStatus})
		if err != nil {
			return err
		}
		if jsonOut {
			return json.NewEncoder(out).Encode(g)
		}
		fmt.Fprintf(out, "Доступ %s: %s\n", g.ID, g.Status)
		return nil

	case "kick":
		id, err := requireID()
		if err != nil {
			return err
		}
		if err := client.KickGrant(ctx, id); err != nil {
			return err
		}
		fmt.Fprintf(out, "Сессии %s отключены\n", id)
		return nil

	case "rotate":
		id, err := requireID()
		if err != nil {
			return err
		}
		g, err := client.RotateGrant(ctx, id)
		if err != nil {
			return err
		}
		if jsonOut {
			return json.NewEncoder(out).Encode(g)
		}
		printGrantInvite(out, "Токен перевыпущен", g)
		return nil

	case "rm":
		id, err := requireID()
		if err != nil {
			return err
		}
		if err := client.DeleteGrant(ctx, id, purge); err != nil {
			return err
		}
		fmt.Fprintf(out, "Доступ %s удалён\n", id)
		return nil
	}
	return nil
}

func printGrantInvite(out io.Writer, heading string, g GrantView) {
	fmt.Fprintf(out, "%s: %s (статус: %s)\n", heading, g.ID, g.Status)
	if g.WebURL != "" {
		fmt.Fprintf(out, "Веб: %s\n", g.WebURL)
	}
	if g.JoinCmd != "" {
		fmt.Fprintf(out, "ПК:  %s\n", g.JoinCmd)
	} else if g.Token != "" {
		fmt.Fprintf(out, "Токен: %s\n", g.Token)
	}
}
