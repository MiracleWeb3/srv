//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestParseAgyTranscriptFileAndFullHydration(t *testing.T) {
	dir := t.TempDir()
	compact := filepath.Join(dir, "transcript.jsonl")
	full := filepath.Join(dir, "transcript_full.jsonl")

	// 1. Mid-turn (user sent message, tool calls running, no final reply yet) -> busy=true.
	midTurn := strings.Join([]string{
		`{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-14T23:00:00Z","content":"<USER_REQUEST>\ncheck status\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\ntime\n</ADDITIONAL_METADATA>"}`,
		`{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":""}`,
		`{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","content":"command output"}`,
	}, "\n") + "\n"
	if err := os.WriteFile(compact, []byte(midTurn), 0o600); err != nil {
		t.Fatal(err)
	}
	snap, err := parseAgyTranscriptFile(compact, full, "conv-1")
	if err != nil {
		t.Fatalf("parse mid-turn: %v", err)
	}
	if !snap.busy {
		t.Fatalf("expected busy=true during tool calls")
	}
	if len(snap.messages) != 1 || snap.messages[0].Role != "user" || snap.messages[0].Text != "check status" {
		t.Fatalf("unexpected user message: %+v", snap.messages)
	}

	// 2. Final truncated reply hydrated cleanly from transcript_full.jsonl -> busy=false.
	completed := midTurn + `{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"short preview...","truncated_fields":["content"]}` + "\n"
	if err := os.WriteFile(compact, []byte(completed), 0o600); err != nil {
		t.Fatal(err)
	}
	fullContent := `{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Full lossless markdown answer from remote agy."}` + "\n"
	if err := os.WriteFile(full, []byte(fullContent), 0o600); err != nil {
		t.Fatal(err)
	}
	snap, err = parseAgyTranscriptFile(compact, full, "conv-1")
	if err != nil {
		t.Fatalf("parse completed: %v", err)
	}
	if snap.busy {
		t.Fatalf("expected busy=false after final PLANNER_RESPONSE")
	}
	if snap.lastReply != "Full lossless markdown answer from remote agy." {
		t.Fatalf("expected hydrated full reply, got %q", snap.lastReply)
	}
	if snap.lastAssistantStep != 3 {
		t.Fatalf("expected lastAssistantStep=3, got %d", snap.lastAssistantStep)
	}
}

func TestParseClaudeTranscriptFile(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "session-abc.jsonl")
	raw := strings.Join([]string{
		`{"type":"user","timestamp":"2026-12-14T23:00:00Z","message":{"content":"fix the bug"}}`,
		`{"type":"assistant","timestamp":"2026-12-14T23:00:02Z","message":{"stop_reason":"tool_use","content":[{"type":"thinking","thinking":"hmm"},{"type":"tool_use","name":"Read"}]}}`,
		`{"type":"assistant","timestamp":"2026-12-14T23:00:05Z","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"Fixed in main.go."}]}}`,
		`{"type":"system","subtype":"stop_hook_summary"}`,
	}, "\n") + "\n"
	if err := os.WriteFile(path, []byte(raw), 0o600); err != nil {
		t.Fatal(err)
	}
	snap, err := parseClaudeTranscriptFile(path, "session-abc")
	if err != nil {
		t.Fatalf("parse claude: %v", err)
	}
	if snap.busy || !snap.stopConfirmed {
		t.Fatalf("expected busy=false stopConfirmed=true, got busy=%v stopConfirmed=%v", snap.busy, snap.stopConfirmed)
	}
	if snap.lastReply != "Fixed in main.go." {
		t.Fatalf("unexpected lastReply: %q", snap.lastReply)
	}
	if len(snap.messages) != 2 {
		t.Fatalf("expected 2 messages, got %d", len(snap.messages))
	}
}

func TestDiffTerminalLines(t *testing.T) {
	before := []string{"$ ready", "old line 1", "old line 2"}
	after := []string{"old line 1", "old line 2", "hello world", "ANSWER: 42", "$ ready"}
	got := diffTerminalLines(before, after, "hello world")
	if got != "ANSWER: 42\n$ ready" {
		t.Fatalf("unexpected diff: %q", got)
	}
}

