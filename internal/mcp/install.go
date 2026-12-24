package mcp

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/signal"
	"path/filepath"
	"strconv"
	"strings"

	"srv.local/launcher/internal/config"
)

// RunCLI handles `srv mcp [install|config|export-schemas|--host ...|--max-hops ...]`.
func RunCLI(args []string, in io.Reader, out io.Writer, errOut io.Writer) error {
	if out == nil {
		out = os.Stdout
	}
	if errOut == nil {
		errOut = os.Stderr
	}
	if len(args) > 0 {
		switch args[0] {
		case "install", "config":
			return runInstallCLI(args[0], args[1:], out)
		case "export-schemas":
			if len(args) > 1 {
				dir := args[1]
				if err := ExportToolSchemas(dir); err != nil {
					return err
				}
				_, err := fmt.Fprintf(out, "Exported SRV MCP schemas to %s\n", dir)
				return err
			}
			home, err := os.UserHomeDir()
			if err != nil || home == "" {
				return errors.New("usage: srv mcp export-schemas <dir>")
			}
			exported := []string{}
			candidates := []string{
				filepath.Join(home, ".gemini", "antigravity", "mcp", "srv"),
				filepath.Join(home, ".gemini", "antigravity-cli", "mcp", "srv"),
			}
			for _, dir := range candidates {
				if st, sErr := os.Stat(filepath.Dir(dir)); sErr == nil && st.IsDir() {
					if err := ExportToolSchemas(dir); err != nil {
						return err
					}
					exported = append(exported, dir)
				}
			}
			if len(exported) == 0 {
				if err := ExportToolSchemas(candidates[0]); err != nil {
					return err
				}
				exported = append(exported, candidates[0])
			}
			_, err = fmt.Fprintf(out, "Exported SRV MCP schemas to %s\n", strings.Join(exported, ", "))
			return err
		}
	}

	fs := flag.NewFlagSet("srv mcp", flag.ContinueOnError)
	fs.SetOutput(errOut)
	var (
		cfgPath     string
		defaultHost string
		maxHops     int
	)
	fs.StringVar(&cfgPath, "config", config.DefaultPath(), "path to srv config.yaml")
	fs.StringVar(&defaultHost, "host", strings.TrimSpace(os.Getenv("SRV_MCP_HOST")), "default SRV server alias")
	fs.IntVar(&maxHops, "max-hops", 3, "maximum agent-to-agent hop depth (1-10)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if fs.NArg() != 0 {
		return errors.New("usage: srv mcp [--host alias] [--max-hops 3] | srv mcp install [--print] [--target path] | srv mcp export-schemas [dir]")
	}

	baseHop := 0
	if raw := strings.TrimSpace(os.Getenv("SRV_MCP_HOP")); raw != "" {
		if v, err := strconv.Atoi(raw); err == nil && v >= 0 {
			baseHop = v
		}
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt)
	defer stop()

	srv := NewServer(Options{
		ConfigPath:  cfgPath,
		DefaultHost: defaultHost,
		MaxHops:     maxHops,
		BaseHop:     baseHop,
	})
	return srv.ServeStdio(ctx, in, out)
}

func defaultAntigravityMCPConfigPath() (string, error) {
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		return "", errors.New("cannot resolve user home directory")
	}
	return filepath.Join(home, ".gemini", "config", "mcp_config.json"), nil
}

func buildMCPServerEntry(binPath, defaultHost string, maxHops int) map[string]any {
	if strings.TrimSpace(binPath) == "" {
		binPath = "srv"
	}
	args := []string{"mcp"}
	if strings.TrimSpace(defaultHost) != "" {
		args = append(args, "--host", strings.TrimSpace(defaultHost))
	}
	if maxHops > 0 && maxHops != 3 {
		args = append(args, "--max-hops", strconv.Itoa(maxHops))
	}
	return map[string]any{
		"command": binPath,
		"args":    args,
	}
}

