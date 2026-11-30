package nodeclient

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

func makeTestPNG(t *testing.T) []byte {
	t.Helper()
	img := image.NewRGBA(image.Rect(0, 0, 2, 2))
	img.Set(0, 0, color.RGBA{R: 255, A: 255})
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestNodeClientSessionAndAttach(t *testing.T) {
	const wantToken = "owner-secret-token"
	const sessID = "0123456789abcdef0123456789abcdef"

	var (
		mu             sync.Mutex
		gotAuths       []string
		gotResize      struct{ Cols, Rows int }
		gotInput       []byte
		gotOps         []string
		gotVisibility  *bool
		gotPNGBytes    []byte
		gotPNGType     string
		streamClient   string
		streamV        string
		wsClosedByPeer = make(chan struct{}, 1)
	)

	upgrader := websocket.Upgrader{CheckOrigin: func(*http.Request) bool { return true }}

	mux := http.NewServeMux()
	mux.HandleFunc("/api/catalog", func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		gotAuths = append(gotAuths, r.Header.Get("Authorization"))
		mu.Unlock()
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{
			"hosts":     map[string][]string{"local": {"~", "/srv/app"}},
			"agents":    []agents.Agent{{ID: "claude", Name: "Claude Code"}},
			"personal":  true,
			"canInvite": true,
			"role":      "owner",
			"isAdmin":   true,
		})
	})
	mux.HandleFunc("/api/dirs", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		if r.URL.Query().Get("host") != "local" {
			http.Error(w, "bad host", http.StatusBadRequest)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{
			"path":   "/srv/app",
			"parent": "/srv",
			"dirs":   []string{"backend", "frontend"},
		})
	})
	mux.HandleFunc("/api/sessions", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch r.Method {
		case http.MethodGet:
			preview := []string(nil)
			if r.URL.Query().Get("preview") == "1" {
				preview = []string{"hello world"}
			}
			_ = json.NewEncoder(w).Encode([]sessionwire.Info{{
				ID:      sessID,
				Host:    "local",
				Dir:     "/srv/app",
				Agent:   "claude",
				Worker:  "vasya",
				Preview: preview,
			}})
		case http.MethodPost:
			var req CreateRequest
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			_ = json.NewEncoder(w).Encode(sessionwire.Info{
				ID:    sessID,
				Host:  req.Host,
				Dir:   req.Dir,
				Agent: req.Agent,
			})
		}
	})
	mux.HandleFunc("/api/sessions/"+sessID+"/stream", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		mu.Lock()
		streamV = r.URL.Query().Get("v")
		streamClient = r.URL.Query().Get("client")
		mu.Unlock()

		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()

		// Send initial snapshot frame with \x1bc prefix + history to verify writeDesktopFrame.
		_ = conn.WriteJSON(map[string]any{
			"snapshot": true,
			"history":  []string{"hist-line-1"},
			"data":     "\x1bcINITIAL_SCREEN",
			"cols":     80,
			"rows":     24,
			"exited":   false,
		})

		// Read binary input from client and echo live frame back.
		for {
			typ, data, err := conn.ReadMessage()
			if err != nil {
				select {
				case wsClosedByPeer <- struct{}{}:
				default:
				}
				return
			}
			if typ == websocket.BinaryMessage {
				mu.Lock()
				gotInput = append(gotInput, data...)
				mu.Unlock()
				_ = conn.WriteJSON(map[string]any{
					"data":   "ECHO:" + string(data),
					"cols":   80,
					"rows":   24,
					"exited": false,
				})
			}
		}
	})
	mux.HandleFunc("/api/sessions/"+sessID+"/resize", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		var sz struct{ Cols, Rows int }
		if err := json.NewDecoder(r.Body).Decode(&sz); err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		mu.Lock()
		gotResize = sz
		mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	for _, op := range []string{"close", "restart", "shell"} {
		op := op
		mux.HandleFunc("/api/sessions/"+sessID+"/"+op, func(w http.ResponseWriter, r *http.Request) {
			if r.Header.Get("Authorization") != "Bearer "+wantToken {
				http.Error(w, "unauthorized", http.StatusUnauthorized)
				return
			}
			mu.Lock()
			gotOps = append(gotOps, op)
			mu.Unlock()
			w.WriteHeader(http.StatusNoContent)
		})
	}
	mux.HandleFunc("/api/sessions/"+sessID+"/visibility", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		var body struct {
			Shared bool `json:"shared"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		mu.Lock()
		v := body.Shared
		gotVisibility = &v
		mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})
	mux.HandleFunc("/api/sessions/"+sessID+"/png", func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		b, _ := io.ReadAll(r.Body)
		mu.Lock()
		gotPNGBytes = b
		gotPNGType = r.Header.Get("Content-Type")
		mu.Unlock()
		_ = json.NewEncoder(w).Encode(map[string]string{"path": "/tmp/clip_12345_abcd.png"})
	})

	ts := httptest.NewTLSServer(mux)
	defer ts.Close()

	// Verify For() pools http.Client per URL.
	srvCfg := config.Server{Host: "srv1", URL: ts.URL, Token: wantToken}
	cPool1 := For(srvCfg)
	cPool2 := For(srvCfg)
	if cPool1.httpClient != cPool2.httpClient {
		t.Fatalf("expected For() to reuse pooled http.Client for same URL")
	}

	// Use New() with ts.Client() to trust httptest's self-signed TLS cert.
	c := New(ts.URL, wantToken, ts.Client())
	ctx := context.Background()

	cat, err := c.Catalog(ctx)
	if err != nil {
		t.Fatalf("Catalog: %v", err)
	}
	if cat.Role != "owner" || !cat.IsAdmin || !cat.CanInvite || len(cat.Agents) != 1 {
		t.Fatalf("unexpected catalog: %+v", cat)
	}

	dirs, err := c.ListDirs(ctx, "/srv/app")
	if err != nil {
		t.Fatalf("ListDirs: %v", err)
	}
	if dirs.Path != "/srv/app" || dirs.Parent != "/srv" || len(dirs.Dirs) != 2 {
		t.Fatalf("unexpected dirs: %+v", dirs)
	}

	sessions, err := c.ListSessions(ctx, true)
	if err != nil {
		t.Fatalf("ListSessions: %v", err)
	}
	if len(sessions) != 1 || sessions[0].Worker != "vasya" || len(sessions[0].Preview) != 1 {
		t.Fatalf("unexpected sessions: %+v", sessions)
	}

	created, err := c.CreateSession(ctx, CreateRequest{
		Host:      "local",
		Dir:       "/srv/app",
		Agent:     "claude",
		Cols:      100,
		Rows:      30,
		CreateDir: true,
	})
	if err != nil {
		t.Fatalf("CreateSession: %v", err)
	}
	if created.ID != sessID || created.Dir != "/srv/app" {
		t.Fatalf("unexpected created session: %+v", created)
	}

	// AttachSession: verify paneProcess interface compliance at compile time too.
	var proc interface {
		io.ReadWriteCloser
		Wait() error
		PID() int
		Resize(ptyio.Size) error
	}
	att, err := c.AttachSession(sessID, ptyio.Size{Cols: 80, Rows: 24})
	if err != nil {
		t.Fatalf("AttachSession: %v", err)
	}
	proc = att
	if proc.PID() != 0 {
		t.Fatalf("PID() = %d, want 0", proc.PID())
	}

	// Read initial snapshot (formatted via writeDesktopFrame).
	readCh := make(chan string, 1)
	go func() {
		buf := make([]byte, 4096)
		n, _ := proc.Read(buf)
		readCh <- string(buf[:n])
	}()
	select {
	case initialOut := <-readCh:
		if !strings.Contains(initialOut, "\x1b[?1049l\x1bc\x1b[3J") || !strings.Contains(initialOut, "hist-line-1") || !strings.Contains(initialOut, "INITIAL_SCREEN") {
			t.Fatalf("unexpected formatted desktop snapshot: %q", initialOut)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("timed out waiting for initial snapshot")
	}

	// Write input bytes and read live echo.
	if _, err := proc.Write([]byte("ls -la\n")); err != nil {
		t.Fatalf("Write: %v", err)
	}
	go func() {
		buf := make([]byte, 4096)
		n, _ := proc.Read(buf)
		readCh <- string(buf[:n])
	}()
	select {
	case liveOut := <-readCh:
		if !strings.Contains(liveOut, "ECHO:ls -la\n") {
			t.Fatalf("unexpected live output: %q", liveOut)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("timed out waiting for live echo")
	}

	// Resize.
	if err := proc.Resize(ptyio.Size{Cols: 120, Rows: 40}); err != nil {
		t.Fatalf("Resize: %v", err)
	}

	// Close and Wait cleanly.
	if err := proc.Close(); err != nil {
		t.Fatalf("Close: %v", err)
	}
	waitDone := make(chan error, 1)
	go func() { waitDone <- proc.Wait() }()
	select {
	case err := <-waitDone:
		if err != nil {
			t.Fatalf("Wait after Close returned error: %v", err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("Wait hung after Close")
	}
	select {
	case <-wsClosedByPeer:
	case <-time.After(2 * time.Second):
		t.Fatal("server did not observe WS close")
	}

	// ChangeSession ops.
	for _, op := range []string{"restart", "shell", "share", "close"} {
		if err := c.ChangeSession(ctx, sessID, op); err != nil {
			t.Fatalf("ChangeSession(%s): %v", op, err)
		}
	}

	// UploadPNG.
	pngData := makeTestPNG(t)
	remotePath, err := c.UploadPNG(ctx, sessID, pngData)
	if err != nil {
		t.Fatalf("UploadPNG: %v", err)
	}
	if remotePath != "/tmp/clip_12345_abcd.png" {
		t.Fatalf("remotePath = %q", remotePath)
	}

	mu.Lock()
	defer mu.Unlock()
	if streamV != "2" || streamClient != "desktop" {
		t.Fatalf("stream query v=%q client=%q, want v=2 client=desktop", streamV, streamClient)
	}
	if gotResize.Cols != 120 || gotResize.Rows != 40 {
		t.Fatalf("gotResize = %+v, want 120x40", gotResize)
	}
	if string(gotInput) != "ls -la\n" {
		t.Fatalf("gotInput = %q, want ls -la\\n", string(gotInput))
	}
	if gotVisibility == nil || !*gotVisibility {
		t.Fatalf("expected share visibility true")
	}
	if !bytes.Equal(gotPNGBytes, pngData) || gotPNGType != "image/png" {
		t.Fatalf("PNG upload mismatch: len=%d type=%q", len(gotPNGBytes), gotPNGType)
	}
	if len(gotAuths) == 0 || gotAuths[0] != "Bearer "+wantToken {
		t.Fatalf("missing Bearer header: %v", gotAuths)
	}
}

func TestJoinParsesQueryAndHashAndSavesConfig(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/api/catalog" {
			http.NotFound(w, r)
			return
		}
		switch r.Header.Get("Authorization") {
		case "Bearer tok-query":
			_ = json.NewEncoder(w).Encode(map[string]any{"role": "owner", "isAdmin": true, "canInvite": true})
		case "Bearer tok-hash":
			_ = json.NewEncoder(w).Encode(map[string]any{"role": "team", "isAdmin": false})
		default:
			http.Error(w, "unauthorized", http.StatusUnauthorized)
		}
	}))
	defer ts.Close()

	cfgPath := filepath.Join(t.TempDir(), "srv", "config.yaml")

	// 1. Join via ?key=tok with --alias after positional link.
	var out bytes.Buffer
	if err := Join([]string{ts.URL + "/?key=tok-query", "--alias", "prod1"}, cfgPath, &out); err != nil {
		t.Fatalf("Join ?key=: %v", err)
	}
	if !strings.Contains(out.String(), "prod1") || !strings.Contains(out.String(), "owner") {
		t.Fatalf("unexpected join output: %q", out.String())
	}

	// 2. Join via #join=tok with --alias before link.
	out.Reset()
	if err := Join([]string{"--alias", "worker-node", ts.URL + "/#join=tok-hash"}, cfgPath, &out); err != nil {
		t.Fatalf("Join #join=: %v", err)
	}
	if !strings.Contains(out.String(), "worker-node") || !strings.Contains(out.String(), "team") {
		t.Fatalf("unexpected join output: %q", out.String())
	}

	// Verify file mode 0600 and saved servers.
	st, err := os.Stat(cfgPath)
	if err != nil {
		t.Fatalf("stat: %v", err)
	}
	if st.Mode().Perm() != 0600 {
		t.Fatalf("config mode = %04o, want 0600", st.Mode().Perm())
	}
	cfg, err := config.Load(cfgPath)
	if err != nil {
		t.Fatalf("Load: %v", err)
	}
	h1, ok := cfg.Host("prod1")
	if !ok || !h1.IsNode() || h1.Token != "tok-query" || h1.URL != ts.URL {
		t.Fatalf("prod1 = %+v (ok=%v)", h1, ok)
	}
	h2, ok := cfg.Host("worker-node")
	if !ok || !h2.IsNode() || h2.Token != "tok-hash" || h2.URL != ts.URL {
		t.Fatalf("worker-node = %+v (ok=%v)", h2, ok)
	}

	// 3. Invalid token must fail and not write bad server.
	if err := Join([]string{ts.URL + "/?key=wrong", "--alias", "bad"}, cfgPath, &out); err == nil {
		t.Fatalf("expected error for invalid token")
	}
	cfg, _ = config.Load(cfgPath)
	if _, ok := cfg.Host("bad"); ok {
		t.Fatalf("bad server should not have been saved")
	}
}

func TestAccessCLILifecycle(t *testing.T) {
	const ownerTok = "owner-admin-token"

	var (
		mu     sync.Mutex
		grants = map[string]GrantView{}
		kicked []string
		purged bool
	)

	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+ownerTok {
			http.NotFound(w, r)
			return
		}
		mu.Lock()
		defer mu.Unlock()

		path := strings.TrimPrefix(r.URL.Path, "/api/admin/grants")
		if path == "" {
			switch r.Method {
			case http.MethodGet:
				out := make([]GrantView, 0, len(grants))
				for _, g := range grants {
					out = append(out, g)
				}
				_ = json.NewEncoder(w).Encode(out)
				return
			case http.MethodPost:
				var req CreateGrantRequest
				if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				var allowedAgents []string
				if req.AllowedAgents != nil {
					allowedAgents = *req.AllowedAgents
				}
				gv := GrantView{
					ID:            req.ID,
					Label:         req.Label,
					Token:         "tok-v1-" + req.ID,
					TokenVersion:  1,
					Status:        "active",
					AllowDesktop:  true,
					AllowWeb:      true,
					AllowedAgents: allowedAgents,
					AllowedDirs:   req.AllowedDirs,
					MaxSessions:   req.MaxSessions,
					MemoryMB:      req.MemoryMB,
					CPUPercent:    req.CPUPercent,
					WebURL:        "https://srv1.example.com/?key=tok-v1-" + req.ID,
					JoinCmd:       "srv join 'https://srv1.example.com/?key=tok-v1-" + req.ID + "'",
				}
				if req.ReadOnly != nil {
					gv.ReadOnly = *req.ReadOnly
				}
				if req.AllowShell != nil {
					gv.AllowShell = *req.AllowShell
				}
				if req.AllowDesktop != nil {
					gv.AllowDesktop = *req.AllowDesktop
				}
				if req.AllowWeb != nil {
					gv.AllowWeb = *req.AllowWeb
				}
				grants[req.ID] = gv
				w.WriteHeader(http.StatusCreated)
				_ = json.NewEncoder(w).Encode(gv)
				return
			}
		}

		parts := strings.Split(strings.TrimPrefix(path, "/"), "/")
		id := parts[0]
		gv, ok := grants[id]
		if !ok {
			http.NotFound(w, r)
			return
		}
		if len(parts) == 1 {
			switch r.Method {
			case http.MethodPatch:
				var req UpdateGrantRequest
				if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				if req.Label != nil {
					gv.Label = *req.Label
				}
				if req.Status != nil {
					gv.Status = *req.Status
				}
				if req.ReadOnly != nil {
					gv.ReadOnly = *req.ReadOnly
				}
				if req.AllowShell != nil {
					gv.AllowShell = *req.AllowShell
				}
				if req.AllowDesktop != nil {
					gv.AllowDesktop = *req.AllowDesktop
				}
				if req.AllowWeb != nil {
					gv.AllowWeb = *req.AllowWeb
				}
				if req.MemoryMB != nil {
					gv.MemoryMB = *req.MemoryMB
				}
				if req.CPUPercent != nil {
					gv.CPUPercent = *req.CPUPercent
				}
				if req.AllowedAgents != nil {
					gv.AllowedAgents = *req.AllowedAgents
				}
				if req.IsolatedAgents != nil {
					gv.IsolatedAgents = *req.IsolatedAgents
				}
				if req.AllowedDirs != nil {
					gv.AllowedDirs = *req.AllowedDirs
				}
				grants[id] = gv
				_ = json.NewEncoder(w).Encode(gv)
				return
			case http.MethodDelete:
				if r.URL.Query().Get("purge") == "1" {
					purged = true
				}
				delete(grants, id)
				w.WriteHeader(http.StatusNoContent)
				return
			}
		}
		if len(parts) == 2 && r.Method == http.MethodPost {
			switch parts[1] {
			case "rotate":
				gv.TokenVersion++
				gv.Token = "tok-v2-" + id
				gv.WebURL = "https://srv1.example.com/?key=" + gv.Token
				gv.JoinCmd = "srv join '" + gv.WebURL + "'"
				grants[id] = gv
				_ = json.NewEncoder(w).Encode(gv)
				return
			case "kick":
				kicked = append(kicked, id)
				w.WriteHeader(http.StatusNoContent)
				return
			}
		}
		http.NotFound(w, r)
	}))
	defer ts.Close()

	cfgPath := filepath.Join(t.TempDir(), "config.yaml")
	if err := config.UpsertNode(cfgPath, config.Server{
		Host:  "srv1",
		URL:   ts.URL,
		Token: ownerTok,
	}); err != nil {
		t.Fatal(err)
	}

	var out bytes.Buffer

	// 1. add
	if err := AccessCLI([]string{"add", "vasya", "--label", "Vasya Dev", "--agents", "claude,codex", "--dirs", "/srv/app", "--memory", "2048", "--cpu", "100", "--max-sessions", "3"}, cfgPath, &out); err != nil {
		t.Fatalf("access add: %v", err)
	}
	if !strings.Contains(out.String(), "vasya") || !strings.Contains(out.String(), "tok-v1-vasya") {
		t.Fatalf("add output = %q", out.String())
	}

	// 2. list
	out.Reset()
	if err := AccessCLI([]string{"list"}, cfgPath, &out); err != nil {
		t.Fatalf("access list: %v", err)
	}
	if !strings.Contains(out.String(), "vasya") || !strings.Contains(out.String(), "active") {
		t.Fatalf("list output = %q", out.String())
	}

	// 3. set
	out.Reset()
	if err := AccessCLI([]string{"set", "vasya", "--host", "srv1", "--memory", "4096", "--shell", "--agents", "claude", "--isolated-agents", "agy"}, cfgPath, &out); err != nil {
		t.Fatalf("access set: %v", err)
	}
	mu.Lock()
	if grants["vasya"].MemoryMB != 4096 || !grants["vasya"].AllowShell || len(grants["vasya"].AllowedAgents) != 1 || len(grants["vasya"].IsolatedAgents) != 1 || grants["vasya"].IsolatedAgents[0] != "agy" {
		t.Fatalf("after set, grant = %+v", grants["vasya"])
	}
	mu.Unlock()

	// 4. pause
	out.Reset()
	if err := AccessCLI([]string{"pause", "vasya"}, cfgPath, &out); err != nil {
		t.Fatalf("access pause: %v", err)
	}
	mu.Lock()
	if grants["vasya"].Status != "paused" {
		t.Fatalf("status after pause = %q", grants["vasya"].Status)
	}
	mu.Unlock()

	// 5. resume
	out.Reset()
	if err := AccessCLI([]string{"resume", "vasya"}, cfgPath, &out); err != nil {
		t.Fatalf("access resume: %v", err)
	}
	mu.Lock()
	if grants["vasya"].Status != "active" {
		t.Fatalf("status after resume = %q", grants["vasya"].Status)
	}
	mu.Unlock()

	// 6. rotate
	out.Reset()
	if err := AccessCLI([]string{"rotate", "vasya"}, cfgPath, &out); err != nil {
		t.Fatalf("access rotate: %v", err)
	}
	if !strings.Contains(out.String(), "tok-v2-vasya") {
		t.Fatalf("rotate output = %q", out.String())
	}

	// 7. kick
	out.Reset()
	if err := AccessCLI([]string{"kick", "vasya"}, cfgPath, &out); err != nil {
		t.Fatalf("access kick: %v", err)
	}
	mu.Lock()
	if len(kicked) != 1 || kicked[0] != "vasya" {
		t.Fatalf("kicked = %v", kicked)
	}
	mu.Unlock()

	// 8. rm --purge
	out.Reset()
	if err := AccessCLI([]string{"rm", "vasya", "--purge"}, cfgPath, &out); err != nil {
		t.Fatalf("access rm: %v", err)
	}
	mu.Lock()
	if _, exists := grants["vasya"]; exists || !purged {
		t.Fatalf("expected vasya deleted with purge=true; exists=%v purged=%v", exists, purged)
	}
	mu.Unlock()
}

func TestAccessCLIEmptyAgentsAndNoChannelFlags(t *testing.T) {
	const ownerTok = "owner-admin-token"
	var (
		mu       sync.Mutex
		rawPosts []string
		patches  []UpdateGrantRequest
	)
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+ownerTok {
			http.NotFound(w, r)
			return
		}
		b, _ := io.ReadAll(r.Body)
		mu.Lock()
		defer mu.Unlock()
		switch {
		case r.Method == http.MethodPost && r.URL.Path == "/api/admin/grants":
			rawPosts = append(rawPosts, string(b))
			_ = json.NewEncoder(w).Encode(GrantView{
				ID:            "noagents",
				Status:        "active",
				AllowedAgents: []string{},
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/admin/grants":
			_ = json.NewEncoder(w).Encode([]GrantView{{
				ID:            "noagents",
				Status:        "active",
				AllowedAgents: []string{},
			}})
		case r.Method == http.MethodPatch && r.URL.Path == "/api/admin/grants/noagents":
			var req UpdateGrantRequest
			_ = json.Unmarshal(b, &req)
			patches = append(patches, req)
			_ = json.NewEncoder(w).Encode(GrantView{
				ID:            "noagents",
				Status:        "active",
				AllowedAgents: []string{},
			})
		default:
			http.NotFound(w, r)
		}
	}))
	defer ts.Close()

	cfgPath := filepath.Join(t.TempDir(), "config.yaml")
	if err := config.UpsertNode(cfgPath, config.Server{Host: "srv1", URL: ts.URL, Token: ownerTok}); err != nil {
		t.Fatal(err)
	}

	var out bytes.Buffer
	if err := AccessCLI([]string{"add", "noagents", "--agents", ""}, cfgPath, &out); err != nil {
		t.Fatalf("access add --agents '': %v", err)
	}
	if len(rawPosts) != 1 || !strings.Contains(rawPosts[0], `"allowed_agents":[]`) {
		t.Fatalf("expected JSON to contain \"allowed_agents\":[], got %v", rawPosts)
	}

	out.Reset()
	if err := AccessCLI([]string{"list"}, cfgPath, &out); err != nil {
		t.Fatalf("access list: %v", err)
	}
	if !strings.Contains(out.String(), "\tnone\t") && !strings.Contains(out.String(), " none ") {
		t.Fatalf("expected list output to print none for empty AllowedAgents, got %q", out.String())
	}

	out.Reset()
	if err := AccessCLI([]string{"set", "noagents", "--no-desktop", "--no-web"}, cfgPath, &out); err != nil {
		t.Fatalf("access set --no-desktop --no-web: %v", err)
	}
	if len(patches) != 1 || patches[0].AllowDesktop == nil || *patches[0].AllowDesktop || patches[0].AllowWeb == nil || *patches[0].AllowWeb {
		t.Fatalf("expected AllowDesktop=false and AllowWeb=false, got %+v", patches)
	}
}

func TestAttachExitsCleanlyOnExitedFrameAndAltHistory(t *testing.T) {
	const sessID = "fedcba9876543210fedcba9876543210"
	upgrader := websocket.Upgrader{CheckOrigin: func(*http.Request) bool { return true }}
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/api/sessions/"+sessID+"/stream" {
			http.NotFound(w, r)
			return
		}
		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()
		// Server ping frame should be silently ignored.
		_ = conn.WriteJSON(map[string]any{"type": "ping"})
		// Alternate-screen delta with scrolled history + exited=true.
		_ = conn.WriteJSON(map[string]any{
			"history": []string{"scrolled-row"},
			"data":    "BYE",
			"cols":    80,
			"rows":    2,
			"exited":  true,
		})
	}))
	defer ts.Close()

	c := New(ts.URL, "tok", ts.Client())
	att, err := c.AttachSession(sessID, ptyio.Size{})
	if err != nil {
		t.Fatalf("AttachSession: %v", err)
	}
	all, err := io.ReadAll(att)
	if err != nil {
		t.Fatalf("ReadAll: %v", err)
	}
	if err := att.Wait(); err != nil {
		t.Fatalf("Wait: %v", err)
	}
	s := string(all)
	if !strings.Contains(s, "\x1b[?2026h\x1b[?1049l") || !strings.Contains(s, "scrolled-row") || !strings.Contains(s, "\x1b[?1049hBYE") {
		t.Fatalf("unexpected alt-screen delta frame: %q", s)
	}
}

func TestAttachSessionAutoReconnectsAfterAbnormalClose(t *testing.T) {
	const sessID = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
	upgrader := websocket.Upgrader{CheckOrigin: func(*http.Request) bool { return true }}
	var (
		mu       sync.Mutex
		attempts int
		resizes  int
		gotInput string
	)
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/api/sessions/"+sessID+"/resize" {
			mu.Lock()
			resizes++
			mu.Unlock()
			w.WriteHeader(http.StatusNoContent)
			return
		}
		mu.Lock()
		attempts++
		n := attempts
		mu.Unlock()

		// Attempt 2 simulates transient 502 Bad Gateway during network blip / gateway restart.
		if n == 2 {
			http.Error(w, "bad gateway", http.StatusBadGateway)
			return
		}
		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()
		if n == 1 {
			_ = conn.WriteJSON(map[string]any{"snapshot": true, "data": "\x1bcFIRST_CONN", "cols": 80, "rows": 24})
			// Abruptly close underlying TCP socket without WS close frame -> client sees 1006 unexpected EOF.
			_ = conn.UnderlyingConn().Close()
			return
		}
		_ = conn.WriteJSON(map[string]any{"snapshot": true, "data": "\x1bcRECONNECTED", "cols": 80, "rows": 24})
		_, msg, err := conn.ReadMessage()
		if err == nil {
			mu.Lock()
			gotInput = string(msg)
			mu.Unlock()
		}
		_ = conn.WriteJSON(map[string]any{"data": "DONE", "cols": 80, "rows": 24, "exited": true})
	}))
	defer ts.Close()

	c := New(ts.URL, "tok", ts.Client())
	att, err := c.AttachSession(sessID, ptyio.Size{Cols: 80, Rows: 24})
	if err != nil {
		t.Fatalf("AttachSession: %v", err)
	}

	var buf bytes.Buffer
	gotReconnect := make(chan struct{})
	readDone := make(chan struct{})
	go func() {
		defer close(readDone)
		tmp := make([]byte, 4096)
		signaled := false
		for {
			n, err := att.Read(tmp)
			if n > 0 {
				buf.Write(tmp[:n])
				if !signaled && strings.Contains(buf.String(), "RECONNECTED") {
					signaled = true
					close(gotReconnect)
				}
			}
			if err != nil {
				return
			}
		}
	}()

	select {
	case <-gotReconnect:
	case <-time.After(5 * time.Second):
		t.Fatalf("timed out waiting for auto-reconnect; read so far: %q", buf.String())
	}

	if _, err := att.Write([]byte("hello-after-reconnect")); err != nil {
		t.Fatalf("Write after reconnect: %v", err)
	}

	select {
	case <-readDone:
	case <-time.After(3 * time.Second):
		t.Fatal("timed out waiting for session exit")
	}
	if err := att.Wait(); err != nil {
		t.Fatalf("Wait returned error after clean reconnect + exit: %v", err)
	}

	mu.Lock()
	defer mu.Unlock()
	if attempts < 3 || resizes < 2 || gotInput != "hello-after-reconnect" {
		t.Fatalf("attempts=%d resizes=%d gotInput=%q, want >=3, >=2, hello-after-reconnect", attempts, resizes, gotInput)
	}
	if !strings.Contains(buf.String(), "FIRST_CONN") || !strings.Contains(buf.String(), "RECONNECTED") || !strings.Contains(buf.String(), "DONE") {
		t.Fatalf("unexpected stream output: %q", buf.String())
	}
}
