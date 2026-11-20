//go:build !windows

package web

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"embed"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"mime"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"path"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gorilla/websocket"
)

//go:embed assets
var assets embed.FS

func secret(n int) string {
	b := make([]byte, n)
	if _, e := rand.Read(b); e != nil {
		panic(e)
	}
	return hex.EncodeToString(b)
}

type attempt struct {
	count int
	until time.Time
}
type server struct {
	personal   bool
	worker     bool
	ownerProxy *httputil.ReverseProxy
	cfg        settings
	h          *hub
	mu         sync.Mutex
	failures   map[string]attempt
	retire     chan struct{}
	pairs      map[[32]byte]time.Time
	proxy      *httputil.ReverseProxy
	nextSweep  time.Time
}

func (s *server) cookieValue(payload string) string {
	mac := hmac.New(sha256.New, []byte(s.cfg.Signing))
	mac.Write([]byte(payload))
	return payload + "." + base64.RawURLEncoding.EncodeToString(mac.Sum(nil))
}
func (s *server) cookieName() string {
	if s.cfg.TeamKey != "" {
		return "__Host-srv-access"
	}
	return "__Secure-srv"
}
func (s *server) role(r *http.Request) string {
	c, err := r.Cookie(s.cookieName())
	if err != nil {
		return ""
	}
	payload, _, ok := strings.Cut(c.Value, ".")
	if !ok || !hmac.Equal([]byte(c.Value), []byte(s.cookieValue(payload))) {
		return ""
	}
	role, stamp, tagged := strings.Cut(payload, ":")
	if !tagged {
		if s.cfg.TeamKey != "" {
			return ""
		}
		role, stamp = "owner", payload
	}
	if role != "owner" && (role != "team" || s.cfg.TeamKey == "") {
		return ""
	}
	stamp, _, _ = strings.Cut(stamp, ":")
	end, err := strconv.ParseInt(stamp, 10, 64)
	if err != nil || end <= time.Now().Unix() {
		return ""
	}
	return role
}
func (s *server) browserViewer(r *http.Request, role string) viewer {
	v := viewer{role: role}
	if role == "team" {
		if c, err := r.Cookie(s.cookieName()); err == nil {
			payload, _, _ := strings.Cut(c.Value, ".")
			fields := strings.Split(payload, ":")
			if len(fields) == 3 && sessionID.MatchString(fields[2]) {
				v.id = fields[2]
			}
		}
	}
	return v
}
func (s *server) setBrowserCookie(w http.ResponseWriter, r *http.Request, role string, expiry time.Time) {
	path := s.prefix(role)
	if s.cfg.TeamKey != "" {
		path = "/"
	}
	payload := role + ":" + strconv.FormatInt(expiry.Unix(), 10)
	if role == "team" {
		id := s.browserViewer(r, s.role(r)).id
		if id == "" {
			id = secret(16)
		}
		payload += ":" + id
	}
	http.SetCookie(w, &http.Cookie{Name: s.cookieName(), Value: s.cookieValue(payload), Path: path, Expires: expiry, MaxAge: int((time.Until(expiry) + time.Second - 1) / time.Second), Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode})
}
func (s *server) auth(r *http.Request) bool { return s.role(r) != "" }
func (s *server) prefix(role string) string {
	if s.cfg.TeamKey != "" && role == "team" {
		return "/team/"
	}
	return "/" + s.cfg.Path + "/"
}
func clientIP(r *http.Request) string {
	host, _, _ := net.SplitHostPort(r.RemoteAddr)
	if ip := net.ParseIP(host); ip != nil && ip.IsLoopback() {
		chain := strings.Split(r.Header.Get("X-Forwarded-For"), ",")
		if from := net.ParseIP(strings.TrimSpace(chain[len(chain)-1])); from != nil {
			return from.String()
		}
	}
	return host
}

