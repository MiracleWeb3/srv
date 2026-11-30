package panel

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"io/fs"
	"mime"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"os/signal"
	"path"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/onboard"
	"srv.local/launcher/internal/ssh"
	webassets "srv.local/launcher/internal/web/assets"
)

type Options struct {
	Listen     string
	ConfigPath string
	Desktop    bool
	NoOpen     bool
	Stdout     io.Writer
}

type ServerSummary struct {
	Host          string `json:"host"`
	Group         string `json:"group"`
	Color         string `json:"color"`
	IsNode        bool   `json:"is_node"`
	Mode          string `json:"mode"`
	OS            string `json:"os,omitempty"`
	Arch          string `json:"arch,omitempty"`
	Reachable     bool   `json:"reachable"`
	LatencyMS     int64  `json:"latency_ms,omitempty"`
	SessionsCount int    `json:"sessions_count"`
	WaitingCount  int    `json:"waiting_count"`
	WorkersCount  int    `json:"workers_count"`
	IsAdmin       bool   `json:"is_admin"`
	Error         string `json:"error,omitempty"`
}

type Server struct {
	cfgPath string
	token   string
	cookie  string
	local   *localHub

	mu     sync.Mutex
	subs   map[chan []byte]struct{}
	closed bool
}

func randomHex(n int) string {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		panic(err)
	}
	return hex.EncodeToString(b)
}

func NewServer(cfgPath string) *Server {
	if cfgPath == "" {
		cfgPath = config.DefaultPath()
	}
	return &Server{
		cfgPath: cfgPath,
		token:   randomHex(24),
		cookie:  "srv_panel_" + randomHex(6),
		local:   newLocalHub(),
		subs:    make(map[chan []byte]struct{}),
	}
}

func (s *Server) Token() string { return s.token }

func (s *Server) Close() {
	s.mu.Lock()
	s.closed = true
	for ch := range s.subs {
		close(ch)
		delete(s.subs, ch)
	}
	s.mu.Unlock()
	s.local.closeAll()
}

func (s *Server) broadcast(msg any) {
	b, err := json.Marshal(msg)
	if err != nil {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for ch := range s.subs {
		select {
		case ch <- b:
		default:
		}
	}
}

func (s *Server) loadConfig() (config.Config, error) {
	return config.LoadOrEmpty(s.cfgPath)
}

func (s *Server) matchToken(got string) bool {
	if got == "" {
		return false
	}
	a := sha256.Sum256([]byte(got))
	b := sha256.Sum256([]byte(s.token))
	return subtle.ConstantTimeCompare(a[:], b[:]) == 1
}

func (s *Server) authed(r *http.Request) bool {
	if auth := strings.TrimSpace(r.Header.Get("Authorization")); strings.HasPrefix(auth, "Bearer ") {
		if s.matchToken(strings.TrimSpace(strings.TrimPrefix(auth, "Bearer "))) {
			return true
		}
	}
	if c, err := r.Cookie(s.cookie); err == nil && s.matchToken(c.Value) {
		return true
	}
	if q := r.URL.Query().Get("token"); q != "" && s.matchToken(q) {
		return true
	}
	return false
}

func isLoopbackHost(hostport string) bool {
	h := hostport
	if parsed, _, err := net.SplitHostPort(hostport); err == nil {
		h = parsed
	}
	h = strings.Trim(strings.ToLower(h), "[]")
	return h == "127.0.0.1" || h == "localhost" || h == "::1"
}

func validLocalOrigin(r *http.Request) bool {
	origin := r.Header.Get("Origin")
	if origin == "" {
		return true
	}
	u, err := url.Parse(origin)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") {
		return false
	}
	return strings.EqualFold(u.Host, r.Host) && isLoopbackHost(u.Host)
}

