package nodeclient

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
)

func TestBridgeClientMethodsAndLegacyFallback(t *testing.T) {
	const sid = "0123456789abcdef0123456789abcdef"
	var gotHop string
	var gotIdemp string

	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer tok" {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch {
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions/"+sid+"/output":
			_ = json.NewEncoder(w).Encode(SessionOutput{
				ID:        sid,
				Agent:     "agy",
				Source:    "agy_transcript",
				LastReply: "Hello from server",
				Lines:     []string{"line 1"},
			})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid+"/ask":
			gotHop = r.Header.Get("X-Srv-Hop")
			gotIdemp = r.Header.Get("Idempotency-Key")
			_ = json.NewEncoder(w).Encode(AskResponse{
				ID:     sid,
				Status: "completed",
				Source: "agy_transcript",
				Reply:  "Done!",
				Hop:    2,
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/files":
			_ = json.NewEncoder(w).Encode(FileListing{
				Path:    "/root/srv",
				Entries: []FileEntry{{Name: "go.mod", Size: 120}},
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/files/preview":
			_ = json.NewEncoder(w).Encode(FilePreview{
				Path:    "/root/srv/go.mod",
				Content: "module srv.local/launcher\n",
			})
		case r.Method == http.MethodPost && r.URL.Path == "/api/files/write":
			_ = json.NewEncoder(w).Encode(FileWriteResult{
				Path: "/tmp/a.txt",
				Size: 5,
			})
		default:
			http.NotFound(w, r)
		}
	}))
	defer ts.Close()

	cli := New(ts.URL, "tok", ts.Client())
	ctx := context.Background()

	out, err := cli.SessionOutput(ctx, sid, 100, 10, "auto")
	if err != nil || out.LastReply != "Hello from server" {
		t.Fatalf("SessionOutput: err=%v out=%+v", err, out)
	}

	askResp, err := cli.AskSession(ctx, sid, AskRequest{Prompt: "hi", IdempotencyKey: sid}, 1)
	if err != nil || askResp.Reply != "Done!" || gotHop != "1" || gotIdemp != sid {
		t.Fatalf("AskSession: err=%v resp=%+v hop=%q idemp=%q", err, askResp, gotHop, gotIdemp)
	}

	listing, err := cli.ListFiles(ctx, "/root/srv", false)
	if err != nil || len(listing.Entries) != 1 || listing.Entries[0].Name != "go.mod" {
		t.Fatalf("ListFiles: err=%v listing=%+v", err, listing)
	}

	prev, err := cli.ReadFile(ctx, "/root/srv/go.mod")
	if err != nil || prev.Content != "module srv.local/launcher\n" {
		t.Fatalf("ReadFile: err=%v prev=%+v", err, prev)
	}

	wr, err := cli.WriteFile(ctx, "/tmp/a.txt", "hello", 0)
	if err != nil || wr.Size != 5 {
		t.Fatalf("WriteFile: err=%v wr=%+v", err, wr)
	}

	// Legacy fallback server (no /output or /ask endpoints -> falls back to ?preview=1 and /input).
	var gotInput string
	legacy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions":
			_ = json.NewEncoder(w).Encode([]map[string]any{{
				"id":      sid,
				"agent":   "agy",
				"preview": []string{"legacy line"},
			}})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid+"/input":
			var body struct {
				Type string `json:"type"`
				Text string `json:"text"`
			}
			_ = json.NewDecoder(r.Body).Decode(&body)
			gotInput = body.Type + ":" + body.Text
			w.WriteHeader(http.StatusNoContent)
		default:
			http.NotFound(w, r)
		}
	}))
	defer legacy.Close()

	lcli := New(legacy.URL, "tok", legacy.Client())
	lout, err := lcli.SessionOutput(ctx, sid, 50, 0, "auto")
	if err != nil || lout.Source != "legacy_preview" || len(lout.Lines) != 1 {
		t.Fatalf("legacy SessionOutput: err=%v out=%+v", err, lout)
	}
	lask, err := lcli.AskSession(ctx, sid, AskRequest{Prompt: "ping"}, 0)
	if err != nil || lask.Status != "sent" || gotInput != "prompt:ping" {
		t.Fatalf("legacy AskSession: err=%v resp=%+v input=%q", err, lask, gotInput)
	}
}

