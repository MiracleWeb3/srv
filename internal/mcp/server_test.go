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
	"srv.local/launcher/internal/sessionwire"
)

type fakeClient struct {
	sessions   []sessionwire.Info
	lastPrompt string
	lastHop    int
	lastKey    string
	lastInput  string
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
func (f *fakeClient) ListFiles(_ context.Context, dir string, _ bool) (nodeclient.FileListing, error) {
	return nodeclient.FileListing{Path: dir, Entries: []nodeclient.FileEntry{{Name: "README.md", Size: 42}}}, nil
}
func (f *fakeClient) ReadFile(_ context.Context, p string) (nodeclient.FilePreview, error) {
	return nodeclient.FilePreview{Path: p, Content: "hello"}, nil
}
func (f *fakeClient) WriteFile(_ context.Context, p, c string, _ int64) (nodeclient.FileWriteResult, error) {
	return nodeclient.FileWriteResult{Path: p, Size: len(c)}, nil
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
		`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"srv_files","arguments":{"action":"read","path":"/root/srv/go.mod"}}}`,
	}

	var out bytes.Buffer
	err := srv.ServeStdio(context.Background(), strings.NewReader(strings.Join(msgs, "\n")+"\n"), &out)
	if err != nil {
		t.Fatalf("ServeStdio: %v", err)
	}

	lines := strings.Split(strings.TrimSpace(out.String()), "\n")
	if len(lines) != 5 {
		t.Fatalf("expected 5 responses (notification produces none), got %d:\n%s", len(lines), out.String())
	}

	// Verify initialize response.
	var initResp struct {
		Result struct {
			ProtocolVersion string `json:"protocolVersion"`
		} `json:"result"`
	}
	if err := json.Unmarshal([]byte(lines[0]), &initResp); err != nil || initResp.Result.ProtocolVersion != "2025-03-26" {
		t.Fatalf("unexpected initialize response: %s", lines[0])
	}

	// Verify tools/list exposes all 7 tools.
	var listResp struct {
		Result struct {
			Tools []toolDefinition `json:"tools"`
		} `json:"result"`
	}
	if err := json.Unmarshal([]byte(lines[1]), &listResp); err != nil || len(listResp.Result.Tools) != 7 {
		t.Fatalf("expected 7 tools, got %d (%s)", len(listResp.Result.Tools), lines[1])
	}

	// Verify srv_ask routed to active_session.json hint ("aaa...") with hop=1.
	if fake.lastPrompt != "build status?" || fake.lastHop != 1 {
		t.Fatalf("unexpected ask call: prompt=%q hop=%d", fake.lastPrompt, fake.lastHop)
	}
	if !strings.Contains(lines[2], "Reply to: build status?") || !strings.Contains(lines[2], "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") {
		t.Fatalf("unexpected srv_ask response: %s", lines[2])
	}

	// Verify srv_send normalized ctrl+c -> Ctrl+C.
	if fake.lastInput != "key" || fake.lastKey != "Ctrl+C" {
		t.Fatalf("unexpected srv_send: type=%q key=%q", fake.lastInput, fake.lastKey)
	}

	// Verify local anti-loop hop guard triggers when baseHop >= max_hops.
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
