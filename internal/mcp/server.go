package mcp

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"sync"
)

const (
	defaultProtocolVersion = "2024-11-05"
	serverName             = "srv-mcp"
	serverVersion          = "2.0.0"
)

// MCPInstructions returns the built-in system instructions advertised during MCP initialize.
func MCPInstructions() string {
	return "SRV Swiss-Army-Knife MCP: use srv_exec for fast zero-idle (<1ms server) command or parallel batch execution (use argv for direct execve without shell overhead). Use srv_edit for atomic multi-hunk search-and-replace edits on remote files. Use srv_transfer (binary upload/download with SHA-256 zero-copy skip) and srv_sync (12-way parallel HTTP/2 directory push/pull delta sync) instead of external ssh/scp/rsync. Use srv_files for list/read (supports start_line/end_line and offset/limit)/write/stat/mkdir/delete/rename. Use srv_hosts, srv_sessions, srv_new_session, srv_session_ctl (close/restart/rename/resize/share), srv_ask (supports done_marker for 0ms wait), srv_read, and srv_send for live interactive SRV Desktop sessions."
}

type rpcRequest struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id,omitempty"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params,omitempty"`
}

type rpcError struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
}

type rpcResponse struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Result  any             `json:"result,omitempty"`
	Error   *rpcError       `json:"error,omitempty"`
}

type toolDefinition struct {
	Name        string         `json:"name"`
	Description string         `json:"description"`
	InputSchema map[string]any `json:"inputSchema"`
}

type toolContent struct {
	Type string `json:"type"`
	Text string `json:"text"`
}

type toolCallResult struct {
	Content []toolContent `json:"content"`
	IsError bool          `json:"isError,omitempty"`
}

// Server exposes SRV servers, fast execution, binary sync, surgical edits, and live agent sessions
// over newline-delimited JSON-RPC 2.0 (Model Context Protocol stdio transport).
type Server struct {
	cfgPath     string
	defaultHost string
	maxHops     int
	baseHop     int
	writeMu     sync.Mutex
	clientFor   func(url, token string) clientAPI
}

// Options configures the MCP bridge server.
type Options struct {
	ConfigPath  string
	DefaultHost string
	MaxHops     int
	BaseHop     int
}

func NewServer(opts Options) *Server {
	maxHops := opts.MaxHops
	if maxHops <= 0 {
		maxHops = 3
	}
	if maxHops > 10 {
		maxHops = 10
	}
	baseHop := opts.BaseHop
	if baseHop < 0 {
		baseHop = 0
	}
	return &Server{
		cfgPath:     opts.ConfigPath,
		defaultHost: opts.DefaultHost,
		maxHops:     maxHops,
		baseHop:     baseHop,
		clientFor:   defaultClientFactory,
	}
}

func (s *Server) ServeStdio(ctx context.Context, in io.Reader, out io.Writer) error {
	if in == nil {
		in = os.Stdin
	}
	if out == nil {
		out = os.Stdout
	}
	reader := bufio.NewReaderSize(in, 256*1024)
	for {
		select {
		case <-ctx.Done():
			return nil
		default:
		}
		line, err := reader.ReadBytes('\n')
		trimmed := bytes.TrimSpace(line)
		if len(trimmed) > 0 {
			if resp := s.handleMessage(ctx, trimmed); resp != nil {
				if writeErr := s.writeResponse(out, resp); writeErr != nil {
					return writeErr
				}
			}
		}
		if err != nil {
			if errors.Is(err, io.EOF) {
				return nil
			}
			return err
		}
	}
}

func (s *Server) writeResponse(out io.Writer, resp *rpcResponse) error {
	data, err := json.Marshal(resp)
	if err != nil {
		return err
	}
	data = append(data, '\n')
	s.writeMu.Lock()
	defer s.writeMu.Unlock()
	_, err = out.Write(data)
	return err
}

func hasRPCID(raw json.RawMessage) bool {
	trimmed := bytes.TrimSpace(raw)
	return len(trimmed) > 0 && !bytes.Equal(trimmed, []byte("null"))
}

func (s *Server) handleMessage(ctx context.Context, raw []byte) *rpcResponse {
	var req rpcRequest
	if err := json.Unmarshal(raw, &req); err != nil {
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      json.RawMessage("null"),
			Error:   &rpcError{Code: -32700, Message: "parse error: " + err.Error()},
		}
	}
	if req.Method == "" {
		if !hasRPCID(req.ID) {
			return nil
		}
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Error:   &rpcError{Code: -32600, Message: "invalid request: missing method"},
		}
	}

	if !hasRPCID(req.ID) {
		return nil
	}

	switch req.Method {
	case "initialize":
		proto := defaultProtocolVersion
		var params struct {
			ProtocolVersion string `json:"protocolVersion"`
		}
		if len(req.Params) > 0 && json.Unmarshal(req.Params, &params) == nil {
			switch params.ProtocolVersion {
			case "2024-11-05", "2025-03-26", "2025-06-18":
				proto = params.ProtocolVersion
			}
		}
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Result: map[string]any{
				"protocolVersion": proto,
				"capabilities": map[string]any{
					"tools": map[string]any{"listChanged": false},
				},
				"serverInfo": map[string]string{
					"name":    serverName,
					"version": serverVersion,
				},
				"instructions": MCPInstructions(),
			},
		}

	case "ping":
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Result:  map[string]any{},
		}

	case "tools/list":
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Result: map[string]any{
				"tools": s.toolDefinitions(),
			},
		}

	case "tools/call":
		var params struct {
			Name      string          `json:"name"`
			Arguments json.RawMessage `json:"arguments"`
		}
		if err := json.Unmarshal(req.Params, &params); err != nil || params.Name == "" {
			return &rpcResponse{
				JSONRPC: "2.0",
				ID:      req.ID,
				Error:   &rpcError{Code: -32602, Message: "invalid tools/call params"},
			}
		}
		res := s.callTool(ctx, params.Name, params.Arguments)
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Result:  res,
		}

	default:
		return &rpcResponse{
			JSONRPC: "2.0",
			ID:      req.ID,
			Error:   &rpcError{Code: -32601, Message: fmt.Sprintf("method not found: %s", req.Method)},
		}
	}
}
