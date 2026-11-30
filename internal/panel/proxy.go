package panel

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httputil"
	"net/url"
	"strings"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
	"srv.local/launcher/internal/ssh"
)

func (s *Server) handleServerProxy(w http.ResponseWriter, r *http.Request, tail string) {
	host, rest, ok := strings.Cut(tail, "/")
	if !ok || host == "" || rest == "" {
		http.NotFound(w, r)
		return
	}
	if host == "local-pc" {
		s.handleLocalAPI(w, r, rest)
		return
	}
	cfg, err := s.loadConfig()
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	srv, found := cfg.Host(host)
	if !found {
		http.Error(w, "сервер не найден в config.yaml", http.StatusNotFound)
		return
	}
	if srv.IsNode() {
		s.proxyToNode(w, r, srv, rest)
		return
	}
	s.handleSSHBridge(w, r, cfg, srv, rest)
}

func (s *Server) proxyToNode(w http.ResponseWriter, r *http.Request, srv config.Server, rest string) {
	target, err := url.Parse(strings.TrimRight(srv.URL, "/"))
	if err != nil {
		http.Error(w, "некорректный URL узла", http.StatusBadGateway)
		return
	}
	if websocket.IsWebSocketUpgrade(r) {
		s.proxyNodeWS(w, r, target, srv.Token, rest)
		return
	}
	proxy := &httputil.ReverseProxy{
		Director: func(req *http.Request) {
			req.URL.Scheme = target.Scheme
			req.URL.Host = target.Host
			req.URL.Path = "/api/" + rest
			req.URL.RawPath = ""
			req.Host = target.Host
			req.Header.Del("Cookie")
			req.Header.Del("Origin")
			req.Header.Set("Authorization", "Bearer "+srv.Token)
		},
		ErrorHandler: func(rw http.ResponseWriter, _ *http.Request, e error) {
			http.Error(rw, "узел "+srv.Host+" недоступен: "+e.Error(), http.StatusBadGateway)
		},
	}
	proxy.ServeHTTP(w, r)
}

func (s *Server) proxyNodeWS(w http.ResponseWriter, r *http.Request, target *url.URL, token, rest string) {
	wsURL := *target
	if wsURL.Scheme == "https" {
		wsURL.Scheme = "wss"
	} else {
		wsURL.Scheme = "ws"
	}
	wsURL.Path = "/api/" + rest
	wsURL.RawQuery = r.URL.RawQuery

	dialer := websocket.Dialer{
		Proxy:             http.ProxyFromEnvironment,
		HandshakeTimeout:  10 * time.Second,
		EnableCompression: true,
		TLSClientConfig:   &tls.Config{NextProtos: []string{"http/1.1"}},
	}
	hdr := http.Header{"Authorization": []string{"Bearer " + token}}
	upstream, resp, err := dialer.DialContext(r.Context(), wsURL.String(), hdr)
	if err != nil {
		code := http.StatusBadGateway
		if resp != nil {
			code = resp.StatusCode
			_ = resp.Body.Close()
		}
		http.Error(w, "WS узла недоступен: "+err.Error(), code)
		return
	}
	defer upstream.Close()

	upgrader := websocket.Upgrader{
		CheckOrigin:      validLocalOrigin,
		HandshakeTimeout: 5 * time.Second,
	}
	downstream, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer downstream.Close()

	errCh := make(chan error, 2)
	pump := func(dst, src *websocket.Conn) {
		for {
			mt, msg, err := src.ReadMessage()
			if err != nil {
				errCh <- err
				return
			}
			if err := dst.WriteMessage(mt, msg); err != nil {
				errCh <- err
				return
			}
		}
	}
	go pump(downstream, upstream)
	go pump(upstream, downstream)
	<-errCh
}

