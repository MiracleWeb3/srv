//go:build !windows

package web

import (
	"bytes"
	"compress/flate"
	"compress/gzip"
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"maps"
	"mime"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/agents"
	webassets "srv.local/launcher/internal/web/assets"
)

var assets = webassets.FS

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
type catalogSnapshot struct {
	envKey    string
	role      string
	personal  bool
	expiresAt int64
	payload   []byte
}

var (
	hdrNoStore        = []string{"no-store"}
	hdrNoReferrer     = []string{"no-referrer"}
	hdrNoSniff        = []string{"nosniff"}
	hdrDefaultCSP     = []string{"default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; img-src 'self' data:"}
	hdrAppJSON        = []string{"application/json"}
)

type server struct {
	personal      bool
	worker        bool
	ownerProxy    *httputil.ReverseProxy
	browserProxy  *httputil.ReverseProxy
	cfg           settings
	h             *hub
	grants        *GrantStore
	pathGuardStore *PathGuardStore
	events        *eventHub
	adminClient   *adminClient
	mu            sync.Mutex
	failures      map[string]attempt
	retire        chan struct{}
	pairs         map[[32]byte]time.Time
	proxy         *httputil.ReverseProxy
	workerProxies       map[string]cachedWorkerProxy
	grantSessionsLoaded bool
	grantSessions       map[string]string
	sessionRoutes       sync.Map // sessionID -> cachedSessionRoute
	nextSweep     time.Time
	catalogSnap   atomic.Pointer[catalogSnapshot]
}

