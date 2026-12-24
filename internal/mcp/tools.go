package mcp

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

type clientAPI interface {
	Catalog(ctx context.Context) (nodeclient.Catalog, error)
	ListSessions(ctx context.Context, preview bool) ([]sessionwire.Info, error)
	CreateSession(ctx context.Context, req nodeclient.CreateRequest) (sessionwire.Info, error)
	ChangeSession(ctx context.Context, id, op string) error
	RenameSession(ctx context.Context, id, name string) error
	ResizeSession(ctx context.Context, id string, size ptyio.Size) error
	SendInput(ctx context.Context, id, inputType, text, idempotencyKey string) error
	SessionOutput(ctx context.Context, id string, lines, messages int, source string) (nodeclient.SessionOutput, error)
	AskSession(ctx context.Context, id string, req nodeclient.AskRequest, hop int) (nodeclient.AskResponse, error)
	Exec(ctx context.Context, req nodeclient.ExecRequest) (nodeclient.ExecResponse, error)
	ListFiles(ctx context.Context, dirPath string, showHidden bool) (nodeclient.FileListing, error)
	ReadFileRange(ctx context.Context, filePath string, opts nodeclient.ReadFileOptions) (nodeclient.FilePreview, error)
	WriteFile(ctx context.Context, filePath, content string, expectedModTime int64) (nodeclient.FileWriteResult, error)
	EditFile(ctx context.Context, req nodeclient.EditFileRequest) (nodeclient.EditFileResult, error)
	HashFile(ctx context.Context, filePath string) (nodeclient.FileHashInfo, error)
	Mkdir(ctx context.Context, dirPath string) error
	DeleteFile(ctx context.Context, targetPath string, recursive bool) error
	RenameFile(ctx context.Context, fromPath, toPath string) error
	DownloadToLocal(ctx context.Context, remotePath, localPath string) (nodeclient.TransferResult, error)
	UploadFromLocal(ctx context.Context, localPath, remotePath, modeOverride string) (nodeclient.TransferResult, error)
	SyncDir(ctx context.Context, req nodeclient.SyncRequest) (nodeclient.SyncResult, error)
}

func defaultClientFactory(baseURL, token string) clientAPI {
	return nodeclient.New(baseURL, token, nil)
}

type activeSessionHint struct {
	Host      string `json:"host"`
	SessionID string `json:"session_id"`
	Updated   int64  `json:"updated"`
}

func (s *Server) activeHint() *activeSessionHint {
	if s.cfgPath == "" {
		return nil
	}
	hintPath := filepath.Join(filepath.Dir(s.cfgPath), "active_session.json")
	raw, err := os.ReadFile(hintPath)
	if err != nil {
		return nil
	}
	var h activeSessionHint
	if json.Unmarshal(raw, &h) != nil || h.SessionID == "" {
		return nil
	}
	return &h
}

