//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

type viewer struct {
	role     string
	id       string
	policy   *GrantPolicy
	channel  string
	grantID  string
	deviceID string
}

func (v viewer) isGrant() bool     { return v.grantID != "" }
func (v viewer) isRootAdmin() bool { return v.role == "owner" && v.grantID == "" }

func (s *server) grantSessionsPath() string {
	if s.grants == nil || s.grants.path == "" {
		return ""
	}
	return filepath.Join(filepath.Dir(s.grants.path), "grant_sessions.json")
}

func (s *server) loadGrantSessionsLocked() {
	if s.grantSessionsLoaded {
		return
	}
	s.grantSessionsLoaded = true
	if s.grantSessions == nil {
		s.grantSessions = make(map[string]string)
	}
	p := s.grantSessionsPath()
	if p == "" {
		return
	}
	b, err := os.ReadFile(p)
	if err != nil {
		return
	}
	var loaded map[string]string
	if json.Unmarshal(b, &loaded) == nil {
		for sid, gid := range loaded {
			if sessionID.MatchString(sid) && ValidWorkerID(gid) {
				s.grantSessions[sid] = gid
			}
		}
	}
}

func (s *server) saveGrantSessionsLocked() {
	p := s.grantSessionsPath()
	if p == "" {
		return
	}
	b, err := json.MarshalIndent(s.grantSessions, "", "  ")
	if err != nil {
		return
	}
	if config.Atomic(p, append(b, '\n')) == nil {
		_ = os.Chmod(p, 0600)
	}
}

