package panel

import (
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

type localSession struct {
	mu      sync.Mutex
	info    sessionwire.Info
	pt      *ptyio.PTY
	buf     []byte
	subs    map[chan []byte]struct{}
	closed  bool
	cols    int
	rows    int
}

type localHub struct {
	mu       sync.Mutex
	sessions map[string]*localSession
}

func newLocalHub() *localHub {
	return &localHub{sessions: make(map[string]*localSession)}
}

func defaultLocalShell() (string, []string) {
	if runtime.GOOS == "windows" {
		if pwsh, err := exec.LookPath("pwsh.exe"); err == nil {
			return pwsh, nil
		}
		if ps, err := exec.LookPath("powershell.exe"); err == nil {
			return ps, nil
		}
		return "cmd.exe", nil
	}
	if sh := os.Getenv("SHELL"); sh != "" {
		return sh, []string{"-l"}
	}
	return "/bin/sh", nil
}

func (h *localHub) start(dir, name string, cols, rows int) (sessionwire.Info, error) {
	home, _ := os.UserHomeDir()
	if dir == "" || dir == "~" {
		dir = home
	} else if strings.HasPrefix(dir, "~/") && home != "" {
		dir = filepath.Join(home, dir[2:])
	}
	name = strings.TrimSpace(name)
	if utf8.RuneCountInString(name) > 80 || !config.Valid(name) {
		return sessionwire.Info{}, errors.New("некорректное имя сессии")
	}
	if cols < 20 || cols > 240 {
		cols = 100
	}
	if rows < 6 || rows > 240 {
		rows = 30
	}
	shellBin, shellArgs := defaultLocalShell()
	cmd := exec.Command(shellBin, shellArgs...)
	if dir != "" {
		cmd.Dir = dir
	}
	cmd.Env = append(os.Environ(), "TERM=xterm-256color", "COLORTERM=truecolor")
	pt, err := ptyio.Start(cmd, ptyio.Size{Cols: cols, Rows: rows})
	if err != nil {
		return sessionwire.Info{}, err
	}
	now := time.Now().UnixMilli()
	id := randomHex(16)
	ls := &localSession{
		info: sessionwire.Info{
			ID:      id,
			Name:    name,
			Host:    "local-pc",
			Dir:     dir,
			Agent:   "shell",
			Started: now,
			Updated: now,
		},
		pt:   pt,
		subs: make(map[chan []byte]struct{}),
		cols: cols,
		rows: rows,
	}
	h.mu.Lock()
	h.sessions[id] = ls
	h.mu.Unlock()
	go ls.pump()
	return ls.status(), nil
}

func (ls *localSession) pump() {
	tmp := make([]byte, 4096)
	for {
		n, err := ls.pt.Read(tmp)
		if n > 0 {
			chunk := append([]byte(nil), tmp[:n]...)
			ls.mu.Lock()
			ls.buf = append(ls.buf, chunk...)
			if len(ls.buf) > 256<<10 {
				ls.buf = ls.buf[len(ls.buf)-(256<<10):]
			}
			ls.info.Updated = time.Now().UnixMilli()
			for ch := range ls.subs {
				select {
				case ch <- chunk:
				default:
				}
			}
			ls.mu.Unlock()
		}
		if err != nil {
			break
		}
	}
	_ = ls.pt.Wait()
	ls.mu.Lock()
	ls.info.Exited = true
	ls.info.Updated = time.Now().UnixMilli()
	ls.closed = true
	for ch := range ls.subs {
		close(ch)
		delete(ls.subs, ch)
	}
	ls.mu.Unlock()
}

func (ls *localSession) status() sessionwire.Info {
	ls.mu.Lock()
	defer ls.mu.Unlock()
	return ls.info
}

func (ls *localSession) rename(name string) (sessionwire.Info, error) {
	name = strings.TrimSpace(name)
	if utf8.RuneCountInString(name) > 80 || !config.Valid(name) {
		return sessionwire.Info{}, errors.New("некорректное имя сессии")
	}
	ls.mu.Lock()
	ls.info.Name = name
	info := ls.info
	ls.mu.Unlock()
	return info, nil
}

func (h *localHub) list() []sessionwire.Info {
	h.mu.Lock()
	defer h.mu.Unlock()
	out := make([]sessionwire.Info, 0, len(h.sessions))
	for _, ls := range h.sessions {
		if info := ls.status(); !info.Exited {
			out = append(out, info)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Started < out[j].Started })
	return out
}

func (h *localHub) get(id string) *localSession {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.sessions[id]
}

func (h *localHub) remove(id string) {
	h.mu.Lock()
	ls := h.sessions[id]
	delete(h.sessions, id)
	h.mu.Unlock()
	if ls != nil {
		_ = ls.pt.Close()
	}
}

func (h *localHub) closeAll() {
	h.mu.Lock()
	all := make([]*localSession, 0, len(h.sessions))
	for id, ls := range h.sessions {
		all = append(all, ls)
		delete(h.sessions, id)
	}
	h.mu.Unlock()
	for _, ls := range all {
		_ = ls.pt.Close()
	}
}

func (s *Server) handleLocalAPI(w http.ResponseWriter, r *http.Request, rest string) {
	parts := strings.Split(rest, "/")
	switch {
	case rest == "catalog" && r.Method == http.MethodGet:
		home, _ := os.UserHomeDir()
		writeJSON(w, http.StatusOK, map[string]any{
			"hosts":     map[string][]string{"local": {home}},
			"agents":    []map[string]string{{"id": "shell", "name": "Локальный терминал"}},
			"personal":  true,
			"canInvite": false,
			"role":      "owner",
			"isAdmin":   false,
			"localPC":   true,
		})
	case rest == "sessions" && r.Method == http.MethodGet:
		writeJSON(w, http.StatusOK, s.local.list())
	case rest == "sessions" && r.Method == http.MethodPost:
		var req struct {
			Dir  string `json:"dir"`
			Name string `json:"name"`
			Cols int    `json:"cols"`
			Rows int    `json:"rows"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 8<<10)).Decode(&req); err != nil && !errors.Is(err, io.EOF) {
			http.Error(w, "некорректный JSON", http.StatusBadRequest)
			return
		}
		info, err := s.local.start(req.Dir, req.Name, req.Cols, req.Rows)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		s.broadcast(map[string]any{"type": "local_sessions", "sessions": s.local.list()})
		writeJSON(w, http.StatusOK, info)
	case len(parts) == 3 && parts[0] == "sessions":
		ls := s.local.get(parts[1])
		if ls == nil {
			http.NotFound(w, r)
			return
		}
		switch parts[2] {
		case "name":
			var req struct {
				Name string `json:"name"`
			}
			if err := json.NewDecoder(io.LimitReader(r.Body, 4<<10)).Decode(&req); err != nil {
				http.Error(w, "некорректный JSON", http.StatusBadRequest)
				return
			}
			info, err := ls.rename(req.Name)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			s.broadcast(map[string]any{"type": "local_sessions", "sessions": s.local.list()})
			writeJSON(w, http.StatusOK, info)
		case "resize":
			var sz struct{ Cols, Rows int }
			if err := json.NewDecoder(io.LimitReader(r.Body, 2<<10)).Decode(&sz); err != nil {
				http.Error(w, "некорректный JSON", http.StatusBadRequest)
				return
			}
			if sz.Cols >= 20 && sz.Cols <= 240 && sz.Rows >= 6 && sz.Rows <= 240 {
				ls.mu.Lock()
				ls.cols, ls.rows = sz.Cols, sz.Rows
				ls.mu.Unlock()
				_ = ls.pt.Resize(ptyio.Size{Cols: sz.Cols, Rows: sz.Rows})
			}
			w.WriteHeader(http.StatusNoContent)
		case "input":
			var in struct {
				Type string `json:"type"`
				Text string `json:"text"`
			}
			if err := json.NewDecoder(io.LimitReader(r.Body, 64<<10)).Decode(&in); err != nil {
				http.Error(w, "некорректный JSON", http.StatusBadRequest)
				return
			}
			if in.Text != "" {
				_, _ = ls.pt.Write([]byte(in.Text))
			}
			w.WriteHeader(http.StatusNoContent)
		case "close":
			s.local.remove(parts[1])
			s.broadcast(map[string]any{"type": "local_sessions", "sessions": s.local.list()})
			w.WriteHeader(http.StatusNoContent)
		case "stream":
			s.streamLocalPTY(w, r, ls)
		default:
			http.NotFound(w, r)
		}
	case rest == "dirs" && r.Method == http.MethodGet:
		home, _ := os.UserHomeDir()
		raw := r.URL.Query().Get("path")
		if raw == "" || raw == "~" {
			raw = home
		} else if strings.HasPrefix(raw, "~/") {
			raw = filepath.Join(home, raw[2:])
		}
		abs := filepath.Clean(raw)
		entries, err := os.ReadDir(abs)
		if err != nil {
			http.Error(w, err.Error(), http.StatusNotFound)
			return
		}
		dirs := make([]string, 0, len(entries))
		for _, e := range entries {
			if e.IsDir() && !strings.HasPrefix(e.Name(), ".") {
				dirs = append(dirs, e.Name())
			}
		}
		sort.Strings(dirs)
		writeJSON(w, http.StatusOK, map[string]any{"path": abs, "parent": filepath.Dir(abs), "dirs": dirs})
	default:
		http.NotFound(w, r)
	}
}

func (s *Server) streamLocalPTY(w http.ResponseWriter, r *http.Request, ls *localSession) {
	upgrader := websocket.Upgrader{CheckOrigin: validLocalOrigin, HandshakeTimeout: 5 * time.Second}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()

	ch := make(chan []byte, 64)
	ls.mu.Lock()
	snapshot := append([]byte(nil), ls.buf...)
	cols, rows, exited := ls.cols, ls.rows, ls.info.Exited
	if !ls.closed {
		ls.subs[ch] = struct{}{}
	}
	ls.mu.Unlock()
	defer func() {
		ls.mu.Lock()
		delete(ls.subs, ch)
		ls.mu.Unlock()
	}()

	if len(snapshot) > 0 || exited {
		b, _ := json.Marshal(map[string]any{"snapshot": true, "data": string(snapshot), "cols": cols, "rows": rows, "exited": exited})
		if conn.WriteMessage(websocket.TextMessage, b) != nil {
			return
		}
		if exited {
			return
		}
	}

	done := make(chan struct{})
	go func() {
		defer close(done)
		for {
			mt, data, err := conn.ReadMessage()
			if err != nil {
				return
			}
			if mt == websocket.TextMessage && string(data) == "ping" {
				_ = conn.WriteMessage(websocket.TextMessage, []byte("pong"))
				continue
			}
			if _, err := ls.pt.Write(data); err != nil {
				return
			}
		}
	}()

	for {
		select {
		case <-done:
			return
		case chunk, ok := <-ch:
			if !ok {
				b, _ := json.Marshal(map[string]any{"data": "", "cols": cols, "rows": rows, "exited": true})
				_ = conn.WriteMessage(websocket.TextMessage, b)
				return
			}
			ls.mu.Lock()
			c, rr := ls.cols, ls.rows
			ls.mu.Unlock()
			b, _ := json.Marshal(map[string]any{"data": string(chunk), "cols": c, "rows": rr, "exited": false})
			if conn.WriteMessage(websocket.TextMessage, b) != nil {
				return
			}
		}
	}
}