func (s *Server) toolDefinitions() []toolDefinition {
	return []toolDefinition{
		{
			Name:        "srv_hosts",
			Description: "List configured remote SRV node servers from the local srv config (host alias, URL, default directories, and active desktop tab hint if available).",
			InputSchema: map[string]any{
				"type":       "object",
				"properties": map[string]any{},
			},
		},
		{
			Name:        "srv_sessions",
			Description: "List active remote sessions (Antigravity/agy, Claude Code, Codex, shell, etc.) across one or all configured SRV servers.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "Optional SRV server alias from srv_hosts. Omit to list sessions from all configured node servers.",
					},
					"preview": map[string]any{
						"type":        "boolean",
						"description": "Include last 16 terminal preview lines and waiting-for-approval flag (default true).",
					},
				},
			},
		},
		{
			Name:        "srv_exec",
			Description: "Fast zero-idle (<1ms server overhead) non-PTY command or parallel batch execution on an SRV server. Returns clean stdout, stderr, exact exit_code, and microsecond duration_us immediately upon exit (no 2200ms PTY idle delay). Pass argv for direct execve without spawning a shell, or commands for concurrent multi-core batch execution.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"cmd": map[string]any{
						"type":        "string",
						"description": "Shell command string to execute via /bin/bash -c (mutually exclusive with argv).",
					},
					"argv": map[string]any{
						"type":        "array",
						"items":       map[string]any{"type": "string"},
						"description": "Direct execve argv array [program, arg1, ...] for sub-millisecond zero-shell execution.",
					},
					"dir": map[string]any{
						"type":        "string",
						"description": "Remote working directory (default ~).",
					},
					"env": map[string]any{
						"type":                 "object",
						"additionalProperties": map[string]any{"type": "string"},
						"description":          "Optional environment variable overrides.",
					},
					"stdin": map[string]any{
						"type":        "string",
						"description": "Optional stdin string.",
					},
					"timeout_sec": map[string]any{
						"type":        "integer",
						"description": "Execution timeout in seconds (default 120, max 1800).",
					},
					"parallel": map[string]any{
						"type":        "boolean",
						"description": "Run batch commands concurrently across server CPU cores (default true).",
					},
					"commands": map[string]any{
						"type":        "array",
						"description": "Optional batch of commands ({cmd, argv, dir, env, timeout_sec}) to run in one HTTP/2 round-trip.",
						"items": map[string]any{
							"type": "object",
							"properties": map[string]any{
								"cmd":         map[string]any{"type": "string"},
								"argv":        map[string]any{"type": "array", "items": map[string]any{"type": "string"}},
								"dir":         map[string]any{"type": "string"},
								"timeout_sec": map[string]any{"type": "integer"},
							},
						},
					},
				},
			},
		},
		{
			Name:        "srv_edit",
			Description: "Atomic server-side surgical search-and-replace on a remote text file (<0.5ms on server, avoids transferring the full file over JSON). Supports single target/replacement or multi-hunk edits array plus optimistic expected_mod_time concurrency control.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"path": map[string]any{
						"type":        "string",
						"description": "Remote file path to edit.",
					},
					"target": map[string]any{
						"type":        "string",
						"description": "Exact substring to replace (when using single-hunk shorthand).",
					},
					"replacement": map[string]any{
						"type":        "string",
						"description": "Replacement text (when using single-hunk shorthand).",
					},
					"allow_multiple": map[string]any{
						"type":        "boolean",
						"description": "Replace all occurrences of target instead of requiring a unique match (default false).",
					},
					"expected_mod_time": map[string]any{
						"type":        "integer",
						"description": "Optional Unix timestamp for optimistic concurrency check.",
					},
					"edits": map[string]any{
						"type":        "array",
						"description": "Ordered multi-hunk edits applied atomically in a single file pass.",
						"items": map[string]any{
							"type": "object",
							"properties": map[string]any{
								"target":         map[string]any{"type": "string"},
								"replacement":    map[string]any{"type": "string"},
								"allow_multiple": map[string]any{"type": "boolean"},
							},
							"required": []string{"target", "replacement"},
						},
					},
				},
				"required": []string{"path"},
			},
		},
		{
			Name:        "srv_transfer",
			Description: "Binary-safe HTTP/2 streaming upload or download of a single file (ELF binaries, .so libraries, PNG screenshots, archives up to 16 GiB) between local disk and SRV server. Automatically skips unchanged files via SHA-256 check (0 bytes transferred) and preserves executable permissions.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"direction": map[string]any{
						"type":        "string",
						"enum":        []string{"upload", "download"},
						"description": "Transfer direction: upload (local -> remote) or download (remote -> local).",
					},
					"local_path": map[string]any{
						"type":        "string",
						"description": "Local file path.",
					},
					"remote_path": map[string]any{
						"type":        "string",
						"description": "Remote file path on the SRV server.",
					},
					"mode": map[string]any{
						"type":        "string",
						"description": "Optional octal permission mode on upload (e.g. \"0755\").",
					},
				},
				"required": []string{"direction", "local_path", "remote_path"},
			},
		},
		{
			Name:        "srv_sync",
			Description: "High-speed parallel HTTP/2 directory delta synchronization (push local -> remote, or pull remote -> local) with SHA-256 skip for unchanged files, exclude patterns, executable bit preservation, and optional extraneous file deletion.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"direction": map[string]any{
						"type":        "string",
						"enum":        []string{"push", "pull"},
						"description": "Sync direction: push (local_dir -> remote_dir) or pull (remote_dir -> local_dir).",
					},
					"local_dir": map[string]any{
						"type":        "string",
						"description": "Local directory path.",
					},
					"remote_dir": map[string]any{
						"type":        "string",
						"description": "Remote directory path.",
					},
					"delete": map[string]any{
						"type":        "boolean",
						"description": "Delete files at destination that do not exist at source (default false).",
					},
					"excludes": map[string]any{
						"type":        "array",
						"items":       map[string]any{"type": "string"},
						"description": "Optional exclude patterns or directory names (e.g. [\"target\", \"*.log\"]).",
					},
					"concurrency": map[string]any{
						"type":        "integer",
						"description": "Number of concurrent HTTP/2 worker streams (default 12, max 32).",
					},
				},
				"required": []string{"direction", "local_dir", "remote_dir"},
			},
		},
		{
			Name:        "srv_session_ctl",
			Description: "Manage an existing SRV session lifecycle: close/kill, restart, switch to shell, rename, resize PTY, share, or unshare.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"session": map[string]any{
						"type":        "string",
						"description": "Explicit session ID, prefix, or exact session name to control (required; \"active\" is disallowed on destructive close/restart).",
					},
					"action": map[string]any{
						"type":        "string",
						"enum":        []string{"close", "kill", "restart", "shell", "redraw", "rename", "resize", "share", "unshare"},
						"description": "Lifecycle operation to perform.",
					},
					"name": map[string]any{
						"type":        "string",
						"description": "New session name when action is \"rename\".",
					},
					"cols": map[string]any{
						"type":        "integer",
						"description": "PTY columns (20-240) when action is \"resize\".",
					},
					"rows": map[string]any{
						"type":        "integer",
						"description": "PTY rows (6-240) when action is \"resize\".",
					},
				},
				"required": []string{"session", "action"},
			},
		},
		{
			Name:        "srv_ask",
			Description: "Send a prompt to a live remote agent or shell session inside SRV and wait for its reply. Supports done_marker for 0ms instant completion on shell commands, and structured transcript reading for Antigravity (agy) and Claude Code sessions.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional when only one node server is configured or when using active session).",
					},
					"session": map[string]any{
						"type":        "string",
						"description": "Target session ID, ID prefix, session name substring, or \"active\" (default: \"active\").",
					},
					"prompt": map[string]any{
						"type":        "string",
						"description": "Prompt text to send to the remote agent or shell.",
					},
					"wait": map[string]any{
						"type":        "boolean",
						"description": "Wait for the reply before returning (default true). Set false for fire-and-forget.",
					},
					"timeout_sec": map[string]any{
						"type":        "integer",
						"description": "Max seconds to wait for completion (default 120, max 600).",
					},
					"idle_ms": map[string]any{
						"type":        "integer",
						"description": "Milliseconds of PTY silence to confirm turn completion (min 15, default 2200 for chat agents).",
					},
					"done_marker": map[string]any{
						"type":        "string",
						"description": "Optional sentinel token: returns with 0ms idle wait the instant this marker appears in terminal output.",
					},
					"max_hops": map[string]any{
						"type":        "integer",
						"description": "Anti-loop hop budget (default 3, max 10).",
					},
				},
				"required": []string{"prompt"},
			},
		},
		{
			Name:        "srv_read",
			Description: "Read clean recent output and structured transcript messages (for agy/claude) from a live SRV session without sending any input.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"session": map[string]any{
						"type":        "string",
						"description": "Target session ID, prefix, name substring, or \"active\".",
					},
					"lines": map[string]any{
						"type":        "integer",
						"description": "Number of clean terminal lines to return (default 200, max 2000).",
					},
					"messages": map[string]any{
						"type":        "integer",
						"description": "Number of recent structured transcript messages to include when available (default 12).",
					},
					"source": map[string]any{
						"type":        "string",
						"enum":        []string{"auto", "transcript", "terminal"},
						"description": "Output source preference (default auto).",
					},
				},
			},
		},
		{
			Name:        "srv_send",
			Description: "Send a control key (e.g. Enter, Esc, Ctrl+C, Tab, Up, Down, y, n) or raw/pasted text to a live SRV session. Useful to approve a prompt or interrupt a running command.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"session": map[string]any{
						"type":        "string",
						"description": "Target session ID, prefix, name substring, or \"active\".",
					},
					"key": map[string]any{
						"type":        "string",
						"description": "Special key to send: Enter, Esc, Ctrl+C, Tab, Shift+Tab, Backspace, Up, Down, Left, Right, y, n.",
					},
					"text": map[string]any{
						"type":        "string",
						"description": "Text to paste/send when key is not set.",
					},
					"raw": map[string]any{
						"type":        "boolean",
						"description": "Send text as raw bytes instead of bracketed paste (default false).",
					},
				},
			},
		},
		{
			Name:        "srv_new_session",
			Description: "Launch a new remote agent (agy, claude, codex, opencode, gemini, shell, etc.) in a directory on an SRV server.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"agent": map[string]any{
						"type":        "string",
						"description": "Agent ID to launch: agy, claude, codex, opencode, gemini, shell, etc. (default agy).",
					},
					"dir": map[string]any{
						"type":        "string",
						"description": "Remote working directory (default ~).",
					},
					"name": map[string]any{
						"type":        "string",
						"description": "Optional human-readable session name.",
					},
				},
			},
		},
		{
			Name:        "srv_files",
			Description: "Authenticated SRV file Swiss-Army tool: list directory entries, read text files (with optional start_line/end_line or byte offset/limit), write, surgical edit, stat/hash (SHA-256), mkdir, delete, rename, binary upload/download, and directory sync_push/sync_pull.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"action": map[string]any{
						"type":        "string",
						"enum":        []string{"list", "read", "write", "edit", "stat", "hash", "mkdir", "delete", "rename", "upload", "download", "sync_push", "sync_pull"},
						"description": "File operation to perform.",
					},
					"path": map[string]any{
						"type":        "string",
						"description": "Remote file or directory path.",
					},
					"local_path": map[string]any{
						"type":        "string",
						"description": "Local file or directory path (for upload, download, sync_push, sync_pull).",
					},
					"to_path": map[string]any{
						"type":        "string",
						"description": "Destination remote path when action is \"rename\".",
					},
					"content": map[string]any{
						"type":        "string",
						"description": "Full file content when action is \"write\".",
					},
					"target": map[string]any{
						"type":        "string",
						"description": "Exact substring to replace when action is \"edit\".",
					},
					"replacement": map[string]any{
						"type":        "string",
						"description": "Replacement text when action is \"edit\".",
					},
					"allow_multiple": map[string]any{
						"type":        "boolean",
						"description": "Allow replacing multiple occurrences when action is \"edit\".",
					},
					"start_line": map[string]any{
						"type":        "integer",
						"description": "Optional 1-based start line when action is \"read\".",
					},
					"end_line": map[string]any{
						"type":        "integer",
						"description": "Optional 1-based inclusive end line when action is \"read\".",
					},
					"offset": map[string]any{
						"type":        "integer",
						"description": "Optional byte offset when action is \"read\".",
					},
					"limit": map[string]any{
						"type":        "integer",
						"description": "Optional byte limit (up to 2 MiB) when action is \"read\".",
					},
					"recursive": map[string]any{
						"type":        "boolean",
						"description": "Recursive deletion when action is \"delete\" or Extraneous delete on sync.",
					},
					"hidden": map[string]any{
						"type":        "boolean",
						"description": "Include dotfiles when action is \"list\".",
					},
				},
				"required": []string{"action", "path"},
			},
		},
	}
}