// A pairing link is issued only through the service owner's Unix socket.
func (s *server) pair() string {
	token := secret(32)
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.pairs == nil {
		s.pairs = make(map[[32]byte]time.Time)
	}
	now := time.Now()
	for key, end := range s.pairs {
		if !now.Before(end) {
			delete(s.pairs, key)
		}
	}
	s.pairs[sha256.Sum256([]byte(token))] = now.Add(time.Hour)
	return s.cfg.address() + "#pair=" + token
}
func (s *server) login(w http.ResponseWriter, r *http.Request) {
	var v struct {
		Key  string `json:"key"`
		Pair string `json:"pair"`
	}
	if !decode(w, r, &v) {
		return
	}
	s.authenticate(w, r, v.Key, v.Pair, false)
}
func (s *server) authenticate(w http.ResponseWriter, r *http.Request, key, pair string, redirect bool) {
	ip := clientIP(r)
	now := time.Now()
	s.mu.Lock()
	defer s.mu.Unlock()
	if !now.Before(s.nextSweep) {
		for k, v := range s.failures {
			if !now.Before(v.until) {
				delete(s.failures, k)
			}
		}
		s.nextSweep = now.Add(time.Minute)
	}
	a := s.failures[ip]
	if !now.Before(a.until) {
		a = attempt{}
	}
	deny := func() {
		w.Header().Set("Retry-After", strconv.Itoa(max(1, int(time.Until(a.until).Seconds())+1)))
		http.Error(w, "Попробуйте позже", 429)
	}
	if a.count >= 5 {
		deny()
		return
	}
	got, want, team := sha256.Sum256([]byte(key)), sha256.Sum256([]byte(s.cfg.Key)), sha256.Sum256([]byte(s.cfg.TeamKey))
	valid := key != "" && subtle.ConstantTimeCompare(got[:], want[:]) == 1
	role := "owner"
	if s.cfg.TeamKey != "" && subtle.ConstantTimeCompare(got[:], team[:]) == 1 {
		role = "team"
		valid = true
	}
	if !valid && pair == "" {
		pair = key
	}
	if pair != "" {
		supplied := sha256.Sum256([]byte(pair))
		valid = now.Before(s.pairs[supplied])
		if valid {
			delete(s.pairs, supplied)
			if s.cfg.TeamKey != "" {
				role = "team"
			}
		}
	}
	if !valid {
		a.count++
		a.until = now.Add(15 * time.Minute)
		s.failures[ip] = a
		if a.count >= 5 {
			deny()
		} else {
			http.Error(w, "Неверный ключ", 401)
		}
		return
	}
	delete(s.failures, ip)
	expiry := now.Add(365 * 24 * time.Hour)
	s.setBrowserCookie(w, r, role, expiry)
	w.Header().Set("Location", s.prefix(role))
	if redirect {
		http.Redirect(w, r, s.prefix(role), http.StatusSeeOther)
		return
	}
	w.WriteHeader(204)
}
func decode(w http.ResponseWriter, r *http.Request, v any) bool {
	typ, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if typ != "application/json" {
		http.Error(w, "Ожидается JSON", 415)
		return false
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 768<<10))
	d.DisallowUnknownFields()
	if d.Decode(v) != nil || d.Decode(new(any)) != io.EOF {
		http.Error(w, "Некорректный JSON", 400)
		return false
	}
	return true
}
func jsonOut(w http.ResponseWriter, v any) {
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(v)
}
func missing(w http.ResponseWriter) { w.WriteHeader(http.StatusNotFound) }
func (s *server) handler(private bool) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; img-src 'self' data:")
		prefix := "/" + s.cfg.Path + "/"
		if private && r.Method == "POST" && r.URL.Path == "/api/pair" {
			jsonOut(w, s.pair())
			return
		}
		role := s.role(r)
		v := s.browserViewer(r, role)
		if private {
			v = viewer{role: "owner"}
			if forwarded, ok := r.Context().Value(viewerKey{}).(viewer); ok {
				v = forwarded
			}
		}
		if !private && strings.EqualFold(r.Host, s.cfg.Domain) {
			if r.Method == http.MethodGet && r.URL.Query().Has("key") && (r.URL.Path == "/" || r.URL.Path == prefix) {
				s.authenticate(w, r, r.URL.Query().Get("key"), "", true)
				return
			}
			if r.URL.Path == "/" && s.cfg.DomainEntry && (r.Method == "GET" || r.Method == "HEAD") {
				http.Redirect(w, r, s.prefix(role), http.StatusFound)
				return
			}
			prefix = s.prefix(role)
			if role == "" && s.cfg.TeamKey != "" && strings.HasPrefix(r.URL.Path, "/team/") {
				prefix = "/team/"
			}
		}
		if private {
			prefix = "/"
		}
		if !strings.HasPrefix(r.URL.Path, prefix) || (!private && !strings.EqualFold(r.Host, s.cfg.Domain)) {
			missing(w)
			return
		}
		route := strings.TrimPrefix(r.URL.Path, prefix)
		if !private {
			if route == "login" && r.Method == "POST" {
				if !sameOrigin(r) {
					http.Error(w, "Недопустимый источник", 403)
					return
				}
				s.login(w, r)
				return
			}
			if r.Method == "GET" {
				switch route {
				case "":
					name := "login.html"
					if s.auth(r) {
						name = "index.html"
						if role == "team" && v.id == "" {
							s.setBrowserCookie(w, r, role, time.Now().Add(365*24*time.Hour))
						}
					}
					asset(w, name)
					return
				case "login.js", "viewport.js", "style.css", "icon.svg", "icon-192.png", "icon-512.png", "manifest.json", "sw.js":
					asset(w, route)
					return
				case "app.js", "reader.js", "controls.js", "composer.js", "outbox.js", "geometry.js", "vendor/xterm.css", "vendor/xterm.js", "vendor/addon-web-links.js":
					if s.auth(r) {
						asset(w, route)
					} else {
						missing(w)
					}
					return
				}
			}
		}
		if !strings.HasPrefix(route, "api/") {
			missing(w)
			return
		}
		route = strings.TrimPrefix(route, "api/")
		parts := strings.Split(route, "/")
		known := ((route == "catalog" || route == "dirs") && r.Method == "GET") || (route == "sessions" && (r.Method == "POST" || r.Method == "GET"))
		if len(parts) == 3 && parts[0] == "sessions" && sessionID.MatchString(parts[1]) {
			switch parts[2] {
			case "stream":
				known = r.Method == "GET"
			case "input", "png", "close", "restart", "resize", "redraw", "shell", "visibility":
				known = r.Method == "POST"
			}
		}
		if private && r.Method == http.MethodGet {
			if route == "visible-sessions" && s.worker {
				jsonOut(w, s.visibleSessions(v, r.URL.Query().Get("preview") == "1"))
				return
			}
			if len(parts) == 2 && parts[0] == "session-access" && s.worker {
				p := s.h.get(parts[1])
				if p == nil || !s.visible(p, v) {
					missing(w)
					return
				}
				jsonOut(w, s.sessionInfo(p, v, false))
				return
			}
		}
		if route == "team-invite" && role == "owner" && s.ownerProxy != nil && r.Method == "POST" {
			known = true
		}
		if !known {
			missing(w)
			return
		}
		if !private && (r.Method != "GET" || websocket.IsWebSocketUpgrade(r)) && !sameOrigin(r) {
			http.Error(w, "Недопустимый источник", 403)
			return
		}
		if !private && (!s.auth(r) || role == "team" && v.id == "") {
			http.Error(w, "Войдите снова", 401)
			return
		}
		if route == "team-invite" {
			jsonOut(w, s.cfg.address()+"?key="+url.QueryEscape(s.cfg.TeamKey))
			return
		}
		if s.proxy != nil {
			s.gateway(w, r, route, parts, v)
			return
		}
		if route == "catalog" && r.Method == "GET" {
			jsonOut(w, map[string]any{"hosts": s.h.hosts, "agents": s.h.agents, "personal": s.personal, "canInvite": s.personal})
			return
		}
		if route == "dirs" {
			s.h.folders(w, r)
			return
		}
		if route == "sessions" {
			switch r.Method {
			case "GET":
				jsonOut(w, s.visibleSessions(v, r.URL.Query().Get("preview") == "1"))
				return
			case "POST":
				var l Launch
				if !decode(w, r, &l) {
					return
				}
				sess, e := s.h.startOwned(l, nil, v.id)
				if e != nil {
					http.Error(w, e.Error(), 400)
				} else {
					if r.Context().Value(releaseToTeamKey{}) == true {
						s.h.setVisibility(sess, true)
					}
					jsonOut(w, s.sessionInfo(sess, v, false))
				}
				return
			}
		}
		if len(parts) != 3 {
			missing(w)
			return
		}
		sess := s.h.get(parts[1])
		if sess == nil || !s.visible(sess, v) {
			missing(w)
			return
		}
		if parts[2] == "stream" && r.Method == "GET" {
			s.stream(w, r, sess, private, v)
			return
		}
		if r.Method != "POST" || !s.writable(sess, v) {
			missing(w)
			return
		}
		switch parts[2] {
		case "visibility":
			if !s.canShare(sess, v) {
				missing(w)
				return
			}
			var visibility struct {
				Shared bool `json:"shared"`
			}
			if !decode(w, r, &visibility) {
				return
			}
			if !s.h.setVisibility(sess, visibility.Shared) {
				http.Error(w, "сессия уже изменилась", 409)
				return
			}
			jsonOut(w, s.sessionInfo(sess, v, false))
		case "shell", "restart":
			next, err := s.h.changeAgent(sess, parts[2] == "shell")
			if err != nil {
				http.Error(w, err.Error(), 409)
				return
			}
			jsonOut(w, s.sessionInfo(next, v, false))
		case "input":
			var in input
			if !decode(w, r, &in) {
				return
			}
			if revision := r.Header.Get("X-Srv-Revision"); in.Type == "prompt" && revision != "" {
				info := sess.status()
				if revision != info.Revision || (r.Header.Get("X-Srv-Shell") == "1") != info.Shell {
					http.Error(w, "Терминал изменился. Промпт оставлен в очереди.", 409)
					return
				}
			}
			if e := sess.writeOnce(in, r.Header.Get("Idempotency-Key")); e != nil {
				http.Error(w, e.Error(), 409)
				return
			}
			w.WriteHeader(204)
		case "resize":
			var size struct{ Cols, Rows int }
			if !decode(w, r, &size) {
				return
			}
			if err := sess.resize(size.Cols, size.Rows); err != nil {
				http.Error(w, err.Error(), 400)
				return
			}
			w.WriteHeader(204)
		case "redraw":
			if err := sess.redraw(); err != nil {
				http.Error(w, err.Error(), 409)
				return
			}
			w.WriteHeader(204)
		case "png":
			p, e := upload(w, r, sess.status().Host)
			if e != nil {
				http.Error(w, e.Error(), 400)
				return
			}
			jsonOut(w, map[string]string{"path": p})
		case "close":
			s.h.remove(parts[1])
			w.WriteHeader(204)
		default:
			missing(w)
		}
	})
}
func sameOrigin(r *http.Request) bool {
	u, e := url.Parse(r.Header.Get("Origin"))
	return e == nil && u.Scheme == "https" && strings.EqualFold(u.Host, r.Host)
}
func asset(w http.ResponseWriter, name string) {
	b, e := fs.ReadFile(assets, "assets/"+name)
	if e != nil {
		missing(w)
		return
	}
	typ := mime.TypeByExtension(path.Ext(name))
	if name == "manifest.json" {
		typ = "application/manifest+json"
	}
	w.Header().Set("Content-Type", typ)
	w.Write(b)
}
func (s *server) stream(w http.ResponseWriter, r *http.Request, p *session, private bool, vScope viewer) {
	retire := s.retire
	if private {
		retire = nil
	}
	// Public Origin and session cookie were checked before the upgrade.
	upgrader := websocket.Upgrader{CheckOrigin: func(*http.Request) bool { return true }, HandshakeTimeout: 5 * time.Second}
	conn, e := upgrader.Upgrade(w, r, nil)
	if e != nil {
		return
	}
	defer conn.Close()
	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	mobile := r.URL.Query().Get("v") == "2"
	desktop := private && mobile && r.URL.Query().Get("client") == "desktop"
	replies := make(chan string, 1)
	var screen *streamScreen
	if mobile {
		screen = &streamScreen{desktop: desktop}
	}
	conn.SetReadLimit(160 << 10)
	conn.SetReadDeadline(time.Now().Add(70 * time.Second))
	conn.SetPongHandler(func(string) error { return conn.SetReadDeadline(time.Now().Add(70 * time.Second)) })
	go func() {
		defer cancel()
		for {
			typ, b, e := conn.ReadMessage()
			if e != nil {
				return
			}
			var v input
			if typ == websocket.BinaryMessage {
				v = input{"raw", string(b)}
			} else if json.Unmarshal(b, &v) != nil {
				return
			}
			if mobile && v.Type == "ping" {
				if len(v.Text) > 64 {
					return
				}
				select {
				case replies <- v.Text:
				case <-ctx.Done():
					return
				}
				continue
			}
			if !s.writable(p, vScope) || p.write(v) != nil {
				return
			}
		}
	}()
	ticker := time.NewTicker(15 * time.Second)
	defer ticker.Stop()
	var seq uint64
	first := true
	interval := 40 * time.Millisecond
	if desktop {
		interval = time.Second / 60
	}
	for {
		if !s.visible(p, vScope) {
			return
		}
		f, next, change := p.screenFrame(seq, first, screen)
		first = false
		seq = next
		nextFrame := time.Now().Add(interval)
		conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
		if conn.WriteJSON(f) != nil || f.Exited {
			return
		}
	wait:
		for {
			select {
			case <-retire:
				return
			case <-change:
				break wait
			case <-ctx.Done():
				return
			case nonce := <-replies:
				conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
				if conn.WriteJSON(map[string]string{"type": "pong", "text": nonce}) != nil {
					return
				}
			case <-ticker.C:
				if mobile {
					conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
					if conn.WriteJSON(map[string]string{"type": "ping"}) != nil {
						return
					}
				}
				if conn.WriteControl(websocket.PingMessage, nil, time.Now().Add(4*time.Second)) != nil {
					return
				}
			}
		}
		delay := interval
		if desktop {
			delay = time.Until(nextFrame)
		}
		if delay > 0 {
			timer := time.NewTimer(delay)
			select {
			case <-timer.C:
			case <-ctx.Done():
				timer.Stop()
				return
			}
		}
	}
}

func loopback(address string) error {
	h, p, e := net.SplitHostPort(address)
	if e != nil {
		return e
	}
	ip := net.ParseIP(h)
	port, e := strconv.Atoi(p)
	if e != nil || port < 1 || port > 65535 || ip == nil || !ip.IsLoopback() {
		return errors.New("--listen должен быть числовым loopback-адресом с портом")
	}
	return nil
}
