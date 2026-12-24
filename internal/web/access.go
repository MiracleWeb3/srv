//go:build !windows

package web

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httputil"
	"net/url"
	"sort"
	"strings"
	"time"

	"srv.local/launcher/internal/command"
)

type viewer struct {
	role    string
	id      string
	policy  *GrantPolicy
	channel string
}
type viewerKey struct{}
type releaseToTeamKey struct{}

type namedWorker struct {
	id    string
	proxy *httputil.ReverseProxy
}

type cachedWorkerProxy struct {
	socket string
	proxy  *httputil.ReverseProxy
}

func withViewer(r *http.Request, v viewer) *http.Request {
	return r.WithContext(context.WithValue(r.Context(), viewerKey{}, v))
}
func workerViewer(r *http.Request) viewer {
	if r.Header.Get("X-Srv-Role") == "team" {
		id := r.Header.Get("X-Srv-Viewer")
		if !sessionID.MatchString(id) && !ValidWorkerID(id) {
			return viewer{role: "denied"}
		}
		v := viewer{role: "team", id: id}
		if raw := r.Header.Get("X-Srv-Policy"); raw != "" {
			var p GrantPolicy
			if json.Unmarshal([]byte(raw), &p) != nil {
				return viewer{role: "denied"}
			}
			v.policy = &p
		}
		return v
	}
	return viewer{role: "owner"}
}
func (s *server) visible(p *session, v viewer) bool {
	if v.role == "owner" {
		return true
	}
	if v.role != "team" {
		return false
	}
	if v.policy != nil {
		return p.owner == v.id || (p.owner == "" && p.status().Shared)
	}
	return (!s.personal && p.owner == v.id) || p.status().Shared
}
func (s *server) writable(p *session, v viewer) bool {
	if v.policy != nil && v.policy.ReadOnly {
		return false
	}
	return v.role == "owner" || !s.personal && s.visible(p, v)
}
func (s *server) canShare(p *session, v viewer) bool {
	if v.policy != nil {
		return false
	}
	return s.worker && (v.role == "owner" || (!s.personal && v.role == "team" && p.owner == v.id))
}

func (s *server) sessionInfo(p *session, v viewer, preview bool) Info {
	info := p.status()
	if preview {
		info = p.preview()
	}
	if ValidWorkerID(p.owner) {
		info.Worker = p.owner
	}
	info.ReadOnly = !s.writable(p, v)
	info.CanShare = s.canShare(p, v)
	info.ShareReadOnly = s.personal
	return info
}
func (s *server) visibleSessions(v viewer, preview bool) []Info {
	out := []Info{}
	for _, entry := range s.h.list() {
		if p := s.h.get(entry.ID); p != nil && s.visible(p, v) {
			out = append(out, s.sessionInfo(p, v, preview))
		}
	}
	return out
}

func (p *session) preview() Info {
	p.mu.Lock()
	defer p.mu.Unlock()
	info := p.info
	if p.previewValid &&
		p.previewSeq == p.ioSeq &&
		p.previewCols == info.Cols &&
		p.previewRows == info.Rows &&
		p.previewShell == info.Shell &&
		p.previewExited == info.Exited {
		info.Preview = p.previewLines
		info.Waiting = p.previewWaiting
		return info
	}

	var lines []string
	if p.vt != nil {
		if screen := strings.TrimSpace(p.vt.String()); screen != "" {
			lines = strings.Split(screen, "\n")
		}
	}
	if len(lines) < 16 {
		need := min(p.count, uint64(16-len(lines)))
		before := make([]string, 0, int(need))
		for i := p.count - need; i < p.count; i++ {
			before = append(before, command.Clean(p.lines[i%historyLines]))
		}
		lines = append(before, lines...)
	}
	info.Preview = lines[max(0, len(lines)-16):]
	last := strings.ToLower(strings.Join(info.Preview[max(0, len(info.Preview)-12):], "\n"))
	info.Waiting = !info.Shell && !info.Exited && (strings.Contains(last, "(y/n)") ||
		strings.Contains(last, "[y/n]") ||
		strings.Contains(last, "[y/n/a]") ||
		strings.Contains(last, "awaiting approval") ||
		strings.Contains(last, "allow this action") ||
		strings.Contains(last, "waiting for approval") ||
		strings.Contains(last, "do you want to proceed") ||
		strings.Contains(last, "yes, allow") ||
		strings.Contains(last, "allow once") ||
		strings.Contains(last, "enter to select") ||
		strings.Contains(last, "esc to cancel") ||
		strings.Contains(last, "select an option") ||
		strings.Contains(last, "choose an option") ||
		strings.Contains(last, "proceed?") ||
		strings.Contains(last, "continue?") ||
		strings.Contains(last, "confirm?") ||
		strings.Contains(last, "approve?") ||
		strings.Contains(last, "login to openai?"))

	p.previewSeq = p.ioSeq
	p.previewCols = info.Cols
	p.previewRows = info.Rows
	p.previewShell = info.Shell
	p.previewExited = info.Exited
	p.previewLines = info.Preview
	p.previewWaiting = info.Waiting
	p.previewValid = true
	return info
}

