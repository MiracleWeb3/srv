package mcp

import (
	"bytes"
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

type fakeClient struct {
	sessions   []sessionwire.Info
	lastPrompt string
	lastHop    int
	lastKey    string
	lastInput  string
	lastOp     string
	lastCmd    string
}

func (f *fakeClient) Catalog(context.Context) (nodeclient.Catalog, error) {
	return nodeclient.Catalog{}, nil
}
func (f *fakeClient) ListSessions(context.Context, bool) ([]sessionwire.Info, error) {
	return f.sessions, nil
}
func (f *fakeClient) CreateSession(_ context.Context, req nodeclient.CreateRequest) (sessionwire.Info, error) {
	return sessionwire.Info{ID: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", Agent: req.Agent, Dir: req.Dir, Name: req.Name}, nil
}
func (f *fakeClient) ChangeSession(_ context.Context, _ string, op string) error {
	f.lastOp = op
	return nil
}
func (f *fakeClient) RenameSession(_ context.Context, _, _ string) error { return nil }
func (f *fakeClient) ResizeSession(_ context.Context, _ string, _ ptyio.Size) error {
	return nil
}
func (f *fakeClient) SendInput(_ context.Context, _ string, inputType, text, _ string) error {
	f.lastInput = inputType
	f.lastKey = text
	return nil
}
func (f *fakeClient) SessionOutput(_ context.Context, id string, _, _ int, _ string) (nodeclient.SessionOutput, error) {
	return nodeclient.SessionOutput{
		ID:        id,
		Agent:     "agy",
		Source:    "agy_transcript",
		LastReply: "Latest clean answer",
		Lines:     []string{"terminal tail"},
	}, nil
}
func (f *fakeClient) AskSession(_ context.Context, id string, req nodeclient.AskRequest, hop int) (nodeclient.AskResponse, error) {
	f.lastPrompt = req.Prompt
	f.lastHop = hop
	return nodeclient.AskResponse{
		ID:     id,
		Agent:  "agy",
		Status: "completed",
		Source: "agy_transcript",
		Reply:  "Reply to: " + req.Prompt,
		Hop:    hop + 1,
	}, nil
}
func (f *fakeClient) Exec(_ context.Context, req nodeclient.ExecRequest) (nodeclient.ExecResponse, error) {
	f.lastCmd = req.Cmd
	return nodeclient.ExecResponse{
		ExecItemResult: nodeclient.ExecItemResult{
			ExitCode:   0,
			Stdout:     "exec-ok\n",
			DurationUs: 750,
			DurationMs: 0.75,
		},
		TotalDurationUs: 750,
		Transport:       "direct_api_exec",
	}, nil
}
func (f *fakeClient) ListFiles(_ context.Context, dir string, _ bool) (nodeclient.FileListing, error) {
	return nodeclient.FileListing{Path: dir, Entries: []nodeclient.FileEntry{{Name: "README.md", Size: 42}}}, nil
}
func (f *fakeClient) ReadFileRange(_ context.Context, p string, opts nodeclient.ReadFileOptions) (nodeclient.FilePreview, error) {
	return nodeclient.FilePreview{Path: p, StartLine: opts.StartLine, EndLine: opts.EndLine, Content: "hello"}, nil
}
func (f *fakeClient) WriteFile(_ context.Context, p, c string, _ int64) (nodeclient.FileWriteResult, error) {
	return nodeclient.FileWriteResult{Path: p, Size: len(c)}, nil
}
func (f *fakeClient) EditFile(_ context.Context, req nodeclient.EditFileRequest) (nodeclient.EditFileResult, error) {
	return nodeclient.EditFileResult{Path: req.Path, Hunks: 1, Replacements: 1}, nil
}
func (f *fakeClient) HashFile(_ context.Context, p string) (nodeclient.FileHashInfo, error) {
	return nodeclient.FileHashInfo{Path: p, Size: 5, SHA256: "deadbeef"}, nil
}
func (f *fakeClient) Mkdir(context.Context, string) error              { return nil }
func (f *fakeClient) DeleteFile(context.Context, string, bool) error   { return nil }
func (f *fakeClient) RenameFile(context.Context, string, string) error { return nil }
func (f *fakeClient) DownloadToLocal(_ context.Context, r, l string) (nodeclient.TransferResult, error) {
	return nodeclient.TransferResult{RemotePath: r, LocalPath: l, Direction: "download", Size: 1024}, nil
}
func (f *fakeClient) UploadFromLocal(_ context.Context, l, r, _ string) (nodeclient.TransferResult, error) {
	return nodeclient.TransferResult{LocalPath: l, RemotePath: r, Direction: "upload", Size: 1024}, nil
}
func (f *fakeClient) SyncDir(_ context.Context, req nodeclient.SyncRequest) (nodeclient.SyncResult, error) {
	return nodeclient.SyncResult{Direction: req.Direction, LocalDir: req.LocalDir, RemoteDir: req.RemoteDir, Transferred: 3}, nil
}

func TestMCPStdioLifecycleAndTools(t *testing.T) {
	dir := t.TempDir()
	cfgPath := filepath.Join(dir, "config.yaml")
	cfgYAML := `servers:
  - host: prod
    color: "#89b4fa"
    url: https://srv.example.com
    token: secret-token
`
	if err := os.WriteFile(cfgPath, []byte(cfgYAML), 0o600); err != nil {
		t.Fatal(err)
	}
	hintPath := filepath.Join(dir, "active_session.json")
	if err := os.WriteFile(hintPath, []byte(`{"host":"prod","session_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}`), 0o600); err != nil {
		t.Fatal(err)
	}

	fake := &fakeClient{
		sessions: []sessionwire.Info{
			{ID: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", Name: "SRV Dev", Agent: "agy", Dir: "/root/srv", Updated: 200},
			{ID: "cccccccccccccccccccccccccccccccc", Name: "Shell", Agent: "shell", Dir: "/root", Updated: 300},
		},
	}

	srv := NewServer(Options{ConfigPath: cfgPath, MaxHops: 3, BaseHop: 1})
	srv.clientFor = func(string, string) clientAPI { return fake }

	msgs := []string{
		`{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}`,
		`{"jsonrpc":"2.0","method":"notifications/initialized"}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/list"}`,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"srv_ask","arguments":{"prompt":"build status?"}}}`,
		`{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"srv_send","arguments":{"session":"SRV Dev","key":"ctrl+c"}}}`,
		`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"srv_files","arguments":{"action":"read","path":"/root/srv/go.mod","start_line":1,"end_line":5}}}`,
		`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"srv_exec","arguments":{"cmd":"cargo test","dir":"/root/basement-bse"}}}`,
		`{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"srv_edit","arguments":{"path":"/root/a.rs","target":"old","replacement":"new"}}}`,
		`{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"srv_session_ctl","arguments":{"session":"Shell","action":"close"}}}`,
	}

	var out bytes.Buffer
	err := srv.ServeStdio(context.Background(), strings.NewReader(strings.Join(msgs, "\n")+"\n"), &out)
	if err != nil {
		t.Fatalf("ServeStdio: %v", err)
	}

	lines := strings.Split(strings.TrimSpace(out.String()), "\n")
	if len(lines) != 8 {
		t.Fatalf("expected 8 responses (notification produces none), got %d:\n%s", len(lines), out.String())
	}

	var initResp struct {
		Result struct {
			ProtocolVersion string `json:"protocolVersion"`
		} `json:"result"`
	}
	if err := json.Unmarshal([]byte(lines[0]), &initResp); err != nil || initResp.Result.ProtocolVersion != "2025-03-26" {
		t.Fatalf("unexpected initialize response: %s", lines[0])
	}

	var listResp struct {
		Result struct {
			Tools []toolDefinition `json:"tools"`
		} `json:"result"`
	}
	if err := json.Unmarshal([]byte(lines[1]), &listResp); err != nil || len(listResp.Result.Tools) != 12 {
		t.Fatalf("expected 12 Swiss-Army-Knife tools, got %d (%s)", len(listResp.Result.Tools), lines[1])
	}

	if fake.lastPrompt != "build status?" || fake.lastHop != 1 {
		t.Fatalf("unexpected ask call: prompt=%q hop=%d", fake.lastPrompt, fake.lastHop)
	}
	if fake.lastInput != "key" || fake.lastKey != "Ctrl+C" {
		t.Fatalf("unexpected srv_send: type=%q key=%q", fake.lastInput, fake.lastKey)
	}
	if fake.lastCmd != "cargo test" {
		t.Fatalf("unexpected srv_exec cmd=%q", fake.lastCmd)
	}
	if fake.lastOp != "close" {
		t.Fatalf("unexpected srv_session_ctl op=%q", fake.lastOp)
	}

	// Destructive session_ctl on implicit "active" must be rejected!
	refused := srv.callTool(context.Background(), "srv_session_ctl", json.RawMessage(`{"session":"active","action":"close"}`))
	if !refused.IsError {
		t.Fatalf("expected destructive active session_ctl to be refused, got %+v", refused)
	}

	loopSrv := NewServer(Options{ConfigPath: cfgPath, MaxHops: 2, BaseHop: 2})
	loopSrv.clientFor = func(string, string) clientAPI { return fake }
	res := loopSrv.callTool(context.Background(), "srv_ask", json.RawMessage(`{"prompt":"loop?"}`))
	if !res.IsError || !strings.Contains(res.Content[0].Text, "hop limit") {
		t.Fatalf("expected local hop limit error, got %+v", res)
	}
}

func TestMergeMCPConfigFilePreservesExistingServers(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "mcp_config.json")
	initial := `{
  "extraKey": true,
  "mcpServers": {
    "existing": {
      "command": "node",
      "args": ["server.js"]
    }
  }
}`
	if err := os.WriteFile(path, []byte(initial), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := MergeMCPConfigFile(path, "srv", buildMCPServerEntry("/usr/local/bin/srv", "prod", 4)); err != nil {
		t.Fatalf("MergeMCPConfigFile: %v", err)
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	var doc map[string]any
	if err := json.Unmarshal(raw, &doc); err != nil {
		t.Fatalf("unmarshal merged: %v", err)
	}
	if doc["extraKey"] != true {
		t.Fatalf("lost top-level key: %+v", doc)
	}
	servers := doc["mcpServers"].(map[string]any)
	if _, ok := servers["existing"]; !ok {
		t.Fatalf("lost existing mcp server: %+v", servers)
	}
	srvEntry := servers["srv"].(map[string]any)
	if srvEntry["command"] != "/usr/local/bin/srv" {
		t.Fatalf("unexpected srv command: %+v", srvEntry)
	}
}