func TestSessionOutputAndAskAPI(t *testing.T) {
	// Spawn a lightweight interactive PTY echo responder using python3 or sh.
	script := `import sys
sys.stdout.write("READY\n")
sys.stdout.flush()
for line in sys.stdin:
    clean = line.replace("\x1b[200~", "").replace("\x1b[201~", "").strip()
    if clean == "APPROVE":
        sys.stdout.write("Do you want to proceed? (y/n)\n")
        sys.stdout.flush()
    elif clean:
        sys.stdout.write("ECHO:" + clean + "\n")
        sys.stdout.flush()
`
	cmd := exec.Command("python3", "-u", "-c", script)
	sess, err := spawn(Launch{Host: "local", Dir: "/tmp", Agent: "testbot", Name: "bot", Cols: 100, Rows: 30}, cmd)
	if err != nil {
		t.Fatalf("spawn test pty: %v", err)
	}
	defer sess.terminate()

	// Wait briefly for READY banner.
	deadline := time.Now().Add(4 * time.Second)
	for time.Now().Before(deadline) {
		lines, _, _ := sess.cleanLines(50)
		if strings.Contains(strings.Join(lines, "\n"), "READY") {
			break
		}
		time.Sleep(30 * time.Millisecond)
	}

	h := &hub{sessions: map[string]*session{sess.info.ID: sess}}
	srv := &server{h: h, events: newEventHub(), failures: map[string]attempt{}, retire: make(chan struct{})}
	handler := srv.handler(true)

	// 1. GET /api/sessions/{id}/output
	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodGet, "/api/sessions/"+sess.info.ID+"/output?lines=50", nil)
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("output status %d: %s", rec.Code, rec.Body.String())
	}
	var out SessionOutput
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode output: %v", err)
	}
	if out.Source != "terminal" || !strings.Contains(strings.Join(out.Lines, "\n"), "READY") {
		t.Fatalf("unexpected output: %+v", out)
	}

	// 2. POST /api/sessions/{id}/ask with wait=true
	askBody, _ := json.Marshal(map[string]any{
		"prompt":      "ping-from-mcp",
		"wait":        true,
		"timeout_sec": 10,
		"idle_ms":     350,
		"max_hops":    3,
	})
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPost, "/api/sessions/"+sess.info.ID+"/ask", bytes.NewReader(askBody))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Srv-Hop", "1")
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("ask status %d: %s", rec.Code, rec.Body.String())
	}
	var askResp AskResponse
	if err := json.Unmarshal(rec.Body.Bytes(), &askResp); err != nil {
		t.Fatalf("decode ask: %v", err)
	}
	if askResp.Status != "completed" || !strings.Contains(askResp.Reply, "ECHO:ping-from-mcp") {
		t.Fatalf("unexpected ask response: %+v", askResp)
	}
	if askResp.Hop != 2 {
		t.Fatalf("expected incremented hop=2, got %d", askResp.Hop)
	}

	// 3. Anti-loop hop guard returns 429 when hop >= max_hops.
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPost, "/api/sessions/"+sess.info.ID+"/ask", bytes.NewReader(askBody))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Srv-Hop", "3")
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("expected 429 on hop limit, got %d: %s", rec.Code, rec.Body.String())
	}

	// 4. Waiting approval detection surfaces waiting_approval immediately.
	approveBody, _ := json.Marshal(map[string]any{
		"prompt":      "APPROVE",
		"wait":        true,
		"timeout_sec": 8,
		"idle_ms":     2000,
	})
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPost, "/api/sessions/"+sess.info.ID+"/ask", bytes.NewReader(approveBody))
	req.Header.Set("Content-Type", "application/json")
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("approve ask status %d: %s", rec.Code, rec.Body.String())
	}
	var waitResp AskResponse
	if err := json.Unmarshal(rec.Body.Bytes(), &waitResp); err != nil {
		t.Fatalf("decode approve resp: %v", err)
	}
	if waitResp.Status != "waiting_approval" || !waitResp.Waiting {
		t.Fatalf("expected waiting_approval, got %+v", waitResp)
	}

	// 5. Read-only viewer cannot POST /ask.
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPost, "/api/sessions/"+sess.info.ID+"/ask", bytes.NewReader(askBody))
	req = withViewer(req, viewer{role: "team", id: "worker1", policy: &GrantPolicy{ReadOnly: true}})
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("expected 404 for read-only viewer on /ask, got %d", rec.Code)
	}
}

func TestGatewayOutputAndAskRouting(t *testing.T) {
	const sid = "0123456789abcdef0123456789abcdef"
	var gotHop string
	var gotPath string

	workerTS := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotPath = r.URL.Path
		switch {
		case r.Method == http.MethodGet && r.URL.Path == "/api/session-access/"+sid:
			jsonOut(w, Info{ID: sid, Shared: true})
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions/"+sid+"/output":
			jsonOut(w, SessionOutput{ID: sid, Source: "agy_transcript", LastReply: "from-owner-worker"})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid+"/ask":
			gotHop = r.Header.Get("X-Srv-Hop")
			jsonOut(w, AskResponse{ID: sid, Status: "completed", Source: "agy_transcript", Reply: "gateway-ok", Hop: 2})
		default:
			http.NotFound(w, r)
		}
	}))
	defer workerTS.Close()

	u, _ := url.Parse(workerTS.URL)
	proxy := httputil.NewSingleHostReverseProxy(u)

	gw := &server{
		cfg:        settings{Domain: "srv.local", Path: "p", Key: strings.Repeat("k", 32), Signing: strings.Repeat("s", 32)},
		ownerProxy: proxy,
		events:     newEventHub(),
		failures:   map[string]attempt{},
		retire:     make(chan struct{}),
	}
	h := gw.handler(false)

	// 1. Owner GET /api/sessions/{id}/output passes through gateway to ownerProxy.
	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodGet, "https://srv.local/api/sessions/"+sid+"/output", nil)
	req.Host = "srv.local"
	req.Header.Set("Authorization", "Bearer "+gw.cfg.Key)
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), "from-owner-worker") {
		t.Fatalf("gateway output failed: %d %s (last path %s)", rec.Code, rec.Body.String(), gotPath)
	}

	// 2. Owner POST /api/sessions/{id}/ask preserves X-Srv-Hop through gateway.
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPost, "https://srv.local/api/sessions/"+sid+"/ask", strings.NewReader(`{"prompt":"hello"}`))
	req.Host = "srv.local"
	req.Header.Set("Authorization", "Bearer "+gw.cfg.Key)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Srv-Hop", "1")
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK || gotHop != "1" || !strings.Contains(rec.Body.String(), "gateway-ok") {
		t.Fatalf("gateway ask failed: %d hop=%q body=%s", rec.Code, gotHop, rec.Body.String())
	}
}