func workerRequestCtx(ctx context.Context, method, path string, v viewer) *http.Request {
	out, _ := http.NewRequestWithContext(ctx, method, "http://worker"+path, nil)
	out.Header.Set("X-Srv-Role", v.role)
	out.Header.Set("X-Srv-Viewer", v.id)
	if v.policy != nil {
		if b, err := json.Marshal(v.policy); err == nil {
			out.Header.Set("X-Srv-Policy", string(b))
		}
	}
	return out
}
func workerRequest(r *http.Request, method, path string, v viewer) *http.Request {
	return workerRequestCtx(r.Context(), method, path, v)
}
func workerJSON(r *http.Request, proxy *httputil.ReverseProxy, path string, v viewer, out any) bool {
	return workerJSONCtx(r.Context(), proxy, path, v, out)
}
func workerJSONCtx(ctx context.Context, proxy *httputil.ReverseProxy, path string, v viewer, out any) bool {
	if proxy == nil {
		return false
	}
	ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	req := workerRequestCtx(ctx, http.MethodGet, path, v)
	if proxy.Director != nil {
		proxy.Director(req)
	}
	transport := proxy.Transport
	if transport == nil {
		transport = http.DefaultTransport
	}
	res, err := transport.RoundTrip(req)
	if err != nil {
		return false
	}
	defer res.Body.Close()
	return res.StatusCode == 200 && json.NewDecoder(io.LimitReader(res.Body, 2<<20)).Decode(out) == nil
}
func workerPostCtx(ctx context.Context, proxy *httputil.ReverseProxy, path string, v viewer) bool {
	if proxy == nil {
		return false
	}
	ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	req := workerRequestCtx(ctx, http.MethodPost, path, v)
	if proxy.Director != nil {
		proxy.Director(req)
	}
	transport := proxy.Transport
	if transport == nil {
		transport = http.DefaultTransport
	}
	res, err := transport.RoundTrip(req)
	if err != nil {
		return false
	}
	defer res.Body.Close()
	return res.StatusCode >= 200 && res.StatusCode < 300
}
func (s *server) dropWorkerProxy(id string) {
	s.mu.Lock()
	delete(s.workerProxies, id)
	s.mu.Unlock()
}
func (s *server) collectSessions(ctx context.Context, v viewer, preview bool) []Info {
	if s.proxy == nil && s.ownerProxy == nil {
		return s.visibleSessions(v, preview)
	}
	path := "/api/visible-sessions"
	if preview {
		path += "?preview=1"
	}
	if v.role == "owner" {
		all := []Info{}
		seen := map[string]bool{}
		addRows := func(rows []Info, workerTag string, forceTag bool) {
			for i := range rows {
				if seen[rows[i].ID] {
					continue
				}
				seen[rows[i].ID] = true
				if forceTag || (workerTag != "" && rows[i].Worker == "") {
					rows[i].Worker = workerTag
				}
				rows[i].ReadOnly = false
				all = append(all, rows[i])
			}
		}
		if s.ownerProxy != nil {
			var rows []Info
			ok := workerJSONCtx(ctx, s.ownerProxy, path, v, &rows)
			if !ok {
				ok = workerJSONCtx(ctx, s.ownerProxy, "/api/sessions", v, &rows)
			}
			if ok {
				addRows(rows, "", true)
			}
			if s.proxy != nil {
				var teamRows []Info
				if workerJSONCtx(ctx, s.proxy, path, v, &teamRows) {
					addRows(teamRows, "team", false)
				}
			}
		} else if s.proxy != nil {
			var rows []Info
			ok := workerJSONCtx(ctx, s.proxy, path, v, &rows)
			if !ok {
				ok = workerJSONCtx(ctx, s.proxy, "/api/sessions", v, &rows)
			}
			if ok {
				addRows(rows, "", false)
			}
		}
		for _, nw := range s.allWorkerProxies() {
			var rows []Info
			if workerJSONCtx(ctx, nw.proxy, path, v, &rows) {
				addRows(rows, nw.id, false)
			}
		}
		sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
		return all
	}
	if v.policy != nil {
		var workerSocket string
		if s.grants != nil {
			if gr, ok := s.grants.Get(v.id); ok {
				if !gr.Active(time.Now()) {
					return []Info{}
				}
				workerSocket = gr.Socket
			}
		}
		primary := s.workerProxyFor(v.id, workerSocket)
		all := []Info{}
		if primary != nil {
			var ownRows []Info
			if workerJSONCtx(ctx, primary, path, v, &ownRows) {
				all = append(all, ownRows...)
			}
		}
		if s.ownerProxy != nil {
			var sharedRows []Info
			if workerJSONCtx(ctx, s.ownerProxy, path, v, &sharedRows) {
				for _, row := range sharedRows {
					if row.Shared {
						row.ReadOnly = true
						all = append(all, row)
					}
				}
			}
		}
		sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
		return all
	}
	all := []Info{}
	for _, worker := range []*httputil.ReverseProxy{s.proxy, s.ownerProxy} {
		var rows []Info
		if workerJSONCtx(ctx, worker, path, v, &rows) {
			all = append(all, rows...)
		}
	}
	sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
	return all
}
func (s *server) workerProxyFor(id, socket string) *httputil.ReverseProxy {
	if socket == "" {
		return s.proxy
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.workerProxies == nil {
		s.workerProxies = make(map[string]cachedWorkerProxy)
	}
	if entry, ok := s.workerProxies[id]; ok && entry.socket == socket {
		return entry.proxy
	}
	p := workerProxy(socket)
	s.workerProxies[id] = cachedWorkerProxy{socket: socket, proxy: p}
	return p
}
func (s *server) allWorkerProxies() []namedWorker {
	if s.grants == nil {
		return nil
	}
	now := time.Now()
	grants := s.grants.List()
	out := make([]namedWorker, 0, len(grants))
	for _, gr := range grants {
		if gr.Socket == "" || !gr.Active(now) {
			continue
		}
		if p := s.workerProxyFor(gr.ID, gr.Socket); p != nil {
			out = append(out, namedWorker{id: gr.ID, proxy: p})
		}
	}
	return out
}
func (s *server) gateway(w http.ResponseWriter, r *http.Request, route string, parts []string, v viewer) {
	var retireCh <-chan struct{}
	var workerSocket string
	var workerExpiresAt int64
	if s.grants != nil && v.role == "team" && v.policy != nil && v.id != "" {
		retireCh = s.grants.RetireChan(v.id)
		gr, ok := s.grants.Get(v.id)
		if !ok || !gr.Active(time.Now()) || (v.channel == "desktop" && !gr.AllowDesktop) || (v.channel == "web" && !gr.AllowWeb) {
			http.Error(w, "Please sign in again", 401)
			return
		}
		workerSocket = gr.Socket
		workerExpiresAt = gr.ExpiresAt
	}

	var primary *httputil.ReverseProxy
	launchForTeam := false
	shareForWorker := ""
	var sharePolicy *GrantPolicy
	if v.role == "owner" {
		primary = s.ownerProxy
		if primary == nil {
			primary = s.proxy
		}
		if parts[0] == "browser" && s.browserProxy != nil {
			primary = s.browserProxy
		}
		workerQuery := r.URL.Query().Get("worker")
		canTarget := route == "catalog" || route == "dirs" || route == "exec" || parts[0] == "files" || (route == "sessions" && r.Method == http.MethodPost)
		if workerQuery != "" && canTarget {
			if s.grants == nil {
				missing(w)
				return
			}
			gr, ok := s.grants.Get(workerQuery)
			if !ok {
				missing(w)
				return
			}
			primary = s.workerProxyFor(gr.ID, gr.Socket)
			if primary == nil {
				missing(w)
				return
			}
			if route == "sessions" {
				shareForWorker = gr.ID
				p := gr.Policy()
				sharePolicy = &p
			}
		} else if s.ownerProxy != nil && r.URL.Query().Get("execution") == "team" && canTarget {
			primary = s.proxy
			launchForTeam = true
		}

		workerProxies := s.allWorkerProxies()
		if route == "sessions" && r.Method == http.MethodGet && (s.ownerProxy != nil || len(workerProxies) > 0) {
			all := []Info{}
			seen := map[string]bool{}
			addRows := func(rows []Info, workerTag string, forceTag bool) {
				for i := range rows {
					if seen[rows[i].ID] {
						continue
					}
					seen[rows[i].ID] = true
					if forceTag || (workerTag != "" && rows[i].Worker == "") {
						rows[i].Worker = workerTag
					}
					rows[i].ReadOnly = false
					all = append(all, rows[i])
				}
			}
			path := "/api/visible-sessions"
			if r.URL.Query().Get("preview") == "1" {
				path += "?preview=1"
			}
			if s.ownerProxy != nil {
				var rows []Info
				ok := workerJSON(r, s.ownerProxy, path, v, &rows)
				if !ok {
					ok = workerJSON(r, s.ownerProxy, "/api/sessions", v, &rows)
				}
				if ok {
					addRows(rows, "", true)
				}
				if s.proxy != nil {
					var teamRows []Info
					if workerJSON(r, s.proxy, path, v, &teamRows) {
						addRows(teamRows, "team", false)
					}
				}
			} else if s.proxy != nil {
				var rows []Info
				ok := workerJSON(r, s.proxy, path, v, &rows)
				if !ok {
					ok = workerJSON(r, s.proxy, "/api/sessions", v, &rows)
				}
				if ok {
					addRows(rows, "", false)
				}
			}
			for _, nw := range workerProxies {
				var rows []Info
				if workerJSON(r, nw.proxy, path, v, &rows) {
					addRows(rows, nw.id, false)
				}
			}
			sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
			jsonOut(w, all)
			return
		}

		if len(parts) == 3 && parts[0] == "sessions" && (s.ownerProxy != nil || len(workerProxies) > 0) {
			check := "/api/session-access/" + parts[1]
			var meta Info
			candidates := make([]*httputil.ReverseProxy, 0, 2+len(workerProxies))
			for _, p := range []*httputil.ReverseProxy{s.ownerProxy, s.proxy} {
				if p != nil {
					candidates = append(candidates, p)
				}
			}
			for _, nw := range workerProxies {
				candidates = append(candidates, nw.proxy)
			}
			for _, p := range candidates {
				if workerJSON(r, p, check, v, &meta) {
					primary = p
					break
				}
			}
		}
	} else if v.policy != nil {
		primary = s.workerProxyFor(v.id, workerSocket)
		if primary == nil {
			missing(w)
			return
		}
		if route == "sessions" && r.Method == http.MethodGet && s.ownerProxy != nil {
			all := []Info{}
			path := "/api/visible-sessions"
			if r.URL.Query().Get("preview") == "1" {
				path += "?preview=1"
			}
			var ownRows []Info
			if workerJSON(r, primary, path, v, &ownRows) {
				all = append(all, ownRows...)
			}
			var sharedRows []Info
			if workerJSON(r, s.ownerProxy, path, v, &sharedRows) {
				for _, row := range sharedRows {
					if row.Shared {
						row.ReadOnly = true
						all = append(all, row)
					}
				}
			}
			sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
			jsonOut(w, all)
			return
		}
		if len(parts) == 3 && parts[0] == "sessions" {
			check := "/api/session-access/" + parts[1]
			var meta Info
			if !workerJSON(r, primary, check, v, &meta) {
				if s.ownerProxy != nil && r.Method == http.MethodGet && (parts[2] == "stream" || parts[2] == "output") && workerJSON(r, s.ownerProxy, check, v, &meta) {
					primary = s.ownerProxy
				} else {
					missing(w)
					return
				}
			}
		}
	} else {
		primary = s.proxy
		secondary := s.ownerProxy
		if route == "sessions" && r.Method == http.MethodGet && secondary != nil {
			all := []Info{}
			path := "/api/visible-sessions"
			if r.URL.Query().Get("preview") == "1" {
				path += "?preview=1"
			}
			for _, worker := range []*httputil.ReverseProxy{primary, secondary} {
				var rows []Info
				if workerJSON(r, worker, path, v, &rows) {
					all = append(all, rows...)
				}
			}
			sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
			jsonOut(w, all)
			return
		}
		if len(parts) == 3 && parts[0] == "sessions" && secondary != nil {
			check := "/api/session-access/" + parts[1]
			var meta Info
			if !workerJSON(r, primary, check, v, &meta) {
				if workerJSON(r, secondary, check, v, &meta) {
					primary = secondary
				} else {
					missing(w)
					return
				}
			}
			if primary == s.ownerProxy && (r.Method != http.MethodGet || (parts[2] != "stream" && parts[2] != "output")) {
				missing(w)
				return
			}
		}
	}

	if primary == nil {
		missing(w)
		return
	}
	if retireCh != nil {
		ctx, cancel := context.WithCancel(r.Context())
		defer cancel()
		go func() {
			var timer *time.Timer
			var expireCh <-chan time.Time
			resetExpire := func(exp int64) {
				if timer != nil {
					timer.Stop()
					timer = nil
					expireCh = nil
				}
				if exp > 0 {
					d := time.Until(time.Unix(exp, 0))
					if d < 0 {
						d = 0
					}
					timer = time.NewTimer(d)
					expireCh = timer.C
				}
			}
			resetExpire(workerExpiresAt)
			defer func() {
				if timer != nil {
					timer.Stop()
				}
			}()
			for {
				select {
				case <-retireCh:
					cancel()
					return
				case <-expireCh:
					if gr, ok := s.grants.Get(v.id); !ok || !gr.Active(time.Now()) {
						cancel()
						return
					} else {
						resetExpire(gr.ExpiresAt)
					}
				case <-ctx.Done():
					return
				}
			}
		}()
		r = r.WithContext(ctx)
	} else {
		r = r.Clone(r.Context())
	}
	r.Header = r.Header.Clone()
	r.Header.Del("X-Srv-Role")
	r.Header.Del("X-Srv-Viewer")
	r.Header.Del("X-Srv-Share")
	r.Header.Del("X-Srv-Share-For")
	r.Header.Del("X-Srv-Policy")
	r.Header.Set("X-Srv-Role", v.role)
	r.Header.Set("X-Srv-Viewer", v.id)
	if v.policy != nil {
		if b, err := json.Marshal(v.policy); err == nil {
			r.Header.Set("X-Srv-Policy", string(b))
		}
	}
	if launchForTeam && route == "sessions" {
		r.Header.Set("X-Srv-Share", "1")
	}
	if shareForWorker != "" && route == "sessions" {
		r.Header.Set("X-Srv-Share-For", shareForWorker)
		if sharePolicy != nil {
			if b, err := json.Marshal(sharePolicy); err == nil {
				r.Header.Set("X-Srv-Policy", string(b))
			}
		}
	}
	r.URL = cloneURL(r.URL)
	r.URL.Path = "/api/" + route
	r.URL.RawPath = ""
	if (v.policy != nil || shareForWorker != "") && s.adminClient != nil && (route == "sessions" && r.Method == http.MethodPost || (len(parts) == 3 && parts[0] == "sessions" && (parts[2] == "restart" || parts[2] == "shell"))) {
		_ = s.adminClient.prepareTools(r.Context())
	}
	if (route == "exec" || (len(parts) == 3 && parts[0] == "sessions" && parts[2] == "ask")) && r.Method == http.MethodPost {
		_ = http.NewResponseController(w).SetWriteDeadline(time.Time{})
	}
	primary.ServeHTTP(w, r)
	if r.Method == http.MethodPost && (route == "sessions" || (len(parts) == 3 && parts[0] == "sessions" && (parts[2] == "close" || parts[2] == "restart" || parts[2] == "shell" || parts[2] == "visibility" || parts[2] == "name"))) {
		s.notifyEvents()
	}
}
func cloneURL(u *url.URL) *url.URL {
	if u == nil {
		return nil
	}
	cp := *u
	return &cp
}