func (s *Server) Handler() http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !isLoopbackHost(r.Host) {
			http.Error(w, "invalid host", http.StatusForbidden)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' ws: wss:; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; img-src 'self' data:")

		// One-time / URL key exchange for browser & Tauri WebView.
		if r.Method == http.MethodGet && r.URL.Path == "/" && r.URL.Query().Has("key") {
			if !s.matchToken(r.URL.Query().Get("key")) {
				http.Error(w, "Неверный ключ доступа к локальной панели", http.StatusUnauthorized)
				return
			}
			http.SetCookie(w, &http.Cookie{
				Name:     s.cookie,
				Value:    s.token,
				Path:     "/",
				HttpOnly: true,
				SameSite: http.SameSiteStrictMode,
			})
			http.Redirect(w, r, "/", http.StatusFound)
			return
		}

		// Public static shell assets needed before/during load.
		if r.Method == http.MethodGet && !strings.HasPrefix(r.URL.Path, "/api/") {
			name := strings.TrimPrefix(r.URL.Path, "/")
			if name == "" {
				if !s.authed(r) {
					http.Error(w, "Откройте панель по ссылке из команды srv panel", http.StatusUnauthorized)
					return
				}
				name = "index.html"
			} else if !s.authed(r) {
				switch name {
				case "style.css", "icon.svg", "icon-192.png", "icon-512.png", "manifest.json":
				default:
					http.NotFound(w, r)
					return
				}
			}
			serveAsset(w, name)
			return
		}

		if !strings.HasPrefix(r.URL.Path, "/api/") {
			http.NotFound(w, r)
			return
		}
		if (r.Method != http.MethodGet || websocket.IsWebSocketUpgrade(r)) && !validLocalOrigin(r) {
			http.Error(w, "Недопустимый источник", http.StatusForbidden)
			return
		}
		if !s.authed(r) {
			http.Error(w, "Требуется авторизация", http.StatusUnauthorized)
			return
		}

		route := strings.TrimPrefix(r.URL.Path, "/api/")
		switch {
		case route == "panel/meta" && r.Method == http.MethodGet:
			s.handleMeta(w, r)
		case route == "panel/servers" && r.Method == http.MethodGet:
			s.handleServers(w, r)
		case route == "panel/servers/probe" && r.Method == http.MethodPost:
			s.handleProbe(w, r)
		case route == "panel/servers/onboard" && r.Method == http.MethodPost:
			s.handleOnboard(w, r)
		case strings.HasPrefix(route, "panel/servers/") && r.Method == http.MethodDelete:
			s.handleRemoveServer(w, r, strings.TrimPrefix(route, "panel/servers/"))
		case route == "panel/events" && r.Method == http.MethodGet:
			s.handlePanelEvents(w, r)
		case strings.HasPrefix(route, "s/"):
			s.handleServerProxy(w, r, strings.TrimPrefix(route, "s/"))
		default:
			// Fallback: route bare /api/* calls to the first configured node or local-pc.
			host := "local-pc"
			if cfg, err := s.loadConfig(); err == nil {
				for _, srv := range cfg.Servers {
					if srv.IsNode() {
						host = srv.Host
						break
					}
				}
				if host == "local-pc" && len(cfg.Servers) > 0 {
					host = cfg.Servers[0].Host
				}
			}
			s.handleServerProxy(w, r, host+"/"+route)
		}
	})
}

func serveAsset(w http.ResponseWriter, name string) {
	clean := path.Clean("/" + name)
	clean = strings.TrimPrefix(clean, "/")
	if clean == "" || strings.HasSuffix(clean, ".go") {
		http.NotFound(w, nil)
		return
	}
	b, err := fs.ReadFile(webassets.FS, clean)
	if err != nil {
		http.NotFound(w, nil)
		return
	}
	typ := mime.TypeByExtension(path.Ext(clean))
	if clean == "manifest.json" {
		typ = "application/manifest+json"
	} else if typ == "" {
		typ = "application/octet-stream"
	}
	w.Header().Set("Content-Type", typ)
	_, _ = w.Write(b)
}

func writeJSON(w http.ResponseWriter, code int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(code)
	_ = json.NewEncoder(w).Encode(v)
}