func toolError(msg string) toolCallResult {
	return toolCallResult{
		Content: []toolContent{{Type: "text", Text: "Error: " + msg}},
		IsError: true,
	}
}

func toolJSON(v any) toolCallResult {
	b, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return toolError(err.Error())
	}
	return toolCallResult{
		Content: []toolContent{{Type: "text", Text: string(b)}},
	}
}

func (s *Server) loadNodes() ([]config.Server, error) {
	path := s.cfgPath
	if path == "" {
		path = config.DefaultPath()
	}
	cfg, err := config.Load(path)
	if err != nil {
		return nil, fmt.Errorf("failed to load srv config (%s): %w", path, err)
	}
	var nodes []config.Server
	for _, srv := range cfg.Servers {
		if srv.IsNode() {
			nodes = append(nodes, srv)
		}
	}
	if len(nodes) == 0 {
		return nil, fmt.Errorf("no SRV node servers configured in %s (run `srv add-server user@host` or `srv join <link>`)", path)
	}
	return nodes, nil
}

func (s *Server) resolveHost(requested string, useActiveHint bool) (config.Server, error) {
	nodes, err := s.loadNodes()
	if err != nil {
		return config.Server{}, err
	}
	target := strings.TrimSpace(requested)
	if target == "" && useActiveHint {
		if hint := s.activeHint(); hint != nil && hint.Host != "" {
			target = hint.Host
		}
	}
	if target == "" {
		target = strings.TrimSpace(s.defaultHost)
	}
	if target != "" {
		for _, n := range nodes {
			if strings.EqualFold(n.Host, target) {
				return n, nil
			}
		}
		var names []string
		for _, n := range nodes {
			names = append(names, n.Host)
		}
		return config.Server{}, fmt.Errorf("unknown SRV host %q; configured node hosts: %s", target, strings.Join(names, ", "))
	}
	if len(nodes) == 1 {
		return nodes[0], nil
	}
	var names []string
	for _, n := range nodes {
		names = append(names, n.Host)
	}
	return config.Server{}, fmt.Errorf("multiple SRV hosts configured (%s); specify the \"host\" argument", strings.Join(names, ", "))
}