func runInstallCLI(verb string, args []string, out io.Writer) error {
	fs := flag.NewFlagSet("srv mcp "+verb, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	var (
		printOnly   bool
		targetPath  string
		defaultHost string
		serverKey   string
		maxHops     int
		useBareBin  bool
	)
	fs.BoolVar(&printOnly, "print", verb == "config", "print JSON snippet without modifying disk")
	fs.StringVar(&targetPath, "target", "", "path to mcp_config.json (default ~/.gemini/config/mcp_config.json)")
	fs.StringVar(&defaultHost, "host", "", "optional default SRV host alias")
	fs.StringVar(&serverKey, "name", "srv", "MCP server key inside mcpServers")
	fs.IntVar(&maxHops, "max-hops", 3, "maximum agent-to-agent hop depth (1-10)")
	fs.BoolVar(&useBareBin, "bare", false, "use bare \"srv\" command from PATH instead of absolute binary path")
	if err := fs.Parse(args); err != nil {
		return err
	}
	serverKey = strings.TrimSpace(serverKey)
	if serverKey == "" {
		serverKey = "srv"
	}
	binPath := "srv"
	if !useBareBin {
		if exe, err := os.Executable(); err == nil && exe != "" {
			binPath = exe
		}
	}
	entry := buildMCPServerEntry(binPath, defaultHost, maxHops)

	if printOnly {
		snippet := map[string]any{
			"mcpServers": map[string]any{
				serverKey: entry,
			},
		}
		b, err := json.MarshalIndent(snippet, "", "  ")
		if err != nil {
			return err
		}
		_, err = fmt.Fprintln(out, string(b))
		return err
	}

	if targetPath == "" {
		var err error
		targetPath, err = defaultAntigravityMCPConfigPath()
		if err != nil {
			return err
		}
	}
	if err := MergeMCPConfigFile(targetPath, serverKey, entry); err != nil {
		return err
	}
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		for _, base := range []string{
			filepath.Join(home, ".gemini", "antigravity", "mcp"),
			filepath.Join(home, ".gemini", "antigravity-cli", "mcp"),
		} {
			if st, sErr := os.Stat(base); sErr == nil && st.IsDir() {
				_ = ExportToolSchemas(filepath.Join(base, serverKey))
			}
		}
	}
	_, err := fmt.Fprintf(out, "Registered MCP server %q in %s\nCommand: %s %s\nRestart or refresh Antigravity to load the new srv_* tools.\n",
		serverKey, targetPath, binPath, strings.Join(entry["args"].([]string), " "))
	return err
}

// MergeMCPConfigFile safely inserts or updates mcpServers[name] in path while
// preserving all existing MCP servers and top-level keys.
func MergeMCPConfigFile(path, name string, entry map[string]any) error {
	doc := map[string]any{}
	if raw, err := os.ReadFile(path); err == nil && len(strings.TrimSpace(string(raw))) > 0 {
		if err := json.Unmarshal(raw, &doc); err != nil {
			return fmt.Errorf("existing %s is not valid JSON: %w", path, err)
		}
	} else if err != nil && !os.IsNotExist(err) {
		return err
	}

	servers, ok := doc["mcpServers"].(map[string]any)
	if !ok || servers == nil {
		servers = map[string]any{}
	}
	servers[name] = entry
	doc["mcpServers"] = servers

	data, err := json.MarshalIndent(doc, "", "  ")
	if err != nil {
		return err
	}
	data = append(data, '\n')

	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".mcp_config-*.tmp")
	if err != nil {
		return err
	}
	tmpPath := tmp.Name()
	if _, err := tmp.Write(data); err != nil {
		_ = tmp.Close()
		_ = os.Remove(tmpPath)
		return err
	}
	if err := tmp.Close(); err != nil {
		_ = os.Remove(tmpPath)
		return err
	}
	_ = os.Chmod(tmpPath, 0o600)
	if err := os.Rename(tmpPath, path); err != nil {
		if writeErr := os.WriteFile(path, data, 0o600); writeErr != nil {
			_ = os.Remove(tmpPath)
			return writeErr
		}
		_ = os.Remove(tmpPath)
	}
	return nil
}