func (s *Server) collectSummaries(ctx context.Context) []ServerSummary {
	cfg, err := s.loadConfig()
	if err != nil {
		return []ServerSummary{}
	}
	out := make([]ServerSummary, len(cfg.Servers))
	var wg sync.WaitGroup
	for i, srv := range cfg.Servers {
		wg.Add(1)
		go func(idx int, h config.Server) {
			defer wg.Done()
			mode := h.Mode
			if mode == "" {
				if h.IsNode() {
					mode = "node"
				} else {
					mode = "ssh"
				}
			}
			sum := ServerSummary{
				Host:   h.Host,
				Group:  h.Group,
				Color:  h.Color,
				IsNode: h.IsNode(),
				Mode:   mode,
				OS:     h.OS,
				Arch:   h.Arch,
			}
			start := time.Now()
			qctx, cancel := context.WithTimeout(ctx, 4*time.Second)
			defer cancel()
			if h.IsNode() {
				cl := nodeclient.For(h)
				cat, catErr := cl.Catalog(qctx)
				if catErr != nil {
					sum.Error = catErr.Error()
					out[idx] = sum
					return
				}
				sum.Reachable = true
				sum.LatencyMS = max(int64(1), time.Since(start).Milliseconds())
				sum.IsAdmin = cat.IsAdmin || cat.CanInvite || cat.Role == "owner"
				if rows, err := cl.ListSessions(qctx, false); err == nil {
					for _, row := range rows {
						if row.Exited {
							continue
						}
						sum.SessionsCount++
						if row.Waiting {
							sum.WaitingCount++
						}
					}
				}
				if sum.IsAdmin {
					if grants, err := cl.ListGrants(qctx); err == nil {
						sum.WorkersCount = len(grants)
					}
				}
			} else {
				rows, err := ssh.ListSessions(h.Host)
				if err != nil {
					sum.Error = err.Error()
				} else {
					sum.Reachable = true
					sum.LatencyMS = max(int64(1), time.Since(start).Milliseconds())
					for _, row := range rows {
						if !row.Exited {
							sum.SessionsCount++
						}
					}
				}
			}
			out[idx] = sum
		}(i, srv)
	}
	wg.Wait()
	return out
}

func (s *Server) handleMeta(w http.ResponseWriter, r *http.Request) {
	cfg, err := s.loadConfig()
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	servers := make([]ServerSummary, 0, len(cfg.Servers))
	for _, h := range cfg.Servers {
		mode := h.Mode
		if mode == "" {
			if h.IsNode() {
				mode = "node"
			} else {
				mode = "ssh"
			}
		}
		servers = append(servers, ServerSummary{
			Host:   h.Host,
			Group:  h.Group,
			Color:  h.Color,
			IsNode: h.IsNode(),
			Mode:   mode,
			OS:     h.OS,
			Arch:   h.Arch,
		})
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"panelMode": true,
		"os":        runtime.GOOS,
		"arch":      runtime.GOARCH,
		"servers":   servers,
		"local": map[string]any{
			"host":           "local-pc",
			"sessions_count": len(s.local.list()),
		},
	})
}

func (s *Server) handleServers(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.collectSummaries(r.Context()))
}

func (s *Server) handleProbe(w http.ResponseWriter, r *http.Request) {
	var req onboard.ProbeRequest
	if err := json.NewDecoder(io.LimitReader(r.Body, 16<<10)).Decode(&req); err != nil {
		http.Error(w, "некорректный JSON", http.StatusBadRequest)
		return
	}
	res, err := onboard.Probe(r.Context(), req.Target, req.Alias)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadGateway)
		return
	}
	writeJSON(w, http.StatusOK, res)
}

func (s *Server) handleOnboard(w http.ResponseWriter, r *http.Request) {
	var req onboard.InstallRequest
	if err := json.NewDecoder(io.LimitReader(r.Body, 16<<10)).Decode(&req); err != nil {
		http.Error(w, "некорректный JSON", http.StatusBadRequest)
		return
	}
	flusher, ok := w.(http.Flusher)
	if !ok {
		http.Error(w, "streaming unsupported", http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "text/event-stream")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(http.StatusOK)

	sendEvent := func(ev onboard.ProgressEvent) {
		b, _ := json.Marshal(ev)
		_, _ = fmt.Fprintf(w, "data: %s\n\n", b)
		flusher.Flush()
	}

	srv, err := onboard.Install(r.Context(), s.cfgPath, req, sendEvent)
	if err != nil {
		sendEvent(onboard.ProgressEvent{Step: "done", Label: "Ошибка установки", Status: "error", Detail: err.Error()})
		return
	}
	safeSrv := srv
	safeSrv.Token = ""
	sendEvent(onboard.ProgressEvent{Step: "done", Label: "Готово", Status: "done", Detail: srv.Host, Server: &safeSrv})
	s.broadcast(map[string]any{"type": "servers_changed"})
}

func (s *Server) handleRemoveServer(w http.ResponseWriter, r *http.Request, host string) {
	host = strings.TrimSpace(host)
	if !config.Alias.MatchString(host) {
		http.Error(w, "некорректный алиас", http.StatusBadRequest)
		return
	}
	if _, err := config.RemoveServer(s.cfgPath, host); err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	s.broadcast(map[string]any{"type": "servers_changed"})
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handlePanelEvents(w http.ResponseWriter, r *http.Request) {
	upgrader := websocket.Upgrader{
		CheckOrigin:      validLocalOrigin,
		HandshakeTimeout: 5 * time.Second,
	}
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

	ch := make(chan []byte, 32)
	s.mu.Lock()
	if !s.closed {
		s.subs[ch] = struct{}{}
	}
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.subs, ch)
		s.mu.Unlock()
	}()

	sendSnapshot := func() error {
		summaries := s.collectSummaries(ctx)
		b, err := json.Marshal(map[string]any{
			"type":    "fleet",
			"servers": summaries,
			"local":   s.local.list(),
		})
		if err != nil {
			return err
		}
		_ = conn.SetWriteDeadline(time.Now().Add(8 * time.Second))
		return conn.WriteMessage(websocket.TextMessage, b)
	}

	if err := sendSnapshot(); err != nil {
		return
	}
	ticker := time.NewTicker(4 * time.Second)
	defer ticker.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case msg, ok := <-ch:
			if !ok {
				return
			}
			_ = conn.SetWriteDeadline(time.Now().Add(8 * time.Second))
			if err := conn.WriteMessage(websocket.TextMessage, msg); err != nil {
				return
			}
		case <-ticker.C:
			if err := sendSnapshot(); err != nil {
				return
			}
		}
	}
}

