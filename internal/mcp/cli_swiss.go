package mcp

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"time"

	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
)

func resolveCLIHost(cfgPath, requested string) (config.Server, error) {
	s := NewServer(Options{ConfigPath: cfgPath})
	return s.resolveHost(requested, false)
}

// ExportToolSchemas writes Antigravity lazy-MCP schema files (<toolName>.json + instructions.md) into dir.
func ExportToolSchemas(dir string) error {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	s := NewServer(Options{})
	if err := os.WriteFile(filepath.Join(dir, "instructions.md"), []byte(MCPInstructions()+"\n"), 0o644); err != nil {
		return err
	}
	for _, td := range s.toolDefinitions() {
		doc := map[string]any{
			"name":        td.Name,
			"description": td.Description,
			"parameters":  td.InputSchema,
		}
		b, err := json.Marshal(doc)
		if err != nil {
			return err
		}
		if err := os.WriteFile(filepath.Join(dir, td.Name+".json"), b, 0o644); err != nil {
			return err
		}
	}
	return nil
}

// RunExecCLI implements `srv exec [--host H] [--dir D] [--timeout S] [--json] [--argv] -- <cmd or argv...>`.
func RunExecCLI(args []string, out, errOut io.Writer) (int, error) {
	fs := flag.NewFlagSet("srv exec", flag.ContinueOnError)
	fs.SetOutput(errOut)
	var (
		host       string
		dir        string
		timeoutSec int
		asJSON     bool
		asArgv     bool
	)
	fs.StringVar(&host, "host", "", "SRV node alias")
	fs.StringVar(&dir, "dir", "~", "remote working directory")
	fs.IntVar(&timeoutSec, "timeout", 300, "timeout in seconds")
	fs.BoolVar(&asJSON, "json", false, "print structured JSON result with microsecond timing")
	fs.BoolVar(&asArgv, "argv", false, "invoke direct execve argv without spawning a shell")
	if err := fs.Parse(args); err != nil {
		return 2, err
	}
	rem := fs.Args()
	if len(rem) == 0 {
		return 2, errors.New("usage: srv exec [--host H] [--dir /path] [--argv] [--json] -- <command...>")
	}
	srv, err := resolveCLIHost(config.DefaultPath(), host)
	if err != nil {
		return 1, err
	}
	cli := nodeclient.For(srv)
	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(timeoutSec+15)*time.Second)
	defer cancel()

	var req nodeclient.ExecRequest
	req.Dir = dir
	req.TimeoutSec = timeoutSec
	if asArgv {
		req.Argv = rem
	} else {
		req.Cmd = strings.Join(rem, " ")
	}

	res, err := cli.Exec(ctx, req)
	if err != nil {
		return 1, err
	}
	if asJSON {
		b, _ := json.MarshalIndent(res, "", "  ")
		_, _ = fmt.Fprintln(out, string(b))
		return res.ExitCode, nil
	}
	if res.Stdout != "" {
		_, _ = io.WriteString(out, res.Stdout)
		if !strings.HasSuffix(res.Stdout, "\n") {
			_, _ = io.WriteString(out, "\n")
		}
	}
	if res.Stderr != "" {
		_, _ = io.WriteString(errOut, res.Stderr)
		if !strings.HasSuffix(res.Stderr, "\n") {
			_, _ = io.WriteString(errOut, "\n")
		}
	}
	return res.ExitCode, nil
}

// RunTransferCLI implements `srv push` and `srv pull`.
func RunTransferCLI(verb string, args []string, out io.Writer) error {
	fs := flag.NewFlagSet("srv "+verb, flag.ContinueOnError)
	var (
		host string
		mode string
	)
	fs.StringVar(&host, "host", "", "SRV node alias")
	fs.StringVar(&mode, "mode", "", "optional octal mode on push (e.g. 0755)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if fs.NArg() != 2 {
		if verb == "push" {
			return errors.New("usage: srv push [--host H] [--mode 0755] <local_path> <remote_path>")
		}
		return errors.New("usage: srv pull [--host H] <remote_path> <local_path>")
	}
	srv, err := resolveCLIHost(config.DefaultPath(), host)
	if err != nil {
		return err
	}
	cli := nodeclient.For(srv)
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()

	var tr nodeclient.TransferResult
	if verb == "push" {
		tr, err = cli.UploadFromLocal(ctx, fs.Arg(0), fs.Arg(1), mode)
	} else {
		tr, err = cli.DownloadToLocal(ctx, fs.Arg(0), fs.Arg(1))
	}
	if err != nil {
		return err
	}
	b, _ := json.MarshalIndent(tr, "", "  ")
	_, err = fmt.Fprintln(out, string(b))
	return err
}

