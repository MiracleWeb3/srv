package nodeclient

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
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