func TestFleetBatchCompactWaitAndLegacyFallbacks(t *testing.T) {
	const sid1 = "11111111111111111111111111111111"
	const sid2 = "22222222222222222222222222222222"

	// 1. Upgraded server supporting /fleet, /ask-batch, ?compact=1, /wait.
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/fleet":
			var req FleetRequest
			_ = json.NewDecoder(r.Body).Decode(&req)
			res := FleetResponse{Spawned: len(req.Sessions)}
			for i, s := range req.Sessions {
				res.Results = append(res.Results, FleetItemResult{Index: i, SessionID: sid1, Name: s.Name, Model: s.Model, Effort: s.Effort})
			}
			_ = json.NewEncoder(w).Encode(res)
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/ask-batch":
			var req AskBatchRequest
			_ = json.NewDecoder(r.Body).Decode(&req)
			res := AskBatchResponse{Delivered: len(req.Prompts), TotalDurationUs: 90}
			for i, p := range req.Prompts {
				res.Results = append(res.Results, AskBatchItemResult{Index: i, SessionID: p.Session, Status: "sent", Source: "async_pty"})
			}
			_ = json.NewEncoder(w).Encode(res)
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions" && r.URL.Query().Get("compact") == "1":
			_ = json.NewEncoder(w).Encode([]map[string]any{
				{"id": sid1, "name": "p1", "agent": "agy", "state": "ready", "model": "Gemini Neon", "effort": "xhigh", "ctx_pct": 14},
			})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/wait":
			_ = json.NewEncoder(w).Encode(WaitResponse{Status: "matched", Mode: "all", ElapsedMs: 3})
		default:
			http.NotFound(w, r)
		}
	}))
	defer up.Close()

	cli := New(up.URL, "tok", up.Client())
	ctx := context.Background()

	fResp, err := cli.CreateFleet(ctx, FleetRequest{Sessions: []CreateRequest{{Agent: "agy", Name: "p1", Model: "neon", Effort: "xhigh"}}})
	if err != nil || fResp.Spawned != 1 || fResp.Results[0].Model != "neon" {
		t.Fatalf("CreateFleet upgraded: err=%v resp=%+v", err, fResp)
	}
	bResp, err := cli.AskBatch(ctx, AskBatchRequest{Prompts: []AskBatchItem{{Session: sid1, Prompt: "go"}}}, 0)
	if err != nil || bResp.Delivered != 1 {
		t.Fatalf("AskBatch upgraded: err=%v resp=%+v", err, bResp)
	}
	comp, err := cli.ListCompactSessions(ctx)
	if err != nil || len(comp) != 1 || comp[0].State != "ready" || comp[0].CtxPct == nil || *comp[0].CtxPct != 14 {
		t.Fatalf("ListCompactSessions upgraded: err=%v comp=%+v", err, comp)
	}
	wResp, err := cli.WaitSessions(ctx, WaitRequest{Sessions: []string{sid1}, Mode: "all", TimeoutSec: 5})
	if err != nil || wResp.Status != "matched" {
		t.Fatalf("WaitSessions upgraded: err=%v resp=%+v", err, wResp)
	}

	// 2. Legacy pre-restart server (404 on /fleet, /ask-batch, /ask, /wait; ignores ?compact=1).
	var ask404Hits atomic.Int32
	var inputHits atomic.Int32
	var createArgs atomic.Value
	legacy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions":
			var req CreateRequest
			_ = json.NewDecoder(r.Body).Decode(&req)
			createArgs.Store(req.Args)
			id := sid1
			if req.Name == "p2" {
				id = sid2
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"id": id, "name": req.Name, "agent": req.Agent, "dir": req.Dir})
		case r.Method == http.MethodGet && r.URL.Path == "/api/sessions":
			_ = json.NewEncoder(w).Encode([]map[string]any{{
				"id":      sid1,
				"name":    "p1",
				"agent":   "agy",
				"dir":     "/root/srv",
				"preview": []string{"CTX 22%", "● READY | Gemini Neon (XHigh) | srv"},
			}})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid1+"/ask":
			ask404Hits.Add(1)
			http.NotFound(w, r)
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid1+"/input":
			inputHits.Add(1)
			w.WriteHeader(http.StatusNoContent)
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sid2+"/input":
			inputHits.Add(1)
			w.WriteHeader(http.StatusNoContent)
		default:
			http.NotFound(w, r)
		}
	}))
	defer legacy.Close()

	lcli := New(legacy.URL, "tok", legacy.Client())

	// Legacy CreateFleet fans out concurrently and populates native CLI flags in Args.
	lf, err := lcli.CreateFleet(ctx, FleetRequest{
		Sessions: []CreateRequest{
			{Agent: "agy", Name: "p1", Model: "Gemini Neon (XHigh)", Prompt: "start"},
			{Agent: "agy", Name: "p2", Model: "Gemini Neon (XHigh)", Prompt: "start2"},
		},
	})
	if err != nil || lf.Spawned != 2 {
		t.Fatalf("legacy CreateFleet: err=%v resp=%+v", err, lf)
	}
	gotArgs, _ := createArgs.Load().([]string)
	if len(gotArgs) < 4 || gotArgs[0] != "--model" || gotArgs[1] != "gemini-4-neon-xhigh" {
		t.Fatalf("expected legacy CreateFleet to populate native agy CLI Args, got %v", gotArgs)
	}

	// Legacy AskSession caches 404 so subsequent wait:false calls skip /ask completely.
	waitFalse := false
	for i := 0; i < 4; i++ {
		if _, err := lcli.AskSession(ctx, sid1, AskRequest{Prompt: "fast", Wait: &waitFalse}, 0); err != nil {
			t.Fatalf("legacy AskSession %d: %v", i, err)
		}
	}
	if ask404Hits.Load() != 1 || inputHits.Load() != 4 {
		t.Fatalf("expected legacy /ask 404 cache to probe /ask once and send 4 /input calls, got ask=%d input=%d", ask404Hits.Load(), inputHits.Load())
	}

	// Legacy ListCompactSessions parses state/model/effort/ctx_pct client-side.
	lcomp, err := lcli.ListCompactSessions(ctx)
	if err != nil || len(lcomp) != 1 || lcomp[0].State != "ready" || lcomp[0].Model != "Gemini Neon" || lcomp[0].Effort != "xhigh" || lcomp[0].CtxPct == nil || *lcomp[0].CtxPct != 22 {
		t.Fatalf("legacy ListCompactSessions: err=%v comp=%+v", err, lcomp)
	}

	// Legacy WaitSessions falls back cleanly and matches ready state immediately.
	lw, err := lcli.WaitSessions(ctx, WaitRequest{Sessions: []string{sid1}, Mode: "all", TimeoutSec: 5})
	if err != nil || lw.Status != "matched" || len(lw.Matched) != 1 {
		t.Fatalf("legacy WaitSessions: err=%v resp=%+v", err, lw)
	}
}