func (s *server) grantSessionOwner(sid string) string {
	if sid == "" {
		return ""
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.loadGrantSessionsLocked()
	return s.grantSessions[sid]
}

func (s *server) grantOwnsSession(grantID, sid string) bool {
	if grantID == "" || sid == "" {
		return false
	}
	return s.grantSessionOwner(sid) == grantID
}

func (s *server) setGrantSession(sid, grantID string) {
	if !sessionID.MatchString(sid) || !ValidWorkerID(grantID) {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.loadGrantSessionsLocked()
	s.grantSessions[sid] = grantID
	s.saveGrantSessionsLocked()
}

func (s *server) deleteGrantSession(sid string) {
	if sid == "" {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.loadGrantSessionsLocked()
	if _, ok := s.grantSessions[sid]; ok {
		delete(s.grantSessions, sid)
		s.saveGrantSessionsLocked()
	}
}

func (s *server) grantSessionIDs(grantID string) []string {
	if grantID == "" {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.loadGrantSessionsLocked()
	var out []string
	for sid, gid := range s.grantSessions {
		if gid == grantID {
			out = append(out, sid)
		}
	}
	sort.Strings(out)
	return out
}

func resolveOwnedSelector(owned []Info, selector string) (string, bool) {
	sel := strings.TrimSpace(selector)
	if sel == "" {
		return "", false
	}
	for _, info := range owned {
		if info.ID == sel {
			return info.ID, true
		}
	}
	low := strings.ToLower(sel)
	var prefixMatch, exactName, fuzzy []string
	for _, info := range owned {
		if strings.HasPrefix(strings.ToLower(info.ID), low) {
			prefixMatch = append(prefixMatch, info.ID)
		}
		if strings.EqualFold(strings.TrimSpace(info.Name), sel) {
			exactName = append(exactName, info.ID)
		} else if strings.Contains(strings.ToLower(info.Name+" "+info.Agent+" "+info.Dir), low) {
			fuzzy = append(fuzzy, info.ID)
		}
	}
	for _, list := range [][]string{prefixMatch, exactName, fuzzy} {
		if len(list) == 1 {
			return list[0], true
		}
	}
	return "", false
}

func forwardGrantCreateSession(w http.ResponseWriter, r *http.Request, proxy *httputil.ReverseProxy, route, grantID string, record func(sessionID, grantID string)) bool {
	if proxy == nil {
		missing(w)
		return false
	}
	bodyBytes, err := io.ReadAll(io.LimitReader(r.Body, 4<<20))
	if err != nil {
		http.Error(w, "Failed to read request body", http.StatusBadRequest)
		return false
	}
	upReq, err := http.NewRequestWithContext(r.Context(), r.Method, "http://worker/api/"+route, bytes.NewReader(bodyBytes))
	if err != nil {
		http.Error(w, "Bad request", http.StatusBadRequest)
		return false
	}
	upReq.Header = r.Header.Clone()
	upReq.Header.Del("X-Srv-Role")
	upReq.Header.Del("X-Srv-Viewer")
	upReq.Header.Del("X-Srv-Share")
	upReq.Header.Del("X-Srv-Share-For")
	upReq.Header.Del("X-Srv-Policy")
	upReq.Header.Set("X-Srv-Role", "owner")
	upReq.Header.Set("X-Srv-Viewer", "")
	if proxy.Director != nil {
		proxy.Director(upReq)
	}
	transport := proxy.Transport
	if transport == nil {
		transport = http.DefaultTransport
	}
	res, err := transport.RoundTrip(upReq)
	if err != nil {
		http.Error(w, "Upstream unavailable", http.StatusBadGateway)
		return false
	}
	defer res.Body.Close()
	respBytes, err := io.ReadAll(io.LimitReader(res.Body, 4<<20))
	if err != nil {
		http.Error(w, "Upstream read failed", http.StatusBadGateway)
		return false
	}
	if res.StatusCode >= 200 && res.StatusCode < 300 {
		if route == "sessions" {
			var info Info
			if json.Unmarshal(respBytes, &info) == nil && info.ID != "" {
				record(info.ID, grantID)
			}
		} else if route == "sessions/fleet" {
			var fleet FleetResponse
			if json.Unmarshal(respBytes, &fleet) == nil {
				for _, item := range fleet.Results {
					if item.SessionID != "" {
						record(item.SessionID, grantID)
					}
				}
			}
		}
	}
	if ct := res.Header.Get("Content-Type"); ct != "" {
		w.Header().Set("Content-Type", ct)
	}
	w.WriteHeader(res.StatusCode)
	_, _ = w.Write(respBytes)
	return res.StatusCode >= 200 && res.StatusCode < 300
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

type cachedSessionRoute struct {
	proxy     *httputil.ReverseProxy
	expiresAt int64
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
func workerJSONTimeout(ctx context.Context, proxy *httputil.ReverseProxy, path string, v viewer, timeout time.Duration, out any) bool {
	if proxy == nil {
		return false
	}
	ctx, cancel := context.WithTimeout(ctx, timeout)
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

func workerJSONCtx(ctx context.Context, proxy *httputil.ReverseProxy, path string, v viewer, out any) bool {
	return workerJSONTimeout(ctx, proxy, path, v, 2*time.Second, out)
}

func (s *server) resolveSessionProxy(ctx context.Context, sessionID string, candidates []*httputil.ReverseProxy, v viewer) *httputil.ReverseProxy {
	if len(candidates) == 0 {
		return nil
	}
	nowNano := time.Now().UnixNano()
	if raw, ok := s.sessionRoutes.Load(sessionID); ok {
		entry := raw.(cachedSessionRoute)
		if nowNano < entry.expiresAt && entry.proxy != nil {
			for _, c := range candidates {
				if c == entry.proxy {
					return entry.proxy
				}
			}
		}
	}
	if len(candidates) == 1 {
		s.sessionRoutes.Store(sessionID, cachedSessionRoute{proxy: candidates[0], expiresAt: nowNano + int64(30*time.Second)})
		return candidates[0]
	}

	check := "/api/session-access/" + sessionID
	probeCtx, cancel := context.WithTimeout(ctx, 500*time.Millisecond)
	defer cancel()
	hits := make([]bool, len(candidates))
	var wg sync.WaitGroup
	for i, p := range candidates {
		if p == nil {
			continue
		}
		wg.Add(1)
		go func(idx int, pr *httputil.ReverseProxy) {
			defer wg.Done()
			var meta Info
			if workerJSONTimeout(probeCtx, pr, check, v, 450*time.Millisecond, &meta) {
				hits[idx] = true
				if idx == 0 {
					cancel()
				}
			}
		}(i, p)
	}
	wg.Wait()
	for i, ok := range hits {
		if ok {
			s.sessionRoutes.Store(sessionID, cachedSessionRoute{proxy: candidates[i], expiresAt: nowNano + int64(30*time.Second)})
			return candidates[i]
		}
	}
	return nil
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
	return s.collectSessionsParallel(ctx, v, preview)
}

func (s *server) collectSessionsParallel(ctx context.Context, v viewer, preview bool) []Info {
	if s.proxy == nil && s.ownerProxy == nil {
		return s.visibleSessions(v, preview)
	}
	path := "/api/visible-sessions"
	if preview {
		path += "?preview=1"
	}

	type fetchSlot struct {
		proxy      *httputil.ReverseProxy
		fallback   string
		workerTag  string
		forceTag   bool
		sharedOnly bool
	}

	var slots []fetchSlot
	switch {
	case v.role == "owner":
		if s.ownerProxy != nil {
			slots = append(slots, fetchSlot{proxy: s.ownerProxy, fallback: "/api/sessions", workerTag: "", forceTag: true})
			if v.isRootAdmin() && s.proxy != nil {
				slots = append(slots, fetchSlot{proxy: s.proxy, workerTag: "team"})
			}
		} else if s.proxy != nil {
			slots = append(slots, fetchSlot{proxy: s.proxy, fallback: "/api/sessions"})
		}
		if v.isRootAdmin() {
			for _, nw := range s.allWorkerProxies() {
				slots = append(slots, fetchSlot{proxy: nw.proxy, workerTag: nw.id})
			}
		}

	case v.policy != nil:
		var workerSocket string
		if s.grants != nil {
			if gr, ok := s.grants.Get(v.id); ok {
				if !gr.Active(time.Now()) {
					return []Info{}
				}
				workerSocket = gr.Socket
			}
		}
		if primary := s.workerProxyFor(v.id, workerSocket); primary != nil {
			slots = append(slots, fetchSlot{proxy: primary})
		}
		if s.ownerProxy != nil {
			slots = append(slots, fetchSlot{proxy: s.ownerProxy, sharedOnly: true})
		}

	default:
		for _, worker := range []*httputil.ReverseProxy{s.proxy, s.ownerProxy} {
			if worker != nil {
				slots = append(slots, fetchSlot{proxy: worker})
			}
		}
	}

	if len(slots) == 0 {
		return []Info{}
	}

	results := make([][]Info, len(slots))
	var wg sync.WaitGroup
	for i, sl := range slots {
		wg.Add(1)
		go func(idx int, slot fetchSlot) {
			defer wg.Done()
			var rows []Info
			ok := workerJSONTimeout(ctx, slot.proxy, path, v, 1500*time.Millisecond, &rows)
			if !ok && slot.fallback != "" {
				ok = workerJSONTimeout(ctx, slot.proxy, slot.fallback, v, 1500*time.Millisecond, &rows)
			}
			if ok {
				results[idx] = rows
			}
		}(i, sl)
	}
	wg.Wait()

	all := make([]Info, 0, 16)
	seen := map[string]bool{}
	for i, rows := range results {
		slot := slots[i]
		for j := range rows {
			row := rows[j]
			if slot.sharedOnly {
				if !row.Shared {
					continue
				}
				row.ReadOnly = true
			}
			if v.role == "owner" {
				if seen[row.ID] {
					continue
				}
				seen[row.ID] = true
				if v.isGrant() {
					if !s.grantOwnsSession(v.grantID, row.ID) {
						continue
					}
					row.Worker = ""
				} else {
					if slot.forceTag || (slot.workerTag != "" && row.Worker == "") {
						row.Worker = slot.workerTag
					}
					if ownerGrant := s.grantSessionOwner(row.ID); ownerGrant != "" {
						row.Worker = ownerGrant
					}
				}
				row.ReadOnly = false
			}
			all = append(all, row)
		}
	}
	sort.Slice(all, func(i, j int) bool { return all[i].Started < all[j].Started })
	return all
}

type compactOrLegacyRow struct {
	ID       string   `json:"id"`
	Name     string   `json:"name,omitempty"`
	Agent    string   `json:"agent"`
	Dir      string   `json:"dir"`
	Worker   string   `json:"worker,omitempty"`
	State    string   `json:"state,omitempty"`
	Model    string   `json:"model,omitempty"`
	Effort   string   `json:"effort,omitempty"`
	CtxPct   *int     `json:"ctx_pct,omitempty"`
	LastLine string   `json:"last_line,omitempty"`
	// Legacy Info fallback fields when talking to a pre-upgrade worker:
	Preview []string `json:"preview,omitempty"`
	Waiting bool     `json:"waiting,omitempty"`
	Exited  bool     `json:"exited,omitempty"`
	Shell   bool     `json:"shell,omitempty"`
	Shared  bool     `json:"shared,omitempty"`
	Started int64    `json:"started,omitempty"`
}

func (row compactOrLegacyRow) toCompact() sessionwire.CompactSession {
	if row.State != "" {
		return sessionwire.CompactSession{
			ID:       row.ID,
			Name:     row.Name,
			Agent:    row.Agent,
			Dir:      row.Dir,
			Worker:   row.Worker,
			State:    row.State,
			Model:    row.Model,
			Effort:   row.Effort,
			CtxPct:   row.CtxPct,
			LastLine: row.LastLine,
		}
	}
	return ExtractCompactSession(Info{
		ID:      row.ID,
		Launch:  Launch{Agent: row.Agent, Dir: row.Dir, Name: row.Name, Model: row.Model, Effort: row.Effort},
		Worker:  row.Worker,
		Preview: row.Preview,
		Waiting: row.Waiting,
		Exited:  row.Exited,
		Shell:   row.Shell,
	}, nil)
}

func (s *server) collectCompactSessions(ctx context.Context, v viewer) []sessionwire.CompactSession {
	if s.proxy == nil && s.ownerProxy == nil {
		return s.visibleCompactSessions(v)
	}
	const compactPath = "/api/visible-sessions?compact=1&preview=1"

	type fetchSlot struct {
		proxy      *httputil.ReverseProxy
		fallback   string
		workerTag  string
		forceTag   bool
		sharedOnly bool
	}

	var slots []fetchSlot
	switch {
	case v.role == "owner":
		if s.ownerProxy != nil {
			slots = append(slots, fetchSlot{proxy: s.ownerProxy, fallback: "/api/sessions?compact=1&preview=1", workerTag: "", forceTag: true})
			if v.isRootAdmin() && s.proxy != nil {
				slots = append(slots, fetchSlot{proxy: s.proxy, workerTag: "team"})
			}
		} else if s.proxy != nil {
			slots = append(slots, fetchSlot{proxy: s.proxy, fallback: "/api/sessions?compact=1&preview=1"})
		}
		if v.isRootAdmin() {
			for _, nw := range s.allWorkerProxies() {
				slots = append(slots, fetchSlot{proxy: nw.proxy, workerTag: nw.id})
			}
		}

	case v.policy != nil:
		var workerSocket string
		if s.grants != nil {
			if gr, ok := s.grants.Get(v.id); ok {
				if !gr.Active(time.Now()) {
					return []sessionwire.CompactSession{}
				}
				workerSocket = gr.Socket
			}
		}
		if primary := s.workerProxyFor(v.id, workerSocket); primary != nil {
			slots = append(slots, fetchSlot{proxy: primary})
		}
		if s.ownerProxy != nil {
			slots = append(slots, fetchSlot{proxy: s.ownerProxy, sharedOnly: true})
		}

	default:
		for _, worker := range []*httputil.ReverseProxy{s.proxy, s.ownerProxy} {
			if worker != nil {
				slots = append(slots, fetchSlot{proxy: worker})
			}
		}
	}

	if len(slots) == 0 {
		return []sessionwire.CompactSession{}
	}

	results := make([][]compactOrLegacyRow, len(slots))
	var wg sync.WaitGroup
	for i, sl := range slots {
		wg.Add(1)
		go func(idx int, slot fetchSlot) {
			defer wg.Done()
			var rows []compactOrLegacyRow
			ok := workerJSONTimeout(ctx, slot.proxy, compactPath, v, 1500*time.Millisecond, &rows)
			if !ok && slot.fallback != "" {
				ok = workerJSONTimeout(ctx, slot.proxy, slot.fallback, v, 1500*time.Millisecond, &rows)
			}
			if ok {
				results[idx] = rows
			}
		}(i, sl)
	}
	wg.Wait()

	all := make([]sessionwire.CompactSession, 0, 16)
	seen := map[string]bool{}
	for i, rows := range results {
		slot := slots[i]
		for _, raw := range rows {
			if slot.sharedOnly && !raw.Shared {
				continue
			}
			cs := raw.toCompact()
			if v.role == "owner" {
				if seen[cs.ID] {
					continue
				}
				seen[cs.ID] = true
				if v.isGrant() {
					if !s.grantOwnsSession(v.grantID, cs.ID) {
						continue
					}
					cs.Worker = ""
				} else {
					if slot.forceTag || (slot.workerTag != "" && cs.Worker == "") {
						cs.Worker = slot.workerTag
					}
					if ownerGrant := s.grantSessionOwner(cs.ID); ownerGrant != "" {
						cs.Worker = ownerGrant
					}
				}
			}
			all = append(all, cs)
		}
	}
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
	var devRetireCh <-chan struct{}
	var workerSocket string
	var workerExpiresAt int64
	if s.grants != nil && v.isGrant() {
		retireCh = s.grants.RetireChan(v.grantID)
		if v.deviceID != "" {
			devRetireCh = s.grants.RetireDeviceChan(v.grantID, v.deviceID)
		}
		gr, ok := s.grants.Get(v.grantID)
		if !ok || !gr.Active(time.Now()) || (v.channel == "desktop" && !gr.AllowDesktop) || (v.channel == "web" && !gr.AllowWeb) || (v.deviceID != "" && !s.grants.HasDevice(v.grantID, v.deviceID)) {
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
		if v.isGrant() && route == "catalog" && r.Method == http.MethodGet {
			var cat map[string]any
			if !workerJSON(r, primary, "/api/catalog", viewer{role: "owner"}, &cat) {
				http.Error(w, "Upstream unavailable", http.StatusBadGateway)
				return
			}
			cat["isAdmin"] = false
			cat["canInvite"] = false
			cat["fullAccess"] = true
			jsonOut(w, cat)
			return
		}
		if v.isGrant() {
			if len(parts) == 3 && parts[0] == "sessions" {
				if !s.grantOwnsSession(v.grantID, parts[1]) {
					missing(w)
					return
				}
			}
			if (route == "sessions" || route == "sessions/fleet") && r.Method == http.MethodPost {
				if forwardGrantCreateSession(w, r, primary, route, v.grantID, s.setGrantSession) {
					s.notifyEvents()
				}
				return
			}
			if route == "sessions/ask-batch" && r.Method == http.MethodPost {
				var req AskBatchRequest
				if !decode(w, r, &req) {
					return
				}
				owned := s.collectSessionsParallel(r.Context(), v, false)
				for i := range req.Prompts {
					id, ok := resolveOwnedSelector(owned, req.Prompts[i].Session)
					if !ok {
						missing(w)
						return
					}
					req.Prompts[i].Session = id
				}
				b, err := json.Marshal(req)
				if err != nil {
					http.Error(w, "Invalid JSON", http.StatusBadRequest)
					return
				}
				r.Body = io.NopCloser(bytes.NewReader(b))
				r.ContentLength = int64(len(b))
			}
			if route == "sessions/wait" && r.Method == http.MethodPost {
				var req WaitRequest
				if !decode(w, r, &req) {
					return
				}
				owned := s.collectSessionsParallel(r.Context(), v, false)
				watchAll := len(req.Sessions) == 0
				for _, sel := range req.Sessions {
					if strings.TrimSpace(sel) == "*" {
						watchAll = true
						break
					}
				}
				if watchAll {
					if len(owned) == 0 {
						missing(w)
						return
					}
					ids := make([]string, 0, len(owned))
					for _, info := range owned {
						ids = append(ids, info.ID)
					}
					req.Sessions = ids
				} else {
					resolved := make([]string, 0, len(req.Sessions))
					for _, sel := range req.Sessions {
						id, ok := resolveOwnedSelector(owned, sel)
						if !ok {
							missing(w)
							return
						}
						resolved = append(resolved, id)
					}
					req.Sessions = resolved
				}
				b, err := json.Marshal(req)
				if err != nil {
					http.Error(w, "Invalid JSON", http.StatusBadRequest)
					return
				}
				r.Body = io.NopCloser(bytes.NewReader(b))
				r.ContentLength = int64(len(b))
			}
		}
		if v.isRootAdmin() {
			workerQuery := r.URL.Query().Get("worker")
			canTarget := route == "catalog" || route == "dirs" || route == "exec" || parts[0] == "files" || ((route == "sessions" || route == "sessions/fleet" || route == "sessions/ask-batch" || route == "sessions/wait") && r.Method == http.MethodPost)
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
		}

		var workerProxies []namedWorker
		if v.isRootAdmin() {
			workerProxies = s.allWorkerProxies()
		}
		if route == "sessions" && r.Method == http.MethodGet && (s.ownerProxy != nil || len(workerProxies) > 0) {
			if r.URL.Query().Get("compact") == "1" {
				all := s.collectCompactSessions(r.Context(), v)
				jsonOut(w, all)
				return
			}
			all := s.collectSessionsParallel(r.Context(), v, r.URL.Query().Get("preview") == "1")
			jsonOut(w, all)
			return
		}

		if v.isRootAdmin() && len(parts) == 3 && parts[0] == "sessions" && (s.ownerProxy != nil || len(workerProxies) > 0) {
			candidates := make([]*httputil.ReverseProxy, 0, 2+len(workerProxies))
			for _, p := range []*httputil.ReverseProxy{s.ownerProxy, s.proxy} {
				if p != nil {
					candidates = append(candidates, p)
				}
			}
			for _, nw := range workerProxies {
				candidates = append(candidates, nw.proxy)
			}
			if found := s.resolveSessionProxy(r.Context(), parts[1], candidates, v); found != nil {
				primary = found
			}
		}
	} else if v.policy != nil {
		primary = s.workerProxyFor(v.id, workerSocket)
		if primary == nil {
			missing(w)
			return
		}
		if route == "sessions" && r.Method == http.MethodGet && s.ownerProxy != nil {
			if r.URL.Query().Get("compact") == "1" {
				jsonOut(w, s.collectCompactSessions(r.Context(), v))
				return
			}
			jsonOut(w, s.collectSessionsParallel(r.Context(), v, r.URL.Query().Get("preview") == "1"))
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
			if r.URL.Query().Get("compact") == "1" {
				jsonOut(w, s.collectCompactSessions(r.Context(), v))
				return
			}
			jsonOut(w, s.collectSessionsParallel(r.Context(), v, r.URL.Query().Get("preview") == "1"))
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
				case <-devRetireCh:
					cancel()
					return
				case <-expireCh:
					if gr, ok := s.grants.Get(v.grantID); !ok || !gr.Active(time.Now()) {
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
	if v.role == "owner" {
		r.Header.Set("X-Srv-Viewer", "")
	} else {
		r.Header.Set("X-Srv-Viewer", v.id)
	}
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
	if (route == "exec" || route == "sessions/ask-batch" || route == "sessions/wait" || (len(parts) == 3 && parts[0] == "sessions" && parts[2] == "ask")) && r.Method == http.MethodPost {
		_ = http.NewResponseController(w).SetWriteDeadline(time.Time{})
	}
	primary.ServeHTTP(w, r)
	if len(parts) == 3 && parts[0] == "sessions" && parts[2] == "close" && r.Method == http.MethodPost {
		s.sessionRoutes.Delete(parts[1])
		s.deleteGrantSession(parts[1])
	}
	if r.Method == http.MethodPost && (route == "sessions" || route == "sessions/fleet" || (len(parts) == 3 && parts[0] == "sessions" && (parts[2] == "close" || parts[2] == "restart" || parts[2] == "shell" || parts[2] == "visibility" || parts[2] == "name"))) {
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
