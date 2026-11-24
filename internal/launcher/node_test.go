package launcher

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/localipc"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
)

func startFakeWorkspace(t *testing.T, handler func(terminal.Request) terminal.Reply) {
	t.Helper()
	ln, sock, err := localipc.Listen(t.TempDir(), "control")
	if err != nil {
		t.Fatalf("localipc.Listen: %v", err)
	}
	t.Cleanup(func() { _ = ln.Close() })
	t.Setenv("SRV_WORKSPACE_SOCKET", sock)
	go func() {
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			go func() {
				defer c.Close()
				var req terminal.Request
				if json.NewDecoder(c).Decode(&req) != nil {
					return
				}
				_ = json.NewEncoder(c).Encode(handler(req))
			}()
		}
	}()
}

func TestLauncherCreateSessionUsesNodeClient(t *testing.T) {
	// Ensure no ssh binary can be spawned even accidentally.
	t.Setenv("PATH", t.TempDir())

	const wantToken = "node-secret-tok"
	const wantID = "0123456789abcdef0123456789abcdef"

	var (
		mu      sync.Mutex
		gotAuth string
		gotBody map[string]any
		hits    int
	)
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/api/sessions" {
			http.Error(w, "unexpected route", http.StatusNotFound)
			return
		}
		mu.Lock()
		hits++
		gotAuth = r.Header.Get("Authorization")
		_ = json.NewDecoder(r.Body).Decode(&gotBody)
		mu.Unlock()
		_ = json.NewEncoder(w).Encode(sessionwire.Info{
			ID:    wantID,
			Host:  "local",
			Dir:   "/srv/app",
			Agent: "Claude Code",
		})
	}))
	defer ts.Close()

	srv := config.Server{Host: "srv1", URL: ts.URL, Token: wantToken, Color: "#89b4fa"}

	// Direct helper test (used by cmd/srv `srv run` too).
	row, err := CreateSession(srv, ssh.Job{
		Host:      "srv1",
		Dir:       "/srv/app",
		Name:      "Claude Code",
		Args:      []string{"claude"},
		CreateDir: true,
	}, ptyio.Size{Cols: 120, Rows: 40})
	if err != nil {
		t.Fatalf("CreateSession: %v", err)
	}
	if row.ID != wantID {
		t.Fatalf("CreateSession ID = %q, want %q", row.ID, wantID)
	}

	// Full Plan.Run() path into workspace socket.
	var launched terminal.Request
	startFakeWorkspace(t, func(r terminal.Request) terminal.Reply {
		mu.Lock()
		launched = r
		mu.Unlock()
		return terminal.Reply{ID: 42}
	})

	plan := NewPlan(srv, config.Project{Name: "app", Dir: "/srv/app"}, config.Preset{Name: "Claude Code", Command: []string{"claude"}}, "Single", "tok", true, false)
	if err := plan.Run(); err != nil {
		t.Fatalf("Plan.Run: %v", err)
	}

	mu.Lock()
	defer mu.Unlock()
	if hits != 2 {
		t.Fatalf("POST /api/sessions hits = %d, want 2", hits)
	}
	if gotAuth != "Bearer "+wantToken {
		t.Fatalf("Authorization = %q, want Bearer %s", gotAuth, wantToken)
	}
	if gotBody["host"] != "local" || gotBody["dir"] != "/srv/app" || gotBody["agent"] != "Claude Code" {
		t.Fatalf("unexpected create payload: %#v", gotBody)
	}
	if launched.Op != "launch" || len(launched.Specs) != 1 {
		t.Fatalf("unexpected workspace launch request: %#v", launched)
	}
	if launched.Specs[0].SessionID != wantID || launched.Specs[0].Host != "srv1" {
		t.Fatalf("launched spec = %+v, want SessionID=%q Host=srv1", launched.Specs[0], wantID)
	}
}

func TestLauncherPasteImageUsesNodeClient(t *testing.T) {
	// Ensure neither ssh nor scp can be spawned.
	t.Setenv("PATH", t.TempDir())

	const wantToken = "png-secret-tok"
	const sessID = "abcdef0123456789abcdef0123456789"
	const wantPath = "/tmp/clip_1700000000_node1234.png"
	fakePNG := []byte("\x89PNG\r\n\x1a\nfake-png-payload")

	var (
		mu          sync.Mutex
		gotAuth     string
		gotCT       string
		gotPNG      []byte
		pastedText  string
		pastedID    int
		uploadCount int
	)
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/api/sessions/"+sessID+"/png" {
			http.Error(w, "unexpected route "+r.URL.Path, http.StatusNotFound)
			return
		}
		data, _ := io.ReadAll(r.Body)
		mu.Lock()
		uploadCount++
		gotAuth = r.Header.Get("Authorization")
		gotCT = r.Header.Get("Content-Type")
		gotPNG = data
		mu.Unlock()
		_ = json.NewEncoder(w).Encode(map[string]string{"path": wantPath})
	}))
	defer ts.Close()

	startFakeWorkspace(t, func(r terminal.Request) terminal.Reply {
		switch r.Op {
		case "list":
			return terminal.Reply{
				Tabs: []terminal.Tab{{
					ID: 1,
					Panes: []terminal.Pane{{
						ID:        7,
						Host:      "srv1",
						Peer:      "srv1",
						Dir:       "/srv/app",
						Agent:     "Claude Code",
						SessionID: sessID,
					}},
				}},
			}
		case "paste":
			mu.Lock()
			pastedID = r.ID
			pastedText = r.Text
			mu.Unlock()
			return terminal.Reply{}
		default:
			return terminal.Reply{Error: "unexpected op " + r.Op}
		}
	})

	origPNG := clipboardPNG
	clipboardPNG = func() ([]byte, error) { return fakePNG, nil }
	t.Cleanup(func() { clipboardPNG = origPNG })

	cfg := config.Config{
		Servers: []config.Server{{Host: "srv1", URL: ts.URL, Token: wantToken, Color: "#89b4fa"}},
	}
	if err := PasteImage("7", cfg); err != nil {
		t.Fatalf("PasteImage: %v", err)
	}

	mu.Lock()
	defer mu.Unlock()
	if uploadCount != 1 {
		t.Fatalf("uploadCount = %d, want 1", uploadCount)
	}
	if gotAuth != "Bearer "+wantToken {
		t.Fatalf("Authorization = %q, want Bearer %s", gotAuth, wantToken)
	}
	if !strings.HasPrefix(gotCT, "image/png") {
		t.Fatalf("Content-Type = %q, want image/png", gotCT)
	}
	if !bytes.Equal(gotPNG, fakePNG) {
		t.Fatalf("uploaded bytes mismatch: got %q, want %q", gotPNG, fakePNG)
	}
	if pastedID != 7 || pastedText != wantPath {
		t.Fatalf("SendText got (id=%d, text=%q), want (7, %q)", pastedID, pastedText, wantPath)
	}
}