func openBrowser(rawURL string) {
	var cmd *exec.Cmd
	switch runtime.GOOS {
	case "darwin":
		cmd = exec.Command("open", rawURL)
	case "windows":
		cmd = exec.Command("rundll32", "url.dll,FileProtocolHandler", rawURL)
	default:
		cmd = exec.Command("xdg-open", rawURL)
	}
	_ = cmd.Start()
}

// RunCLI starts the local multi-server control plane (`srv panel`).
func RunCLI(args []string) error {
	f := flag.NewFlagSet("srv panel", flag.ContinueOnError)
	var opts Options
	f.StringVar(&opts.Listen, "listen", "127.0.0.1:0", "локальный адрес (127.0.0.1:порт)")
	f.BoolVar(&opts.Desktop, "desktop", false, "режим sidecar для SRV Desktop (JSON handshake)")
	f.BoolVar(&opts.NoOpen, "no-open", false, "не открывать браузер автоматически")
	if err := f.Parse(args); err != nil {
		return err
	}
	if f.NArg() != 0 {
		return errors.New("использование: srv panel [--listen 127.0.0.1:0] [--no-open] [--desktop]")
	}
	opts.ConfigPath = config.DefaultPath()
	opts.Stdout = os.Stdout
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	return Run(ctx, opts)
}

func Run(ctx context.Context, opts Options) error {
	if opts.Listen == "" {
		opts.Listen = "127.0.0.1:0"
	}
	if !isLoopbackHost(opts.Listen) {
		return errors.New("srv panel разрешает слушать только loopback-адрес (127.0.0.1 / localhost)")
	}
	if opts.Stdout == nil {
		opts.Stdout = os.Stdout
	}
	ln, err := net.Listen("tcp", opts.Listen)
	if err != nil {
		return err
	}
	defer ln.Close()

	srv := NewServer(opts.ConfigPath)
	defer srv.Close()

	addr := ln.Addr().(*net.TCPAddr)
	panelURL := fmt.Sprintf("http://127.0.0.1:%d/?key=%s", addr.Port, srv.Token())

	httpSrv := &http.Server{
		Handler:           srv.Handler(),
		ReadHeaderTimeout: 5 * time.Second,
		IdleTimeout:       90 * time.Second,
	}

	runCtx, cancel := context.WithCancel(ctx)
	defer cancel()

	if opts.Desktop {
		// Sidecar mode: print single JSON handshake line and exit if parent closes stdin.
		_ = json.NewEncoder(opts.Stdout).Encode(map[string]any{
			"url":   panelURL,
			"port":  addr.Port,
			"token": srv.Token(),
		})
		go func() {
			_, _ = io.Copy(io.Discard, os.Stdin)
			cancel()
		}()
	} else {
		fmt.Fprintf(opts.Stdout, "◆ SRV Panel · %s\n", panelURL)
		if !opts.NoOpen {
			openBrowser(panelURL)
		}
	}

	errCh := make(chan error, 1)
	go func() {
		if err := httpSrv.Serve(ln); err != nil && !errors.Is(err, http.ErrServerClosed) {
			errCh <- err
		}
		close(errCh)
	}()

	select {
	case <-runCtx.Done():
		shutCtx, shutCancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer shutCancel()
		_ = httpSrv.Shutdown(shutCtx)
		return nil
	case err := <-errCh:
		return err
	}
}