func (s *server) hasTeamScope() bool {
	return s.cfg.TeamKey != "" || s.grants != nil
}
func (s *server) teamEnabled() bool {
	return s.cfg.TeamKey != "" || (s.grants != nil && len(s.grants.List()) > 0)
}
func (s *server) cookieValue(payload string) string {
	mac := hmac.New(sha256.New, []byte(s.cfg.Signing))
	mac.Write([]byte(payload))
	return payload + "." + base64.RawURLEncoding.EncodeToString(mac.Sum(nil))
}
func (s *server) cookieName() string {
	if s.hasTeamScope() {
		return "__Host-srv-access"
	}
	return "__Secure-srv"
}
func (s *server) authViewer(r *http.Request) (viewer, bool) {
	if authz := r.Header.Get("Authorization"); authz != "" {
		scheme, tok, ok := strings.Cut(authz, " ")
		if !ok || !strings.EqualFold(scheme, "Bearer") {
			return viewer{}, false
		}
		tok = strings.TrimSpace(tok)
		if tok == "" {
			return viewer{}, false
		}
		if matchSecret(tok, s.cfg.Key) {
			return viewer{role: "owner", channel: "desktop"}, true
		}
		if s.grants != nil {
			if gr, devID, ok := s.grants.MatchTokenWithDevice(tok); ok {
				now := time.Now()
				if gr.Active(now) && gr.AllowDesktop {
					if devID != "" {
						s.grants.TouchDevice(gr.ID, devID, now)
					}
					if gr.FullAccess {
						return viewer{role: "owner", id: gr.ID, grantID: gr.ID, deviceID: devID, channel: "desktop"}, true
					}
					p := gr.Policy()
					return viewer{role: "team", id: gr.ID, grantID: gr.ID, deviceID: devID, policy: &p, channel: "desktop"}, true
				}
				return viewer{}, false
			}
		}
		if s.cfg.TeamKey != "" && matchSecret(tok, s.cfg.TeamKey) {
			return viewer{role: "team", id: "00000000000000000000000000000000", channel: "desktop"}, true
		}
		return viewer{}, false
	}

	c, err := r.Cookie(s.cookieName())
	if err != nil {
		return viewer{}, false
	}
	payload, _, ok := strings.Cut(c.Value, ".")
	if !ok || !hmac.Equal([]byte(c.Value), []byte(s.cookieValue(payload))) {
		return viewer{}, false
	}
	now := time.Now()
	if !strings.Contains(payload, ":") {
		if s.cfg.TeamKey != "" {
			return viewer{}, false
		}
		end, err := strconv.ParseInt(payload, 10, 64)
		if err != nil || end <= now.Unix() {
			return viewer{}, false
		}
		return viewer{role: "owner", channel: "web"}, true
	}
	parts := strings.Split(payload, ":")
	switch parts[0] {
	case "owner":
		if len(parts) != 2 {
			return viewer{}, false
		}
		end, err := strconv.ParseInt(parts[1], 10, 64)
		if err != nil || end <= now.Unix() {
			return viewer{}, false
		}
		return viewer{role: "owner", channel: "web"}, true
	case "worker":
		if len(parts) != 4 || s.grants == nil {
			return viewer{}, false
		}
		end, err := strconv.ParseInt(parts[1], 10, 64)
		ver, verr := strconv.Atoi(parts[3])
		if err != nil || verr != nil || end <= now.Unix() || !ValidWorkerID(parts[2]) {
			return viewer{}, false
		}
		gr, ok := s.grants.Get(parts[2])
		if !ok || !gr.Active(now) || !gr.AllowWeb || ver != gr.TokenVersion {
			return viewer{}, false
		}
		if gr.FullAccess {
			return viewer{role: "owner", id: gr.ID, grantID: gr.ID, channel: "web"}, true
		}
		p := gr.Policy()
		return viewer{role: "team", id: gr.ID, grantID: gr.ID, policy: &p, channel: "web"}, true
	case "device":
		if len(parts) != 5 || s.grants == nil {
			return viewer{}, false
		}
		end, err := strconv.ParseInt(parts[1], 10, 64)
		ver, verr := strconv.Atoi(parts[3])
		devID := parts[4]
		if err != nil || verr != nil || end <= now.Unix() || !ValidWorkerID(parts[2]) || !ValidDeviceID(devID) {
			return viewer{}, false
		}
		gr, ok := s.grants.Get(parts[2])
		if !ok || !gr.Active(now) || !gr.AllowWeb || ver != gr.TokenVersion || !s.grants.HasDevice(gr.ID, devID) {
			return viewer{}, false
		}
		s.grants.TouchDevice(gr.ID, devID, now)
		if gr.FullAccess {
			return viewer{role: "owner", id: gr.ID, grantID: gr.ID, deviceID: devID, channel: "web"}, true
		}
		p := gr.Policy()
		return viewer{role: "team", id: gr.ID, grantID: gr.ID, deviceID: devID, policy: &p, channel: "web"}, true
	case "team":
		if s.cfg.TeamKey == "" || (len(parts) != 2 && len(parts) != 3) {
			return viewer{}, false
		}
		end, err := strconv.ParseInt(parts[1], 10, 64)
		if err != nil || end <= now.Unix() {
			return viewer{}, false
		}
		v := viewer{role: "team", channel: "web"}
		if len(parts) == 3 && sessionID.MatchString(parts[2]) {
			v.id = parts[2]
		}
		return v, true
	default:
		return viewer{}, false
	}
}
func (s *server) role(r *http.Request) string {
	v, ok := s.authViewer(r)
	if !ok {
		return ""
	}
	return v.role
}
func (s *server) writeAuthCookie(w http.ResponseWriter, payload, role string, expiry time.Time) {
	path := s.prefix(role)
	if s.hasTeamScope() {
		path = "/"
	}
	http.SetCookie(w, &http.Cookie{Name: s.cookieName(), Value: s.cookieValue(payload), Path: path, Expires: expiry, MaxAge: int((time.Until(expiry) + time.Second - 1) / time.Second), Secure: true, HttpOnly: true, SameSite: http.SameSiteLaxMode})
}
func (s *server) setBrowserCookie(w http.ResponseWriter, r *http.Request, role string, expiry time.Time) {
	payload := role + ":" + strconv.FormatInt(expiry.Unix(), 10)
	if role == "team" {
		v, _ := s.authViewer(r)
		id := v.id
		if !sessionID.MatchString(id) {
			id = secret(16)
		}
		payload += ":" + id
	}
	s.writeAuthCookie(w, payload, role, expiry)
}
func (s *server) auth(r *http.Request) bool {
	_, ok := s.authViewer(r)
	return ok
}
func (s *server) prefix(role string) string {
	if s.teamEnabled() && role == "team" {
		return "/team/"
	}
	return "/" + s.cfg.Path + "/"
}
func (s *server) viewerPrefix(v viewer) string {
	if v.isGrant() && s.teamEnabled() {
		return "/team/"
	}
	return s.prefix(v.role)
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
		http.Error(w, "Try again later", 429)
	}
	if a.count >= 5 {
		deny()
		return
	}
	valid := key != "" && matchSecret(key, s.cfg.Key)
	role := "owner"
	var workerGrant *Grant
	if !valid && key != "" && s.grants != nil {
		if gr, ok := s.grants.MatchToken(key); ok {
			if gr.Active(now) && gr.AllowWeb {
				role = "team"
				valid = true
				workerGrant = &gr
			} else {
				pair = ""
			}
		}
	}
	if !valid && s.cfg.TeamKey != "" && matchSecret(key, s.cfg.TeamKey) {
		role = "team"
		valid = true
	}
	if !valid && pair == "" && workerGrant == nil {
		pair = key
	}
	if !valid && pair != "" {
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
			http.Error(w, "Invalid key", 401)
		}
		return
	}
	delete(s.failures, ip)
	expiry := now.Add(365 * 24 * time.Hour)
	if workerGrant != nil {
		payload := "worker:" + strconv.FormatInt(expiry.Unix(), 10) + ":" + workerGrant.ID + ":" + strconv.Itoa(workerGrant.TokenVersion)
		s.writeAuthCookie(w, payload, "team", expiry)
	} else {
		s.setBrowserCookie(w, r, role, expiry)
	}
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
		http.Error(w, "JSON expected", 415)
		return false
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 768<<10))
	d.DisallowUnknownFields()
	if d.Decode(v) != nil || d.Decode(new(any)) != io.EOF {
		http.Error(w, "Invalid JSON", 400)
		return false
	}
	return true
}
func jsonOut(w http.ResponseWriter, v any) {
	w.Header()["Content-Type"] = hdrAppJSON
	json.NewEncoder(w).Encode(v)
}
func missing(w http.ResponseWriter) { w.WriteHeader(http.StatusNotFound) }
func (s *server) handler(private bool) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hdr := w.Header()
		hdr["Cache-Control"] = hdrNoStore
		hdr["Referrer-Policy"] = hdrNoReferrer
		hdr["X-Content-Type-Options"] = hdrNoSniff
		hdr["Content-Security-Policy"] = hdrDefaultCSP
		prefix := "/" + s.cfg.Path + "/"
		if private && r.Method == "POST" && r.URL.Path == "/api/pair" {
			jsonOut(w, s.pair())
			return
		}
		var v viewer
		var authed bool
		var role string
		if private {
			v = viewer{role: "owner"}
			if forwarded, ok := r.Context().Value(viewerKey{}).(viewer); ok {
				v = forwarded
			}
			authed = v.role != "" && v.role != "denied"
			role = v.role
		} else {
			v, authed = s.authViewer(r)
			role = v.role
		}
		hasBearer := !private && r.Header.Get("Authorization") != ""
		if !private && strings.EqualFold(r.Host, s.cfg.Domain) {
			// Public human invite landing page & 1-time invite lookup/claim APIs
			if r.Method == http.MethodGet && (r.URL.Path == "/join" || strings.HasPrefix(r.URL.Path, "/join/")) {
				rest := strings.TrimPrefix(r.URL.Path, "/join/")
				switch rest {
				case "style.css", "viewport.js", "join.js", "icon.svg", "icon-192.png", "manifest.json":
					asset(w, r, rest)
					return
				default:
					asset(w, r, "join.html")
					return
				}
			}
			if r.URL.Path == "/api/invite/claim" && r.Method == http.MethodPost {
				s.handleClaimInvite(w, r)
				return
			}
			if strings.HasPrefix(r.URL.Path, "/api/invite/") && r.Method == http.MethodGet {
				code := strings.TrimPrefix(r.URL.Path, "/api/invite/")
				if code != "" && !strings.Contains(code, "/") {
					s.handleLookupInvite(w, r, code)
					return
				}
			}
			if r.Method == http.MethodGet && r.URL.Query().Has("key") && (r.URL.Path == "/" || r.URL.Path == prefix || (s.teamEnabled() && r.URL.Path == "/team/")) {
				s.authenticate(w, r, r.URL.Query().Get("key"), "", true)
				return
			}
			if r.URL.Path == "/" && s.cfg.DomainEntry && (r.Method == "GET" || r.Method == "HEAD") {
				http.Redirect(w, r, s.viewerPrefix(v), http.StatusFound)
				return
			}
			prefix = s.viewerPrefix(v)
			if role == "" && s.teamEnabled() && strings.HasPrefix(r.URL.Path, "/team/") {
				prefix = "/team/"
			}
			if (v.channel == "desktop" || (!authed && hasBearer)) && strings.HasPrefix(r.URL.Path, "/api/") {
				prefix = "/"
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
					http.Error(w, "Invalid origin", 403)
					return
				}
				s.login(w, r)
				return
			}
			if r.Method == "GET" {
				switch route {
				case "":
					name := "login.html"
					if authed {
						name = "index.html"
						if role == "team" && v.id == "" {
							s.setBrowserCookie(w, r, role, time.Now().Add(365*24*time.Hour))
						}
					}
					asset(w, r, name)
					return
				case "login.js", "viewport.js", "style.css", "icon.svg", "icon-192.png", "icon-512.png", "manifest.json", "sw.js":
					asset(w, r, route)
					return
				case "app.js", "access.js", "reader.js", "ui.js", "controls.js", "composer.js", "outbox.js", "geometry.js", "panel.js", "files.js", "onboard.js", "vendor/xterm.css", "vendor/xterm.js", "vendor/addon-web-links.js":
					if authed {
						asset(w, r, route)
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
		if (route == "admin" || strings.HasPrefix(route, "admin/")) && !v.isRootAdmin() {
			missing(w)
			return
		}
		parts := strings.Split(route, "/")
		isFilesRoute := parts[0] == "files" && (len(parts) == 1 && (r.Method == http.MethodGet || r.Method == http.MethodDelete) ||
			len(parts) == 2 && (((parts[1] == "download" && (r.Method == http.MethodGet || r.Method == http.MethodHead)) ||
				((parts[1] == "preview" || parts[1] == "watch" || parts[1] == "activity" || parts[1] == "hash") && r.Method == http.MethodGet)) ||
				((parts[1] == "upload" || parts[1] == "rename" || parts[1] == "write" || parts[1] == "edit" || parts[1] == "mkdir" || parts[1] == "manifest" || parts[1] == "upload-init" || parts[1] == "upload-commit" || parts[1] == "p2p-ticket") && r.Method == http.MethodPost) ||
				(parts[1] == "upload-chunk" && r.Method == http.MethodPut) ||
				(parts[1] == "upload-abort" && r.Method == http.MethodDelete)))
		isExecRoute := route == "exec" && r.Method == http.MethodPost
		isStatsRoute := route == "system/stats" && r.Method == http.MethodGet && role == "owner"
		isBrowserRoute := parts[0] == "browser" && role == "owner" && (len(parts) == 1 && r.Method == http.MethodGet ||
			len(parts) == 2 && (((parts[1] == "status" || parts[1] == "stream") && r.Method == http.MethodGet) ||
				((parts[1] == "start" || parts[1] == "navigate") && r.Method == http.MethodPost)))
		isSessionBatchRoute := (route == "sessions/fleet" || route == "sessions/ask-batch" || route == "sessions/wait") && r.Method == http.MethodPost
		isUserAccessReqRoute := parts[0] == "access-requests" && ((len(parts) == 1 && (r.Method == http.MethodGet || r.Method == http.MethodPost)) || (len(parts) == 2 && r.Method == http.MethodGet))
		known := ((route == "catalog" || route == "events") && r.Method == "GET") || ((route == "sessions" || route == "dirs") && (r.Method == "POST" || r.Method == "GET")) || isSessionBatchRoute || isFilesRoute || isExecRoute || isStatsRoute || isBrowserRoute || isAdminRoute(r, parts) || isSoundPacksRoute(r, parts) || isUserAccessReqRoute
		if len(parts) == 3 && parts[0] == "sessions" && sessionID.MatchString(parts[1]) {
			switch parts[2] {
			case "stream", "output":
				known = r.Method == "GET"
			case "input", "ask", "png", "close", "restart", "resize", "redraw", "shell", "visibility", "name":
				known = r.Method == "POST"
			}
		}
		if private && r.Method == http.MethodGet {
			if route == "visible-sessions" && s.worker {
				if r.URL.Query().Get("compact") == "1" {
					jsonOut(w, s.visibleCompactSessions(v))
					return
				}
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
		if route == "team-invite" && v.isRootAdmin() && s.ownerProxy != nil && r.Method == "POST" {
			known = true
		}
		if !known {
			missing(w)
			return
		}
		if !private && !hasBearer && (r.Method != "GET" || websocket.IsWebSocketUpgrade(r)) && !sameOrigin(r) {
			http.Error(w, "Invalid origin", 403)
			return
		}
		if !private && (!authed || role == "team" && v.id == "") {
			http.Error(w, "Please sign in again", 401)
			return
		}
		if v.role == "denied" {
			missing(w)
			return
		}
		if route == "events" {
			s.eventsWS(w, r, private, v)
			return
		}
		if parts[0] == "admin" {
			s.handleAdmin(w, r, parts)
			return
		}
		if parts[0] == "access-requests" {
			s.handleUserAccessRequests(w, r, parts, v)
			return
		}
		if !private && s.enforceSuperrootPathGuard(w, r, route, parts, v) {
			return
		}
		if parts[0] == "sound-packs" {
			s.handleSoundPacks(w, r, parts)
			return
		}
		if route == "team-invite" {
			jsonOut(w, s.cfg.address()+"?key="+url.QueryEscape(s.cfg.TeamKey))
			return
		}
		if v.policy != nil && v.policy.ReadOnly && (route == "sessions" || route == "sessions/fleet" || route == "sessions/ask-batch" || route == "dirs" || route == "exec") && r.Method == http.MethodPost {
			http.Error(w, "Read-only access", http.StatusForbidden)
			return
		}
		if s.proxy != nil || s.ownerProxy != nil {
			s.gateway(w, r, route, parts, v)
			return
		}
		if route == "catalog" && r.Method == "GET" {
			if v.policy == nil && !v.isGrant() && s.h != nil {
				envKey := os.Getenv("PATH") + "\x00" + os.Getenv("HOME")
				nowNano := time.Now().UnixNano()
				if snap := s.catalogSnap.Load(); snap != nil && snap.envKey == envKey && snap.role == v.role && snap.personal == s.personal && nowNano < snap.expiresAt {
					w.Header()["Content-Type"] = hdrAppJSON
					_, _ = w.Write(snap.payload)
					return
				}
			}
			catalogAgents := slices.Clone(s.h.agents)
			catalogHosts := maps.Clone(s.h.hosts)
			canInvite := s.personal && v.isRootAdmin()
			allowShell := true
			if v.policy != nil {
				allowShell = v.policy.AllowShell
				filtered := make([]agents.Agent, 0, len(s.h.agents)+1)
				for _, a := range s.h.agents {
					if v.policy.allowsAgent(a) {
						filtered = append(filtered, a)
					}
				}
				catalogAgents = filtered
				dirs := []string{"~"}
				if len(v.policy.AllowedDirs) > 0 {
					dirs = slices.Clone(v.policy.AllowedDirs)
				}
				catalogHosts = map[string][]string{"local": dirs}
				canInvite = false
			}
			if allowShell {
				shellInstalled := true
				catalogAgents = append(catalogAgents, agents.Agent{ID: "shell", Name: "Shell terminal", Installed: &shellInstalled})
			}
			for i := range catalogAgents {
				if catalogAgents[i].Installed != nil {
					continue
				}
				cmd := catalogAgents[i].ID
				if len(catalogAgents[i].Command) > 0 && catalogAgents[i].Command[0] != "" {
					cmd = catalogAgents[i].Command[0]
				}
				inst := agents.BinaryInstalled(cmd)
				catalogAgents[i].Installed = &inst
			}
			respMap := map[string]any{"hosts": catalogHosts, "agents": catalogAgents, "personal": s.personal, "canInvite": canInvite, "role": v.role, "isAdmin": v.isRootAdmin(), "fullAccess": v.role == "owner" && v.isGrant()}
			if v.policy == nil && !v.isGrant() {
				if raw, err := json.Marshal(respMap); err == nil {
					raw = append(raw, '\n')
					s.catalogSnap.Store(&catalogSnapshot{
						envKey:    os.Getenv("PATH") + "\x00" + os.Getenv("HOME"),
						role:      v.role,
						personal:  s.personal,
						expiresAt: time.Now().UnixNano() + int64(5*time.Second),
						payload:   raw,
					})
					w.Header()["Content-Type"] = hdrAppJSON
					_, _ = w.Write(raw)
					return
				}
			}
			jsonOut(w, respMap)
			return
		}
		if route == "dirs" {
			if r.Method == http.MethodPost {
				s.h.createFolder(w, r, v)
				return
			}
			s.h.folders(w, r, v)
			return
		}
		if parts[0] == "files" {
			s.h.handleFiles(w, r, parts, v)
			return
		}
		if route == "exec" {
			s.handleExec(w, r, v)
			return
		}
		if route == "system/stats" && role == "owner" {
			jsonOut(w, readSystemStats())
			return
		}
		if parts[0] == "browser" && role == "owner" {
			s.handleBrowser(w, r, parts)
			return
		}
		if route == "sessions/fleet" && r.Method == http.MethodPost {
			s.handleSessionsFleet(w, r, v)
			return
		}
		if route == "sessions/ask-batch" && r.Method == http.MethodPost {
			s.handleSessionsAskBatch(w, r, v)
			return
		}
		if route == "sessions/wait" && r.Method == http.MethodPost {
			s.handleSessionsWait(w, r, v)
			return
		}
		if route == "sessions" {
			switch r.Method {
			case "GET":
				if r.URL.Query().Get("compact") == "1" {
					jsonOut(w, s.visibleCompactSessions(v))
					return
				}
				jsonOut(w, s.visibleSessions(v, r.URL.Query().Get("preview") == "1"))
				return
			case "POST":
				var l Launch
				if !decode(w, r, &l) {
					return
				}
				var desktop *desktopLaunch
				if v.policy != nil {
					if v.policy.ReadOnly {
						http.Error(w, "Read-only access", http.StatusForbidden)
						return
					}
					if l.Host != "local" {
						http.Error(w, "Server forbidden by access policy", http.StatusForbidden)
						return
					}
					if l.Dir == "" {
						if len(v.policy.AllowedDirs) > 0 {
							l.Dir = v.policy.AllowedDirs[0]
						} else {
							l.Dir = "~"
						}
					}
					home, err := os.UserHomeDir()
					resolvedDir, ok := resolveAllowedPath(home, l.Dir, v.policy.AllowedDirs)
					if err != nil || !ok {
						http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
						return
					}
					l.Dir = resolvedDir
					isShell, msg := v.policy.allowsLaunch(s.h.agents, l.Agent, l.Args)
					if msg != "" {
						http.Error(w, msg, http.StatusForbidden)
						return
					}
					if len(l.Args) > 0 {
						desktop = &desktopLaunch{Launch: l, Args: l.Args, CreateDir: l.CreateDir}
					} else if isShell {
						l.Agent = "shell"
					}
					exitOnAgent := r.Header.Get("X-Srv-No-Fallback-Shell") == "1"
					sess, e := s.h.startPolicyOpts(l, desktop, v.id, !v.policy.AllowShell, exitOnAgent, true, v.policy.MaxSessions, v.policy.IsolatedAgents)
					if errors.Is(e, errSessionLimit) {
						http.Error(w, e.Error(), http.StatusTooManyRequests)
						return
					}
					if e != nil {
						http.Error(w, e.Error(), 400)
						return
					}
					s.notifyEvents()
					jsonOut(w, s.sessionInfo(sess, v, false))
					return
				}
				if len(l.Args) > 0 {
					desktop = &desktopLaunch{Launch: l, Args: l.Args, CreateDir: l.CreateDir}
				}
				ownerID := v.id
				noShell := false
				strictDir := false
				var isolatedAgents []string
				if private && !s.personal && role == "owner" {
					if target := r.Header.Get("X-Srv-Share-For"); ValidWorkerID(target) {
						ownerID = target
						strictDir = true
						if raw := r.Header.Get("X-Srv-Policy"); raw != "" {
							var p GrantPolicy
							if json.Unmarshal([]byte(raw), &p) == nil {
								noShell = !p.AllowShell
								isolatedAgents = p.IsolatedAgents
							}
						}
					}
				} else if !private && v.isRootAdmin() && s.grants != nil {
					if target := r.URL.Query().Get("worker"); target != "" {
						gr, ok := s.grants.Get(target)
						if !ok {
							missing(w)
							return
						}
						ownerID = gr.ID
						noShell = !gr.AllowShell
						strictDir = true
						isolatedAgents = gr.IsolatedAgents
					}
				}
				exitOnAgent := r.Header.Get("X-Srv-No-Fallback-Shell") == "1"
				sess, e := s.h.startPolicyOpts(l, desktop, ownerID, noShell, exitOnAgent, strictDir, 0, isolatedAgents)
				if e != nil {
					http.Error(w, e.Error(), 400)
				} else {
					if r.Context().Value(releaseToTeamKey{}) == true || (private && !s.personal && role == "owner" && r.Header.Get("X-Srv-Share") == "1") {
						s.h.setVisibility(sess, true)
					}
					s.notifyEvents()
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
		if r.Method == "GET" {
			switch parts[2] {
			case "stream":
				s.stream(w, r, sess, private, v)
				return
			case "output":
				s.sessionOutput(w, r, sess)
				return
			}
		}
		if r.Method != "POST" || !s.writable(sess, v) {
			missing(w)
			return
		}
		switch parts[2] {
		case "name":
			var req struct {
				Name string `json:"name"`
			}
			if !decode(w, r, &req) {
				return
			}
			name, err := validateSessionName(req.Name)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			if !s.h.setName(sess, name) {
				http.Error(w, "session has already changed", 409)
				return
			}
			s.notifyEvents()
			jsonOut(w, s.sessionInfo(sess, v, false))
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
				http.Error(w, "session has already changed", 409)
				return
			}
			s.notifyEvents()
			jsonOut(w, s.sessionInfo(sess, v, false))
		case "shell", "restart":
			if v.policy != nil {
				info := sess.status()
				home, err := os.UserHomeDir()
				if err != nil {
					http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
					return
				}
				if _, ok := resolveAllowedPath(home, info.Dir, v.policy.AllowedDirs); !ok {
					http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
					return
				}
				agentName := info.Agent
				var launchArgs []string
				if parts[2] == "shell" || info.Shell {
					agentName = "shell"
				} else if sess.desktop != nil && len(sess.desktop.Args) > 0 {
					launchArgs = sess.desktop.Args
				}
				if _, msg := v.policy.allowsLaunch(s.h.agents, agentName, launchArgs); msg != "" {
					http.Error(w, msg, http.StatusForbidden)
					return
				}
			}
			noShell := sess.noShell && parts[2] != "shell"
			if v.policy != nil {
				noShell = !v.policy.AllowShell && parts[2] != "shell"
				sess.mu.Lock()
				sess.isolatedAgents = slices.Clone(v.policy.IsolatedAgents)
				sess.mu.Unlock()
			}
			next, err := s.h.changeAgentWithPolicy(sess, parts[2] == "shell", noShell)
			if err != nil {
				http.Error(w, err.Error(), 409)
				return
			}
			s.notifyEvents()
			jsonOut(w, s.sessionInfo(next, v, false))
		case "input":
			var in input
			if !decode(w, r, &in) {
				return
			}
			if revision := r.Header.Get("X-Srv-Revision"); in.Type == "prompt" && revision != "" {
				info := sess.status()
				if revision != info.Revision || (r.Header.Get("X-Srv-Shell") == "1") != info.Shell {
					http.Error(w, "Terminal changed. Prompt kept in queue.", 409)
					return
				}
			}
			if e := sess.writeOnce(in, r.Header.Get("Idempotency-Key")); e != nil {
				http.Error(w, e.Error(), 409)
				return
			}
			w.WriteHeader(204)
		case "ask":
			s.sessionAsk(w, r, sess)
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
			s.notifyEvents()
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
type cachedAsset struct {
	raw       []byte
	gz        []byte
	etag      string
	typ       string
	cacheable bool
}

var assetCache sync.Map // map[string]*cachedAsset

func loadCachedAsset(name string) (*cachedAsset, bool) {
	if v, ok := assetCache.Load(name); ok {
		return v.(*cachedAsset), true
	}
	b, e := fs.ReadFile(assets, name)
	if e != nil {
		return nil, false
	}
	ext := strings.ToLower(path.Ext(name))
	typ := mime.TypeByExtension(ext)
	if name == "manifest.json" {
		typ = "application/manifest+json"
	}
	sum := sha256.Sum256(b)
	entry := &cachedAsset{
		raw:       b,
		etag:      `"` + hex.EncodeToString(sum[:8]) + `"`,
		typ:       typ,
		cacheable: ext != ".html",
	}
	if ext != ".png" && len(b) >= 512 {
		var buf bytes.Buffer
		if gw, err := gzip.NewWriterLevel(&buf, gzip.BestCompression); err == nil {
			if _, err = gw.Write(b); err == nil && gw.Close() == nil && buf.Len() < len(b) {
				entry.gz = buf.Bytes()
			}
		}
	}
	actual, _ := assetCache.LoadOrStore(name, entry)
	return actual.(*cachedAsset), true
}

func etagMatches(header, etag string) bool {
	if header == "" {
		return false
	}
	for part := range strings.SplitSeq(header, ",") {
		p := strings.TrimSpace(part)
		p = strings.TrimPrefix(p, "W/")
		if p == "*" || p == etag {
			return true
		}
	}
	return false
}

func asset(w http.ResponseWriter, r *http.Request, name string) {
	entry, ok := loadCachedAsset(name)
	if !ok {
		missing(w)
		return
	}
	w.Header().Set("Content-Type", entry.typ)
	w.Header().Set("Vary", "Accept-Encoding")
	if entry.cacheable {
		w.Header().Set("Cache-Control", "private, no-cache")
		w.Header().Set("ETag", entry.etag)
		if etagMatches(r.Header.Get("If-None-Match"), entry.etag) {
			w.WriteHeader(http.StatusNotModified)
			return
		}
	}
	body := entry.raw
	if len(entry.gz) > 0 && strings.Contains(r.Header.Get("Accept-Encoding"), "gzip") {
		w.Header().Set("Content-Encoding", "gzip")
		body = entry.gz
	}
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.Write(body)
}
func (s *server) stream(w http.ResponseWriter, r *http.Request, p *session, private bool, vScope viewer) {
	retire := s.retire
	if private {
		retire = nil
	}
	var grantRetire <-chan struct{}
	var expireTimer *time.Timer
	var expireCh <-chan time.Time
	grantAllowed := func() (Grant, bool) {
		if private || s.grants == nil || vScope.role != "team" || vScope.policy == nil || vScope.id == "" {
			return Grant{}, true
		}
		gr, ok := s.grants.Get(vScope.id)
		if !ok || !gr.Active(time.Now()) || (vScope.channel == "desktop" && !gr.AllowDesktop) || (vScope.channel == "web" && !gr.AllowWeb) {
			return Grant{}, false
		}
		return gr, true
	}
	armExpire := func(gr Grant) {
		if expireTimer != nil {
			expireTimer.Stop()
			expireTimer = nil
			expireCh = nil
		}
		if gr.ExpiresAt > 0 {
			d := time.Until(time.Unix(gr.ExpiresAt, 0))
			if d < 0 {
				d = 0
			}
			expireTimer = time.NewTimer(d)
			expireCh = expireTimer.C
		}
	}
	if !private && s.grants != nil && vScope.role == "team" && vScope.policy != nil && vScope.id != "" {
		grantRetire = s.grants.RetireChan(vScope.id)
		gr, ok := grantAllowed()
		if !ok {
			http.Error(w, "Please sign in again", 401)
			return
		}
		armExpire(gr)
		defer func() {
			if expireTimer != nil {
				expireTimer.Stop()
			}
		}()
	}
	upgrader := websocket.Upgrader{
		CheckOrigin:       func(*http.Request) bool { return true },
		HandshakeTimeout:  5 * time.Second,
		EnableCompression: true,
	}
	conn, e := upgrader.Upgrade(w, r, nil)
	if e != nil {
		return
	}
	defer conn.Close()
	conn.EnableWriteCompression(true)
	_ = conn.SetCompressionLevel(flate.BestSpeed)
	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	mobile := r.URL.Query().Get("v") == "2"
	desktop := mobile && r.URL.Query().Get("client") == "desktop"
	replies := make(chan string, 1)
	acks := make(chan uint64, 1)
	var screen *streamScreen
	if mobile {
		screen = &streamScreen{desktop: desktop, noClipboard: !s.writable(p, vScope)}
	}
	conn.SetReadLimit(4 << 20)
	conn.SetReadDeadline(time.Now().Add(90 * time.Second))
	conn.SetPongHandler(func(string) error { return conn.SetReadDeadline(time.Now().Add(90 * time.Second)) })
	go func() {
		defer cancel()
		for {
			typ, b, e := conn.ReadMessage()
			if e != nil {
				return
			}
			_ = conn.SetReadDeadline(time.Now().Add(90 * time.Second))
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
			if mobile && v.Type == "pong" {
				continue
			}
			if desktop && v.Type == "ack" {
				if n, err := strconv.ParseUint(v.Text, 10, 64); err == nil {
					select {
					case acks <- n:
					default:
						select {
						case <-acks:
						default:
						}
						select {
						case acks <- n:
						default:
						}
					}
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
	var frameSeq, ackedSeq uint64
	var hasAck bool
	const (
		maxInFlight = 24
		ackWaitMax  = 2 * time.Second
	)
	drainAcks := func() {
		for {
			select {
			case n := <-acks:
				if n > ackedSeq {
					ackedSeq = n
				}
				hasAck = true
			default:
				return
			}
		}
	}
	flushReplies := func() error {
		for {
			select {
			case nonce := <-replies:
				conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
				if err := conn.WriteJSON(map[string]string{"type": "pong", "text": nonce}); err != nil {
					return err
				}
			default:
				return nil
			}
		}
	}
	sendKeepalive := func() error {
		gr, ok := grantAllowed()
		if !ok {
			return errors.New("grant inactive")
		}
		armExpire(gr)
		if mobile {
			conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
			if err := conn.WriteJSON(map[string]string{"type": "ping"}); err != nil {
				return err
			}
		}
		return conn.WriteControl(websocket.PingMessage, nil, time.Now().Add(15*time.Second))
	}
	first := true
	fast := desktop || r.URL.Query().Get("fps") == "60"
	interval := 40 * time.Millisecond
	if fast {
		interval = time.Second / 60
	}
	for {
		if !s.visible(p, vScope) {
			return
		}
		if flushReplies() != nil {
			return
		}
		select {
		case <-ticker.C:
			if sendKeepalive() != nil {
				return
			}
		default:
		}
		f, next, change := p.screenFrame(seq, first, screen)
		first = false
		seq = next
		if desktop {
			frameSeq++
			f.Seq = frameSeq
		}
		nextFrame := time.Now().Add(interval)
		conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
		if conn.WriteJSON(f) != nil || f.Exited {
			return
		}
	wait:
		for {
			select {
			case <-retire:
				return
			case <-grantRetire:
				return
			case n := <-acks:
				if n > ackedSeq {
					ackedSeq = n
				}
				hasAck = true
			case <-change:
				break wait
			case <-ctx.Done():
				return
			case nonce := <-replies:
				conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
				if conn.WriteJSON(map[string]string{"type": "pong", "text": nonce}) != nil {
					return
				}
			case <-expireCh:
				gr, ok := grantAllowed()
				if !ok {
					return
				}
				armExpire(gr)
			case <-ticker.C:
				if sendKeepalive() != nil {
					return
				}
			}
		}
		delay := interval
		if fast {
			delay = time.Until(nextFrame)
		}
		if delay > 0 {
			timer := time.NewTimer(delay)
		waitDelay:
			for {
				select {
				case <-timer.C:
					break waitDelay
				case nonce := <-replies:
					conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
					if conn.WriteJSON(map[string]string{"type": "pong", "text": nonce}) != nil {
						timer.Stop()
						return
					}
				case <-ticker.C:
					if sendKeepalive() != nil {
						timer.Stop()
						return
					}
				case <-retire:
					timer.Stop()
					return
				case <-grantRetire:
					timer.Stop()
					return
				case <-expireCh:
					gr, ok := grantAllowed()
					if !ok {
						timer.Stop()
						return
					}
					armExpire(gr)
				case <-ctx.Done():
					timer.Stop()
					return
				}
			}
		}
		drainAcks()
		if desktop && hasAck && frameSeq-ackedSeq >= maxInFlight {
			ackTimer := time.NewTimer(ackWaitMax)
		waitAck:
			for frameSeq-ackedSeq >= maxInFlight {
				select {
				case n := <-acks:
					if n > ackedSeq {
						ackedSeq = n
					}
				case <-ackTimer.C:
					break waitAck
				case <-retire:
					ackTimer.Stop()
					return
				case <-grantRetire:
					ackTimer.Stop()
					return
				case <-ctx.Done():
					ackTimer.Stop()
					return
				case nonce := <-replies:
					conn.SetWriteDeadline(time.Now().Add(15 * time.Second))
					if conn.WriteJSON(map[string]string{"type": "pong", "text": nonce}) != nil {
						ackTimer.Stop()
						return
					}
				case <-expireCh:
					gr, ok := grantAllowed()
					if !ok {
						ackTimer.Stop()
						return
					}
					armExpire(gr)
				case <-ticker.C:
					gr, ok := grantAllowed()
					if !ok {
						ackTimer.Stop()
						return
					}
					armExpire(gr)
					if conn.WriteControl(websocket.PingMessage, nil, time.Now().Add(15*time.Second)) != nil {
						ackTimer.Stop()
						return
					}
				}
			}
			ackTimer.Stop()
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
		return errors.New("--listen must be a numeric loopback address with port")
	}
	return nil
}
