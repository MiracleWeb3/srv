package mcp

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/sessionwire"
)

type clientAPI interface {
	Catalog(ctx context.Context) (nodeclient.Catalog, error)
	ListSessions(ctx context.Context, preview bool) ([]sessionwire.Info, error)
	CreateSession(ctx context.Context, req nodeclient.CreateRequest) (sessionwire.Info, error)
	SendInput(ctx context.Context, id, inputType, text, idempotencyKey string) error
	SessionOutput(ctx context.Context, id string, lines, messages int, source string) (nodeclient.SessionOutput, error)
	AskSession(ctx context.Context, id string, req nodeclient.AskRequest, hop int) (nodeclient.AskResponse, error)
	ListFiles(ctx context.Context, dirPath string, showHidden bool) (nodeclient.FileListing, error)
	ReadFile(ctx context.Context, filePath string) (nodeclient.FilePreview, error)
	WriteFile(ctx context.Context, filePath, content string, expectedModTime int64) (nodeclient.FileWriteResult, error)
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
			Name:        "srv_ask",
			Description: "Send a prompt to a live remote agent or shell session inside SRV and wait for its reply. For Antigravity (agy) and Claude Code sessions, reads the clean structured transcript while keeping the conversation visible live in SRV Desktop. Pass session=\"active\" (or omit session) to target the active/latest session.",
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
						"description": "Milliseconds of PTY silence to confirm turn completion (default 2200).",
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
			Description: "List directory entries, read a text file (up to 256 KB preview), or write a text file on a remote SRV server via its authenticated files API.",
			InputSchema: map[string]any{
				"type": "object",
				"properties": map[string]any{
					"host": map[string]any{
						"type":        "string",
						"description": "SRV server alias (optional if only one node is configured).",
					},
					"action": map[string]any{
						"type":        "string",
						"enum":        []string{"list", "read", "write"},
						"description": "File operation to perform.",
					},
					"path": map[string]any{
						"type":        "string",
						"description": "Remote path (e.g. /root/srv or ~/project/file.go).",
					},
					"content": map[string]any{
						"type":        "string",
						"description": "Full file content when action is \"write\".",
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
		// Pick the most recently updated non-exited session (prefer non-shell agents).
		var alive []sessionwire.Info
		for _, r := range rows {
			if !r.Exited {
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

	// 1. Exact ID match.
	for _, r := range rows {
		if r.ID == sel {
			return r, nil
		}
	}
	// 2. Unique ID prefix match.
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
	// 3. Exact or substring match on name / agent / dir.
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

	case "srv_ask":
		var args struct {
			Host       string `json:"host"`
			Session    string `json:"session"`
			Prompt     string `json:"prompt"`
			Wait       *bool  `json:"wait"`
			TimeoutSec int    `json:"timeout_sec"`
			IdleMs     int    `json:"idle_ms"`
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
			Host    string `json:"host"`
			Action  string `json:"action"`
			Path    string `json:"path"`
			Content string `json:"content"`
			Hidden  bool   `json:"hidden"`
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
		callCtx, cancel := context.WithTimeout(ctx, 20*time.Second)
		defer cancel()

		switch strings.ToLower(strings.TrimSpace(args.Action)) {
		case "list":
			res, err := cli.ListFiles(callCtx, args.Path, args.Hidden)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "read":
			res, err := cli.ReadFile(callCtx, args.Path)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		case "write":
			res, err := cli.WriteFile(callCtx, args.Path, args.Content, 0)
			if err != nil {
				return toolError(err.Error())
			}
			return toolJSON(res)
		default:
			return toolError(errors.New("action must be list, read, or write").Error())
		}

	default:
		return toolError(fmt.Sprintf("unknown tool %q", name))
	}
}