func (s *Server) resolveSession(ctx context.Context, srv config.Server, cli clientAPI, selector string) (sessionwire.Info, error) {
	rows, err := cli.ListSessions(ctx, false)
	if err != nil {
		return sessionwire.Info{}, err
	}
	if len(rows) == 0 {
		return sessionwire.Info{}, fmt.Errorf("no sessions running on host %q (use srv_new_session to start one)", srv.Host)
	}
	sel := strings.TrimSpace(selector)
	if sel == "" || strings.EqualFold(sel, "active") || strings.EqualFold(sel, "latest") {
		if hint := s.activeHint(); hint != nil && (hint.Host == "" || strings.EqualFold(hint.Host, srv.Host)) {
			for _, r := range rows {
				if r.ID == hint.SessionID && !r.Exited {
					return r, nil
				}
			}
		}
		var alive []sessionwire.Info
		for _, r := range rows {
			if !r.Exited && r.Name != "__srv_exec_runner__" {
				alive = append(alive, r)
			}
		}
		if len(alive) == 0 {
			alive = rows
		}
		sort.Slice(alive, func(i, j int) bool {
			iShell := strings.EqualFold(alive[i].Agent, "shell")
			jShell := strings.EqualFold(alive[j].Agent, "shell")
			if iShell != jShell {
				return !iShell
			}
			return alive[i].Updated > alive[j].Updated
		})
		return alive[0], nil
	}

	for _, r := range rows {
		if r.ID == sel {
			return r, nil
		}
	}
	low := strings.ToLower(sel)
	var prefixMatches []sessionwire.Info
	for _, r := range rows {
		if strings.HasPrefix(strings.ToLower(r.ID), low) {
			prefixMatches = append(prefixMatches, r)
		}
	}
	if len(prefixMatches) == 1 {
		return prefixMatches[0], nil
	}
	var exactName []sessionwire.Info
	var fuzzy []sessionwire.Info
	for _, r := range rows {
		if strings.EqualFold(strings.TrimSpace(r.Name), sel) {
			exactName = append(exactName, r)
			continue
		}
		haystack := strings.ToLower(r.Name + " " + r.Agent + " " + r.Dir)
		if strings.Contains(haystack, low) {
			fuzzy = append(fuzzy, r)
		}
	}
	if len(exactName) == 1 {
		return exactName[0], nil
	}
	if len(fuzzy) == 1 {
		return fuzzy[0], nil
	}

	matches := prefixMatches
	if len(matches) == 0 {
		matches = exactName
	}
	if len(matches) == 0 {
		matches = fuzzy
	}
	if len(matches) > 1 {
		var desc []string
		for _, m := range matches {
			desc = append(desc, fmt.Sprintf("%s (%s · %s · %s)", m.ID[:min(8, len(m.ID))], m.Name, m.Agent, m.Dir))
		}
		return sessionwire.Info{}, fmt.Errorf("ambiguous session selector %q matched %d sessions: %s", sel, len(matches), strings.Join(desc, "; "))
	}
	return sessionwire.Info{}, fmt.Errorf("session %q not found on host %q (call srv_sessions to see live IDs)", sel, srv.Host)
}

