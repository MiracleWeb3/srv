package workspace

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/terminal"
)

func TestWorkspaceNodeAttachAndSessionActions(t *testing.T) {
	// Guarantee no ssh binary can be invoked.
	t.Setenv("PATH", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())

	const wantToken = "ws-node-tok"
	const sessID = "0123456789abcdef0123456789abcdef"

	var (
		mu          sync.Mutex
		ops         []string
		wsConnected bool
		gotResize   bool
	)
	upgrader := websocket.Upgrader{CheckOrigin: func(*http.Request) bool { return true }}

	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+wantToken {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		switch {
		case r.Method == http.MethodGet && r.URL.Path == "/api/catalog":
			_ = json.NewEncoder(w).Encode(map[string]any{"role": "owner"})
		case r.Method == http.MethodPost && r.URL.Path == "/api/sessions/"+sessID+"/resize":
			mu.Lock()
			gotResize = true
			mu.Unlock()
			w.WriteHeader(http.StatusNoContent)
		case r.URL.Path == "/api/sessions/"+sessID+"/stream":
			conn, err := upgrader.Upgrade(w, r, nil)
			if err != nil {
				return
			}
			mu.Lock()
			wsConnected = true
			mu.Unlock()
			_ = conn.WriteJSON(map[string]any{
				"snapshot": true,
				"data":     "NODE_HELLO",
				"cols":     80,
				"rows":     24,
			})
			// Keep open until client closes.
			for {
				if _, _, err := conn.ReadMessage(); err != nil {
					return
				}
			}
		case r.Method == http.MethodPost && strings.HasPrefix(r.URL.Path, "/api/sessions/"+sessID+"/"):
			op := strings.TrimPrefix(r.URL.Path, "/api/sessions/"+sessID+"/")
			mu.Lock()
			ops = append(ops, op)
			mu.Unlock()
			w.WriteHeader(http.StatusNoContent)
		default:
			http.Error(w, "not found "+r.URL.Path, http.StatusNotFound)
		}
	}))
	defer ts.Close()

	cfgPath := config.DefaultPath()
	if err := os.MkdirAll(filepath.Dir(cfgPath), 0700); err != nil {
		t.Fatal(err)
	}
	if err := config.UpsertNode(cfgPath, config.Server{
		Host:  "node1",
		URL:   ts.URL,
		Token: wantToken,
		Color: "#89b4fa",
	}); err != nil {
		t.Fatalf("UpsertNode: %v", err)
	}

	m := &engine{
		width:  80,
		height: 25,
		events: make(chan any, 32),
		done:   make(chan struct{}),
	}
	defer close(m.done)

	p, err := m.spawn(terminal.Spec{Host: "node1", SessionID: sessID, Agent: "claude", Dir: "/srv/app"})
	if err != nil {
		t.Fatalf("engine.spawn(node): %v", err)
	}
	defer p.stop()

	// Wait for NODE_HELLO to arrive from WS attachment.
	deadline := time.After(3 * time.Second)
	gotHello := false
	for !gotHello {
		select {
		case ev := <-m.events:
			if out, ok := ev.(output); ok && strings.Contains(string(out.data), "NODE_HELLO") {
				gotHello = true
			}
		case <-deadline:
			t.Fatal("timed out waiting for WS output from nodeclient.AttachSession")
		}
	}

	// Verify session actions route over nodeclient (kill -> close, restart, shell, share, unshare).
	for _, op := range []string{"restart", "shell", "share", "unshare", "kill"} {
		m.changeSession(p.id, "node1", sessID, op)
		ev := <-m.events
		done, ok := ev.(sessionActionDone)
		if !ok {
			// Drain any output event if interleaved.
			for !ok {
				ev = <-m.events
				done, ok = ev.(sessionActionDone)
			}
		}
		if done.err != nil || done.op != op {
			t.Fatalf("changeSession(%q) = %+v", op, done)
		}
	}

	// Verify networkStatus uses HTTPS instead of SSH.
	status := networkStatus("node1")
	if !strings.Contains(status, "HTTPS") {
		t.Fatalf("networkStatus(node1) = %q, want HTTPS", status)
	}

	mu.Lock()
	defer mu.Unlock()
	if !wsConnected || !gotResize {
		t.Fatalf("wsConnected=%v gotResize=%v", wsConnected, gotResize)
	}
	wantOps := []string{"restart", "shell", "visibility", "visibility", "close"}
	if strings.Join(ops, ",") != strings.Join(wantOps, ",") {
		t.Fatalf("ops = %v, want %v", ops, wantOps)
	}
}
