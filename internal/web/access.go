//go:build !windows

package web

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httputil"
	"sort"
	"strings"
	"time"

	"srv.local/launcher/internal/command"
)

type viewer struct {
	role string
	id   string
}
type viewerKey struct{}
type releaseToTeamKey struct{}

func withViewer(r *http.Request, v viewer) *http.Request {
	return r.WithContext(context.WithValue(r.Context(), viewerKey{}, v))
}
func workerViewer(r *http.Request) viewer {
	if r.Header.Get("X-Srv-Role") == "team" {
		id := r.Header.Get("X-Srv-Viewer")
		if !sessionID.MatchString(id) {
			return viewer{role: "denied"}
		}
		return viewer{"team", id}
	}
	return viewer{role: "owner"}
}
func (s *server) visible(p *session, v viewer) bool {
	return v.role == "owner" || v.role == "team" && ((!s.personal && p.owner == v.id) || p.status().Shared)
}
func (s *server) writable(p *session, v viewer) bool {
	return v.role == "owner" || !s.personal && s.visible(p, v)
}
func (s *server) canShare(p *session, v viewer) bool {
	return s.worker && (v.role == "owner" || (!s.personal && v.role == "team" && p.owner == v.id))
}

func (s *server) sessionInfo(p *session, v viewer, preview bool) Info {
	info := p.status()
	if preview {
		info = p.preview()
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
	lines := strings.Split(strings.TrimSpace(p.vt.String()), "\n")
	if len(lines) < 8 {
		need := min(p.count, uint64(8-len(lines)))
		before := make([]string, 0, int(need))
		for i := p.count - need; i < p.count; i++ {
			before = append(before, command.Clean(p.lines[i%historyLines]))
		}
		lines = append(before, lines...)
	}
	info.Preview = lines[max(0, len(lines)-8):]
	last := strings.ToLower(strings.Join(info.Preview[max(0, len(info.Preview)-3):], "\n"))
	info.Waiting = !info.Shell && !info.Exited && (strings.Contains(last, "(y/n)") || strings.Contains(last, "[y/n]") || strings.Contains(last, "awaiting approval") || strings.Contains(last, "allow this action") || strings.Contains(last, "waiting for approval") || strings.Contains(last, "login to openai?"))
	return info
}

func workerRequest(r *http.Request, method, path string, v viewer) *http.Request {
	out, _ := http.NewRequestWithContext(r.Context(), method, "http://worker"+path, nil)
	out.Header.Set("X-Srv-Role", v.role)
	out.Header.Set("X-Srv-Viewer", v.id)
	return out
}
func workerJSON(r *http.Request, proxy *httputil.ReverseProxy, path string, v viewer, out any) bool {
	if proxy == nil {
		return false
	}
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	req := workerRequest(r.WithContext(ctx), http.MethodGet, path, v)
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
func (s *server) gateway(w http.ResponseWriter, r *http.Request, route string, parts []string, v viewer) {
	primary, secondary := s.proxy, s.ownerProxy
	if v.role == "owner" && secondary != nil {
		primary, secondary = secondary, primary
	}
	launchForTeam := v.role == "owner" && s.ownerProxy != nil && r.URL.Query().Get("execution") == "team" &&
		(route == "catalog" || route == "dirs" || route == "sessions" && r.Method == http.MethodPost)
	if launchForTeam {
		primary = s.proxy
	}
	if route == "sessions" && r.Method == http.MethodGet && s.ownerProxy != nil {
		all := []Info{}
		path := "/api/visible-sessions"
		if r.URL.Query().Get("preview") == "1" {
			path += "?preview=1"
		}
		for _, worker := range []*httputil.ReverseProxy{primary, secondary} {
			var rows []Info
			ok := workerJSON(r, worker, path, v, &rows)
			if !ok && v.role == "owner" && worker == s.ownerProxy {
				ok = workerJSON(r, worker, "/api/sessions", v, &rows)
			}
			if ok {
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
			} else if v.role == "team" {
				missing(w)
				return
			}
		}
		if v.role == "team" && primary == s.ownerProxy && (r.Method != http.MethodGet || parts[2] != "stream") {
			missing(w)
			return
		}
	}
	r = r.Clone(r.Context())
	r.Header.Del("X-Srv-Role")
	r.Header.Del("X-Srv-Viewer")
	r.Header.Del("X-Srv-Share")
	r.Header.Set("X-Srv-Role", v.role)
	r.Header.Set("X-Srv-Viewer", v.id)
	if launchForTeam && route == "sessions" {
		r.Header.Set("X-Srv-Share", "1")
	}
	r.URL.Path = "/api/" + route
	r.URL.RawPath = ""
	primary.ServeHTTP(w, r)
}