// RunSyncCLI implements `srv sync push|pull [--host H] [--delete] [--exclude pat] <local_dir> <remote_dir>`.
func RunSyncCLI(args []string, out io.Writer) error {
	if len(args) == 0 {
		return errors.New("usage: srv sync push|pull [--host H] [--delete] [--exclude csv] [--workers 12] <local_dir> <remote_dir>")
	}
	direction := strings.ToLower(strings.TrimSpace(args[0]))
	fs := flag.NewFlagSet("srv sync "+direction, flag.ContinueOnError)
	var (
		host     string
		delExtra bool
		exclCSV  string
		workers  int
	)
	fs.StringVar(&host, "host", "", "SRV node alias")
	fs.BoolVar(&delExtra, "delete", false, "delete extraneous destination files")
	fs.StringVar(&exclCSV, "exclude", "", "comma-separated exclude globs/prefixes")
	fs.IntVar(&workers, "workers", 12, "parallel HTTP/2 transfer workers")
	if err := fs.Parse(args[1:]); err != nil {
		return err
	}
	if fs.NArg() != 2 {
		return errors.New("usage: srv sync push|pull [flags] <local_dir> <remote_dir>")
	}
	var excludes []string
	for _, p := range strings.Split(exclCSV, ",") {
		if t := strings.TrimSpace(p); t != "" {
			excludes = append(excludes, t)
		}
	}
	srv, err := resolveCLIHost(config.DefaultPath(), host)
	if err != nil {
		return err
	}
	cli := nodeclient.For(srv)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Minute)
	defer cancel()

	res, err := cli.SyncDir(ctx, nodeclient.SyncRequest{
		Direction:   direction,
		LocalDir:    fs.Arg(0),
		RemoteDir:   fs.Arg(1),
		Delete:      delExtra,
		Excludes:    excludes,
		Concurrency: workers,
	})
	if err != nil {
		return err
	}
	b, _ := json.MarshalIndent(res, "", "  ")
	_, err = fmt.Fprintln(out, string(b))
	return err
}

// RunEditCLI implements `srv edit [--host H] [--all] <remote_path> <target> <replacement>` or `--json <spec.json>`.
func RunEditCLI(args []string, in io.Reader, out io.Writer) error {
	fs := flag.NewFlagSet("srv edit", flag.ContinueOnError)
	var (
		host      string
		allowMult bool
		fromStdin bool
	)
	fs.StringVar(&host, "host", "", "SRV node alias")
	fs.BoolVar(&allowMult, "all", false, "replace all occurrences of target")
	fs.BoolVar(&fromStdin, "stdin-json", false, "read EditFileRequest JSON from stdin")
	if err := fs.Parse(args); err != nil {
		return err
	}
	srv, err := resolveCLIHost(config.DefaultPath(), host)
	if err != nil {
		return err
	}
	cli := nodeclient.For(srv)
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	var req nodeclient.EditFileRequest
	if fromStdin {
		raw, err := io.ReadAll(in)
		if err != nil {
			return err
		}
		if err := json.Unmarshal(raw, &req); err != nil {
			return err
		}
	} else {
		if fs.NArg() != 3 {
			return errors.New("usage: srv edit [--host H] [--all] <remote_path> <target> <replacement>  OR  srv edit --stdin-json")
		}
		req = nodeclient.EditFileRequest{
			Path:          fs.Arg(0),
			Target:        fs.Arg(1),
			Replacement:   fs.Arg(2),
			AllowMultiple: allowMult,
		}
	}
	res, err := cli.EditFile(ctx, req)
	if err != nil {
		return err
	}
	b, _ := json.MarshalIndent(res, "", "  ")
	_, err = fmt.Fprintln(out, string(b))
	return err
}
