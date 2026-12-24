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
	serverVersion          = "3.0.0"
)

// MCPInstructions returns the built-in system instructions advertised during MCP initialize.
func MCPInstructions() string {
	return "SRV Swiss-Army-Knife MCP v3 (14 tools): use srv_fleet (or batch srv_new_session) to spawn N configured agent sessions in ONE parallel call with native model, effort, auto_trust, git worktrees, and initial prompts. Use srv_ask with wait: false for sub-10ms fire-and-forget or prompts: [...] for single-call batch dispatch (pass exact 32-hex ID to skip lookup). Use srv_sessions with compact: true / filter / state for <1KB structured status and srv_wait for zero-polling event-driven barriers. Use srv_exec (<1ms zero-idle commands & parallel batches), srv_edit (atomic server-side edits), srv_transfer (SHA-256 skip binary transfer), srv_sync (parallel HTTP/2 directory delta sync), srv_files, srv_session_ctl, srv_read, srv_send, and srv_hosts."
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