func (s *Server) handleSSHBridge(w http.ResponseWriter, r *http.Request, cfg config.Config, srv config.Server, rest string) {
	parts := strings.Split(rest, "/")
	switch {
	case rest == "catalog" && r.Method == http.MethodGet:
		dirs := []string{"~"}
		for _, p := range srv.Repos() {
			dirs = append(dirs, p.Dir)
		}
		agentList := agents.Defaults()
		agentList = append(agentList, agents.Agent{ID: "shell", Name: "Обычный терминал"})
		writeJSON(w, http.StatusOK, map[string]any{
			"hosts":     map[string][]string{"local": dirs},
			"agents":    agentList,
			"personal":  true,
			"canInvite": false,
			"role":      "owner",
			"isAdmin":   false,
			"sshOnly":   true,
		})
	case rest == "sessions" && r.Method == http.MethodGet:
		var rows []sessionwire.Info
		var err error
		if r.URL.Query().Get("preview") == "1" {
			rows, err = ssh.PreviewSessions(srv.Host)
		} else {
			rows, err = ssh.ListSessions(srv.Host)
		}
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		if rows == nil {
			rows = []sessionwire.Info{}
		}
		writeJSON(w, http.StatusOK, rows)
	case rest == "sessions" && r.Method == http.MethodPost:
		var req struct {
			Dir   string `json:"dir"`
			Agent string `json:"agent"`
			Name  string `json:"name"`
			Cols  int    `json:"cols"`
			Rows  int    `json:"rows"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 16<<10)).Decode(&req); err != nil {
			http.Error(w, "некорректный JSON", http.StatusBadRequest)
			return
		}
		if req.Dir == "" {
			req.Dir = "~"
		}
		j := ssh.Job{Host: srv.Host, Dir: req.Dir, Name: req.Agent, SessionName: req.Name}
		if a, ok := agents.Lookup(req.Agent); ok {
			j.Args = a.Command
		}
		row, err := j.CreateSession(ptyio.Size{Cols: req.Cols, Rows: req.Rows})
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		writeJSON(w, http.StatusOK, row)
	case len(parts) == 3 && parts[0] == "sessions" && parts[2] == "name" && r.Method == http.MethodPost:
		var req struct {
			Name string `json:"name"`
		}
		if err := json.NewDecoder(io.LimitReader(r.Body, 4<<10)).Decode(&req); err != nil {
			http.Error(w, "некорректный JSON", http.StatusBadRequest)
			return
		}
		if err := ssh.RenameSession(srv.Host, parts[1], req.Name); err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		writeJSON(w, http.StatusOK, map[string]string{"id": parts[1], "name": strings.TrimSpace(req.Name)})
	case len(parts) == 3 && parts[0] == "sessions" && parts[2] == "close" && r.Method == http.MethodPost:
		if err := ssh.KillSession(srv.Host, parts[1]); err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	case len(parts) == 3 && parts[0] == "sessions" && (parts[2] == "restart" || parts[2] == "shell") && r.Method == http.MethodPost:
		if err := ssh.ChangeSession(srv.Host, parts[1], parts[2]); err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	case len(parts) == 3 && parts[0] == "sessions" && parts[2] == "stream" && websocket.IsWebSocketUpgrade(r):
		s.streamSSHSession(w, r, srv.Host, parts[1])
	case rest == "events" && websocket.IsWebSocketUpgrade(r):
		s.streamSSHEvents(w, r, srv.Host)
	default:
		http.Error(w, "для этой функции разверните HTTPS-узел (Smart Onboarding) на "+srv.Host, http.StatusNotImplemented)
	}
}

func (s *Server) streamSSHSession(w http.ResponseWriter, r *http.Request, host, id string) {
	att, err := ssh.AttachSession(host, id, ptyio.Size{Cols: 100, Rows: 30})
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadGateway)
		return
	}
	defer att.Close()

	upgrader := websocket.Upgrader{CheckOrigin: validLocalOrigin, HandshakeTimeout: 5 * time.Second}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()

	go func() {
		defer cancel()
		for {
			mt, data, err := conn.ReadMessage()
			if err != nil {
				return
			}
			if mt == websocket.TextMessage {
				var msg struct {
					Type string `json:"type"`
					Cols int    `json:"cols"`
					Rows int    `json:"rows"`
				}
				if json.Unmarshal(data, &msg) == nil && msg.Type == "resize" && msg.Cols > 0 && msg.Rows > 0 {
					_ = att.Resize(ptyio.Size{Cols: msg.Cols, Rows: msg.Rows})
					continue
				}
				if string(data) == "ping" {
					_ = conn.WriteMessage(websocket.TextMessage, []byte("pong"))
					continue
				}
			}
			if _, err := att.Write(data); err != nil {
				return
			}
		}
	}()

	buf := make([]byte, 8192)
	for {
		n, err := att.Read(buf)
		if n > 0 {
			frame, _ := json.Marshal(map[string]any{"data": string(buf[:n]), "cols": 100, "rows": 30, "exited": false})
			if werr := conn.WriteMessage(websocket.TextMessage, frame); werr != nil {
				return
			}
		}
		if err != nil || ctx.Err() != nil {
			return
		}
	}
}

func (s *Server) streamSSHEvents(w http.ResponseWriter, r *http.Request, host string) {
	upgrader := websocket.Upgrader{CheckOrigin: validLocalOrigin, HandshakeTimeout: 5 * time.Second}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	go func() {
		defer cancel()
		for {
			if _, _, err := conn.ReadMessage(); err != nil {
				return
			}
		}
	}()

	send := func() error {
		rows, err := ssh.ListSessions(host)
		if err != nil {
			return nil
		}
		if rows == nil {
			rows = []sessionwire.Info{}
		}
		b, _ := json.Marshal(map[string]any{"type": "sessions", "sessions": rows})
		_ = conn.SetWriteDeadline(time.Now().Add(8 * time.Second))
		return conn.WriteMessage(websocket.TextMessage, b)
	}
	if err := send(); err != nil {
		return
	}
	ticker := time.NewTicker(3 * time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			if err := send(); err != nil {
				return
			}
		}
	}
}