func normalizeQuickKey(raw string) (string, bool) {
	switch strings.ToLower(strings.TrimSpace(raw)) {
	case "enter", "return", "cr":
		return "Enter", true
	case "esc", "escape":
		return "Esc", true
	case "ctrl+c", "ctrl-c", "c-c", "sigint":
		return "Ctrl+C", true
	case "tab":
		return "Tab", true
	case "shift+tab", "shift-tab", "s-tab", "⇧tab":
		return "⇧Tab", true
	case "backspace", "bs":
		return "Backspace", true
	case "up", "↑":
		return "↑", true
	case "down", "↓":
		return "↓", true
	case "right", "→":
		return "→", true
	case "left", "←":
		return "←", true
	case "y":
		return "y", true
	case "n":
		return "n", true
	default:
		return "", false
	}
}

func (s *Server) callTool(ctx context.Context, name string, rawArgs json.RawMessage) toolCallResult {
	if len(rawArgs) == 0 {
		rawArgs = json.RawMessage("{}")
	}
	switch name {
	case "srv_hosts":
		nodes, err := s.loadNodes()
		if err != nil {
			return toolError(err.Error())
		}
		type hostView struct {
			Host   string `json:"host"`
			URL    string `json:"url"`
			Dir    string `json:"dir,omitempty"`
			Group  string `json:"group,omitempty"`
			Active bool   `json:"active_desktop_host,omitempty"`
		}
		hint := s.activeHint()
		out := make([]hostView, 0, len(nodes))
		for _, n := range nodes {
			out = append(out, hostView{
				Host:   n.Host,
				URL:    n.URL,
				Dir:    n.Dir,
				Group:  n.Group,
				Active: hint != nil && strings.EqualFold(hint.Host, n.Host),
			})
		}
		return toolJSON(map[string]any{
			"hosts":          out,
			"active_session": hint,
		})

	case "srv_sessions":
		var args struct {
			Host    string `json:"host"`
			Preview *bool  `json:"preview"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		preview := true
		if args.Preview != nil {
			preview = *args.Preview
		}
		var targets []config.Server
		if strings.TrimSpace(args.Host) != "" {
			srv, err := s.resolveHost(args.Host, false)
			if err != nil {
				return toolError(err.Error())
			}
			targets = []config.Server{srv}
		} else {
			nodes, err := s.loadNodes()
			if err != nil {
				return toolError(err.Error())
			}
			targets = nodes
		}

		type sessionRow struct {
			Host     string   `json:"host"`
			ID       string   `json:"id"`
			Name     string   `json:"name,omitempty"`
			Agent    string   `json:"agent"`
			Dir      string   `json:"dir"`
			Worker   string   `json:"worker,omitempty"`
			Exited   bool     `json:"exited"`
			Waiting  bool     `json:"waiting"`
			Updated  int64    `json:"updated"`
			Preview  []string `json:"preview,omitempty"`
			IsActive bool     `json:"active_desktop_tab,omitempty"`
		}
		hint := s.activeHint()
		var rows []sessionRow
		var errs []string
		for _, n := range targets {
			callCtx, cancel := context.WithTimeout(ctx, 12*time.Second)
			list, err := s.clientFor(n.URL, n.Token).ListSessions(callCtx, preview)
			cancel()
			if err != nil {
				errs = append(errs, fmt.Sprintf("%s: %v", n.Host, err))
				continue
			}
			for _, r := range list {
				if r.Name == "__srv_exec_runner__" {
					continue
				}
				rows = append(rows, sessionRow{
					Host:     n.Host,
					ID:       r.ID,
					Name:     r.Name,
					Agent:    r.Agent,
					Dir:      r.Dir,
					Worker:   r.Worker,
					Exited:   r.Exited,
					Waiting:  r.Waiting,
					Updated:  r.Updated,
					Preview:  r.Preview,
					IsActive: hint != nil && hint.SessionID == r.ID && (hint.Host == "" || strings.EqualFold(hint.Host, n.Host)),
				})
			}
		}
		if len(rows) == 0 && len(errs) > 0 {
			return toolError(strings.Join(errs, "; "))
		}
		return toolJSON(map[string]any{
			"sessions": rows,
			"errors":   errs,
		})

	case "srv_exec":
		var args struct {
			Host string `json:"host"`
			nodeclient.ExecRequest
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		timeoutSec := args.TimeoutSec
		if timeoutSec <= 0 {
			timeoutSec = 180
		}
		callCtx, cancel := context.WithTimeout(ctx, time.Duration(timeoutSec+20)*time.Second)
		defer cancel()
		res, err := s.clientFor(srv.URL, srv.Token).Exec(callCtx, args.ExecRequest)
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(res)

	case "srv_edit":
		var args struct {
			Host string `json:"host"`
			nodeclient.EditFileRequest
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		callCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
		defer cancel()
		res, err := s.clientFor(srv.URL, srv.Token).EditFile(callCtx, args.EditFileRequest)
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(res)

	case "srv_transfer":
		var args struct {
			Host       string `json:"host"`
			Direction  string `json:"direction"`
			LocalPath  string `json:"local_path"`
			RemotePath string `json:"remote_path"`
			Mode       string `json:"mode"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)
		callCtx, cancel := context.WithTimeout(ctx, 10*time.Minute)
		defer cancel()
		switch strings.ToLower(strings.TrimSpace(args.Direction)) {
		case "upload", "push":
			res, err := cli.UploadFromLocal(callCtx, args.LocalPath, args.RemotePath, args.Mode)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "download", "pull":
			res, err := cli.DownloadToLocal(callCtx, args.RemotePath, args.LocalPath)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		default:
			return toolError(`direction must be "upload" or "download"`)
		}

	case "srv_sync":
		var args struct {
			Host string `json:"host"`
			nodeclient.SyncRequest
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		callCtx, cancel := context.WithTimeout(ctx, 20*time.Minute)
		defer cancel()
		res, err := s.clientFor(srv.URL, srv.Token).SyncDir(callCtx, args.SyncRequest)
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(res)

	case "srv_session_ctl":
		var args struct {
			Host    string `json:"host"`
			Session string `json:"session"`
			Action  string `json:"action"`
			Name    string `json:"name"`
			Cols    int    `json:"cols"`
			Rows    int    `json:"rows"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		sel := strings.TrimSpace(args.Session)
		act := strings.ToLower(strings.TrimSpace(args.Action))
		if sel == "" {
			return toolError("explicit session ID or name is required")
		}
		if (act == "close" || act == "kill" || act == "restart") && (strings.EqualFold(sel, "active") || strings.EqualFold(sel, "latest")) {
			return toolError("refusing destructive " + act + " on implicit \"active\" selector; pass an explicit session ID or name")
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)
		callCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		sess, err := s.resolveSession(callCtx, srv, cli, sel)
		if err != nil {
			return toolError(err.Error())
		}
		switch act {
		case "close", "kill", "restart", "shell", "redraw", "share", "unshare":
			if err := cli.ChangeSession(callCtx, sess.ID, act); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"host": srv.Host, "session_id": sess.ID, "action": act, "ok": true})
		case "rename":
			if err := cli.RenameSession(callCtx, sess.ID, args.Name); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"host": srv.Host, "session_id": sess.ID, "name": args.Name, "ok": true})
		case "resize":
			if err := cli.ResizeSession(callCtx, sess.ID, ptyio.Size{Cols: args.Cols, Rows: args.Rows}); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"host": srv.Host, "session_id": sess.ID, "cols": args.Cols, "rows": args.Rows, "ok": true})
		default:
			return toolError("unsupported session action: " + act)
		}

	case "srv_ask":
		var args struct {
			Host       string `json:"host"`
			Session    string `json:"session"`
			Prompt     string `json:"prompt"`
			Wait       *bool  `json:"wait"`
			TimeoutSec int    `json:"timeout_sec"`
			IdleMs     int    `json:"idle_ms"`
			DoneMarker string `json:"done_marker"`
			MaxHops    int    `json:"max_hops"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		if strings.TrimSpace(args.Prompt) == "" {
			return toolError("prompt is required")
		}
		maxHops := args.MaxHops
		if maxHops <= 0 {
			maxHops = s.maxHops
		}
		if maxHops > 10 {
			maxHops = 10
		}
		if s.baseHop >= maxHops {
			return toolError(fmt.Sprintf("agent hop limit reached locally (hop %d >= max_hops %d)", s.baseHop, maxHops))
		}

		useHint := args.Session == "" || strings.EqualFold(args.Session, "active")
		srv, err := s.resolveHost(args.Host, useHint)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)

		lookupCtx, lookupCancel := context.WithTimeout(ctx, 12*time.Second)
		sess, err := s.resolveSession(lookupCtx, srv, cli, args.Session)
		lookupCancel()
		if err != nil {
			return toolError(err.Error())
		}

		timeoutSec := args.TimeoutSec
		if timeoutSec <= 0 {
			timeoutSec = 120
		}
		if timeoutSec > 600 {
			timeoutSec = 600
		}
		askCtx, askCancel := context.WithTimeout(ctx, time.Duration(timeoutSec+20)*time.Second)
		defer askCancel()

		resp, err := cli.AskSession(askCtx, sess.ID, nodeclient.AskRequest{
			Prompt:     args.Prompt,
			Wait:       args.Wait,
			TimeoutSec: timeoutSec,
			IdleMs:     args.IdleMs,
			DoneMarker: args.DoneMarker,
			MaxHops:    maxHops,
			Hop:        s.baseHop,
		}, s.baseHop)
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(map[string]any{
			"host":            srv.Host,
			"session_id":      resp.ID,
			"name":            resp.Name,
			"agent":           resp.Agent,
			"dir":             resp.Dir,
			"status":          resp.Status,
			"source":          resp.Source,
			"conversation_id": resp.ConversationID,
			"reply":           resp.Reply,
			"waiting":         resp.Waiting,
			"exited":          resp.Exited,
			"busy":            resp.Busy,
			"hop":             resp.Hop,
			"elapsed_ms":      resp.ElapsedMs,
			"tail":            resp.Tail,
		})

	case "srv_read":
		var args struct {
			Host     string `json:"host"`
			Session  string `json:"session"`
			Lines    int    `json:"lines"`
			Messages int    `json:"messages"`
			Source   string `json:"source"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		useHint := args.Session == "" || strings.EqualFold(args.Session, "active")
		srv, err := s.resolveHost(args.Host, useHint)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)
		callCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		sess, err := s.resolveSession(callCtx, srv, cli, args.Session)
		if err != nil {
			return toolError(err.Error())
		}
		out, err := cli.SessionOutput(callCtx, sess.ID, args.Lines, args.Messages, args.Source)
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(map[string]any{
			"host":   srv.Host,
			"output": out,
		})

	case "srv_send":
		var args struct {
			Host    string `json:"host"`
			Session string `json:"session"`
			Key     string `json:"key"`
			Text    string `json:"text"`
			Raw     bool   `json:"raw"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		if args.Key == "" && args.Text == "" {
			return toolError("either \"key\" or \"text\" is required")
		}
		useHint := args.Session == "" || strings.EqualFold(args.Session, "active")
		srv, err := s.resolveHost(args.Host, useHint)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)
		callCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		sess, err := s.resolveSession(callCtx, srv, cli, args.Session)
		if err != nil {
			return toolError(err.Error())
		}
		if args.Key != "" {
			norm, ok := normalizeQuickKey(args.Key)
			if !ok {
				return toolError(fmt.Sprintf("unsupported key %q (supported: Enter, Esc, Ctrl+C, Tab, Shift+Tab, Backspace, Up, Down, Left, Right, y, n)", args.Key))
			}
			if err := cli.SendInput(callCtx, sess.ID, "key", norm, ""); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"host": srv.Host, "session_id": sess.ID, "sent_key": norm})
		}
		inType := "paste"
		if args.Raw {
			inType = "raw"
		}
		if err := cli.SendInput(callCtx, sess.ID, inType, args.Text, ""); err != nil {
			return toolError(err.Error())
		}
		return toolJSON(map[string]any{"host": srv.Host, "session_id": sess.ID, "sent_type": inType, "bytes": len(args.Text)})

	case "srv_new_session":
		var args struct {
			Host  string `json:"host"`
			Agent string `json:"agent"`
			Dir   string `json:"dir"`
			Name  string `json:"name"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		agent := strings.TrimSpace(args.Agent)
		if agent == "" {
			agent = "agy"
		}
		dir := strings.TrimSpace(args.Dir)
		if dir == "" {
			dir = "~"
		}
		cli := s.clientFor(srv.URL, srv.Token)
		callCtx, cancel := context.WithTimeout(ctx, 20*time.Second)
		defer cancel()
		info, err := cli.CreateSession(callCtx, nodeclient.CreateRequest{
			Host:  "local",
			Dir:   dir,
			Agent: agent,
			Name:  strings.TrimSpace(args.Name),
			Cols:  120,
			Rows:  40,
		})
		if err != nil {
			return toolError(err.Error())
		}
		return toolJSON(map[string]any{
			"host":       srv.Host,
			"session_id": info.ID,
			"name":       info.Name,
			"agent":      info.Agent,
			"dir":        info.Dir,
		})

	case "srv_files":
		var args struct {
			Host            string                `json:"host"`
			Action          string                `json:"action"`
			Path            string                `json:"path"`
			LocalPath       string                `json:"local_path"`
			ToPath          string                `json:"to_path"`
			Content         string                `json:"content"`
			Target          string                `json:"target"`
			Replacement     string                `json:"replacement"`
			AllowMultiple   bool                  `json:"allow_multiple"`
			Edits           []nodeclient.EditHunk `json:"edits"`
			ExpectedModTime int64                 `json:"expected_mod_time"`
			Offset          int64                 `json:"offset"`
			Limit           int64                 `json:"limit"`
			StartLine       int                   `json:"start_line"`
			EndLine         int                   `json:"end_line"`
			Recursive       bool                  `json:"recursive"`
			Hidden          bool                  `json:"hidden"`
			Mode            string                `json:"mode"`
			Excludes        []string              `json:"excludes"`
		}
		if err := json.Unmarshal(rawArgs, &args); err != nil {
			return toolError("invalid arguments: " + err.Error())
		}
		if strings.TrimSpace(args.Path) == "" {
			return toolError("path is required")
		}
		srv, err := s.resolveHost(args.Host, false)
		if err != nil {
			return toolError(err.Error())
		}
		cli := s.clientFor(srv.URL, srv.Token)
		act := strings.ToLower(strings.TrimSpace(args.Action))
		timeout := 30 * time.Second
		if act == "upload" || act == "download" || act == "sync_push" || act == "sync_pull" {
			timeout = 15 * time.Minute
		}
		callCtx, cancel := context.WithTimeout(ctx, timeout)
		defer cancel()

		switch act {
		case "list":
			res, err := cli.ListFiles(callCtx, args.Path, args.Hidden)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "read":
			res, err := cli.ReadFileRange(callCtx, args.Path, nodeclient.ReadFileOptions{
				Offset:    args.Offset,
				Limit:     args.Limit,
				StartLine: args.StartLine,
				EndLine:   args.EndLine,
			})
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "write":
			res, err := cli.WriteFile(callCtx, args.Path, args.Content, args.ExpectedModTime)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "edit":
			res, err := cli.EditFile(callCtx, nodeclient.EditFileRequest{
				Path:            args.Path,
				Target:          args.Target,
				Replacement:     args.Replacement,
				AllowMultiple:   args.AllowMultiple,
				Edits:           args.Edits,
				ExpectedModTime: args.ExpectedModTime,
			})
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "stat", "hash":
			res, err := cli.HashFile(callCtx, args.Path)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "mkdir":
			if err := cli.Mkdir(callCtx, args.Path); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"path": args.Path, "ok": true})
		case "delete":
			if err := cli.DeleteFile(callCtx, args.Path, args.Recursive); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"path": args.Path, "deleted": true})
		case "rename":
			if err := cli.RenameFile(callCtx, args.Path, args.ToPath); err != nil {
				return toolError(err.Error())
			}
			return toolJSON(map[string]any{"from": args.Path, "to": args.ToPath, "ok": true})
		case "upload":
			res, err := cli.UploadFromLocal(callCtx, args.LocalPath, args.Path, args.Mode)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "download":
			res, err := cli.DownloadToLocal(callCtx, args.Path, args.LocalPath)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "sync_push", "sync_pull":
			dir := "push"
			if act == "sync_pull" {
				dir = "pull"
			}
			res, err := cli.SyncDir(callCtx, nodeclient.SyncRequest{
				Direction: dir,
				LocalDir:  args.LocalPath,
				RemoteDir: args.Path,
				Delete:    args.Recursive,
				Excludes:  args.Excludes,
			})
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		default:
			return toolError("unsupported srv_files action: " + act)
		}

	default:
		return toolError(fmt.Sprintf("unknown tool %q", name))
	}
}
