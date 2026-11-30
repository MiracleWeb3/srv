//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/skip2/go-qrcode"
	"srv.local/launcher/internal/config"
)

type adminWorkerStats struct {
	MemoryBytes uint64 `json:"memory_bytes"`
	CPUUsec     uint64 `json:"cpu_usec"`
	Active      bool   `json:"active"`
	UID         int    `json:"uid,omitempty"`
}

type adminEnsureReq struct {
	ID             string   `json:"id"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
}

type adminEnsureResp struct {
	Socket string `json:"socket"`
	UID    int    `json:"uid"`
	Home   string `json:"home"`
}

type adminUpdateReq struct {
	ID             string   `json:"id"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	PreviousDirs   []string `json:"previous_dirs,omitempty"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
}

type adminIDReq struct {
	ID string `json:"id"`
}

type adminDeleteReq struct {
	ID           string   `json:"id"`
	PurgeFiles   bool     `json:"purge_files,omitempty"`
	PreviousDirs []string `json:"previous_dirs,omitempty"`
}

type adminUpstreamError struct {
	status int
	msg    string
}

func (e *adminUpstreamError) Error() string {
	if e.msg != "" {
		return e.msg
	}
	return fmt.Sprintf("admin upstream HTTP %d", e.status)
}

type adminClient struct {
	http *http.Client
}

func newAdminClient(socketPath string) *adminClient {
	return &adminClient{
		http: &http.Client{
			Transport: unixTransport(socketPath),
			Timeout:   15 * time.Second,
		},
	}
}

func (c *adminClient) call(ctx context.Context, method, path string, in, out any) error {
	var body io.Reader
	if in != nil {
		b, err := json.Marshal(in)
		if err != nil {
			return err
		}
		body = bytes.NewReader(b)
	}
	req, err := http.NewRequestWithContext(ctx, method, "http://admin"+path, body)
	if err != nil {
		return err
	}
	if in != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	res, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode >= 300 {
		msg, _ := io.ReadAll(io.LimitReader(res.Body, 512))
		return &adminUpstreamError{status: res.StatusCode, msg: strings.TrimSpace(string(msg))}
	}
	if out != nil {
		return json.NewDecoder(io.LimitReader(res.Body, 2<<20)).Decode(out)
	}
	return nil
}

func (c *adminClient) ensure(ctx context.Context, req adminEnsureReq) (adminEnsureResp, error) {
	var resp adminEnsureResp
	err := c.call(ctx, http.MethodPost, "/admin/workers/ensure", req, &resp)
	return resp, err
}

func (c *adminClient) update(ctx context.Context, req adminUpdateReq) error {
	return c.call(ctx, http.MethodPost, "/admin/workers/update", req, nil)
}

func (c *adminClient) freeze(ctx context.Context, id string) error {
	return c.call(ctx, http.MethodPost, "/admin/workers/freeze", adminIDReq{ID: id}, nil)
}

func (c *adminClient) unfreeze(ctx context.Context, id string) error {
	return c.call(ctx, http.MethodPost, "/admin/workers/unfreeze", adminIDReq{ID: id}, nil)
}

func (c *adminClient) kick(ctx context.Context, id string) error {
	return c.call(ctx, http.MethodPost, "/admin/workers/kick", adminIDReq{ID: id}, nil)
}

func (c *adminClient) delete(ctx context.Context, req adminDeleteReq) error {
	return c.call(ctx, http.MethodPost, "/admin/workers/delete", req, nil)
}

func (c *adminClient) prepareTools(ctx context.Context) error {
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	return c.call(ctx, http.MethodPost, "/admin/workers/prepare-tools", nil, nil)
}

func (c *adminClient) stats(ctx context.Context) (map[string]adminWorkerStats, error) {
	ctx, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	var out map[string]adminWorkerStats
	if err := c.call(ctx, http.MethodGet, "/admin/workers/stats", nil, &out); err != nil {
		return nil, err
	}
	return out, nil
}

type GrantView struct {
	Grant
	WebURL        string            `json:"web_url"`
	JoinCmd       string            `json:"join_cmd"`
	InstallCmd    string            `json:"install_cmd"`
	InstallWinCmd string            `json:"install_win_cmd"`
	Sessions      int               `json:"sessions"`
	Stats         *adminWorkerStats `json:"stats,omitempty"`
}

type optionalStringSlice struct {
	set   bool
	value []string
}

func (o *optionalStringSlice) UnmarshalJSON(b []byte) error {
	o.set = true
	if bytes.Equal(bytes.TrimSpace(b), []byte("null")) {
		o.value = nil
		return nil
	}
	var s []string
	if err := json.Unmarshal(b, &s); err != nil {
		return err
	}
	o.value = s
	return nil
}

type createGrantReq struct {
	ID             string   `json:"id"`
	Label          string   `json:"label,omitempty"`
	ReadOnly       bool     `json:"read_only,omitempty"`
	AllowDesktop   *bool    `json:"allow_desktop,omitempty"`
	AllowWeb       *bool    `json:"allow_web,omitempty"`
	AllowShell     bool     `json:"allow_shell,omitempty"`
	AllowedAgents  []string `json:"allowed_agents"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	MaxSessions    int      `json:"max_sessions,omitempty"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	ExpiresAt      int64    `json:"expires_at,omitempty"`
	Status         string   `json:"status,omitempty"`
	Socket         string   `json:"socket,omitempty"`
}

type patchGrantReq struct {
	Label          *string             `json:"label,omitempty"`
	Status         *string             `json:"status,omitempty"`
	ReadOnly       *bool               `json:"read_only,omitempty"`
	AllowDesktop   *bool               `json:"allow_desktop,omitempty"`
	AllowWeb       *bool               `json:"allow_web,omitempty"`
	AllowShell     *bool               `json:"allow_shell,omitempty"`
	AllowedAgents  optionalStringSlice `json:"allowed_agents"`
	IsolatedAgents optionalStringSlice `json:"isolated_agents"`
	AllowedDirs    optionalStringSlice `json:"allowed_dirs"`
	MaxSessions    *int                `json:"max_sessions,omitempty"`
	MemoryMB       *int                `json:"memory_mb,omitempty"`
	CPUPercent     *int                `json:"cpu_percent,omitempty"`
	ExpiresAt      *int64              `json:"expires_at,omitempty"`
	Socket         *string             `json:"socket,omitempty"`
}

func isAdminRoute(r *http.Request, parts []string) bool {
	if len(parts) < 2 || parts[0] != "admin" || parts[1] != "grants" {
		return false
	}
	switch len(parts) {
	case 2:
		return r.Method == http.MethodGet || r.Method == http.MethodPost
	case 3:
		return ValidWorkerID(parts[2]) && (r.Method == http.MethodPatch || r.Method == http.MethodDelete)
	case 4:
		if !ValidWorkerID(parts[2]) {
			return false
		}
		switch parts[3] {
		case "rotate", "kick":
			return r.Method == http.MethodPost
		case "qr.svg":
			return r.Method == http.MethodGet
		}
	}
	return false
}

func (s *server) grantWebURL(token string) string {
	return "https://" + s.cfg.Domain + "/?key=" + url.QueryEscape(token)
}

func (s *server) releaseBaseURL() string {
	if custom := strings.TrimSpace(os.Getenv("SRV_RELEASE_URL")); custom != "" {
		return strings.TrimRight(custom, "/")
	}
	if rest, ok := strings.CutPrefix(s.cfg.Domain, "srv."); ok && rest != "" {
		return "https://get." + rest
	}
	return "https://get.95.133.236.222.sslip.io"
}

func (s *server) makeGrantView(gr Grant, sessions int, stats map[string]adminWorkerStats) GrantView {
	webURL := s.grantWebURL(gr.Token)
	rel := s.releaseBaseURL()
	v := GrantView{
		Grant:         gr,
		WebURL:        webURL,
		JoinCmd:       "srv join '" + webURL + "'",
		InstallCmd:    fmt.Sprintf("curl -fsSL %s/install.sh | SRV_JOIN_URL='%s' sh", rel, webURL),
		InstallWinCmd: fmt.Sprintf("$env:SRV_JOIN_URL='%s'; irm %s/install.ps1 | iex", webURL, rel),
		Sessions:      sessions,
	}
	if stats != nil {
		if st, ok := stats[gr.ID]; ok {
			cp := st
			v.Stats = &cp
		}
	}
	return v
}

func sessionCountsByWorker(sessions []Info) map[string]int {
	counts := map[string]int{}
	for _, info := range sessions {
		if !info.Exited && info.Worker != "" {
			counts[info.Worker]++
		}
	}
	return counts
}

func (s *server) workerSessionCounts(ctx context.Context) map[string]int {
	return sessionCountsByWorker(s.collectSessions(ctx, viewer{role: "owner"}, false))
}

func (s *server) listGrantViewsWithSessions(ctx context.Context, sessions []Info) []GrantView {
	if s.grants == nil {
		return []GrantView{}
	}
	grants := s.grants.List()
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(ctx)
	}
	counts := sessionCountsByWorker(sessions)
	views := make([]GrantView, 0, len(grants))
	for _, gr := range grants {
		views = append(views, s.makeGrantView(gr, counts[gr.ID], stats))
	}
	return views
}

func (s *server) listGrantViews(ctx context.Context) []GrantView {
	if s.grants == nil {
		return []GrantView{}
	}
	return s.listGrantViewsWithSessions(ctx, s.collectSessions(ctx, viewer{role: "owner"}, false))
}

func writeAdminUpstreamError(w http.ResponseWriter, err error) {
	var ue *adminUpstreamError
	if errors.As(err, &ue) && ue.status >= 400 && ue.status < 500 {
		http.Error(w, ue.Error(), http.StatusBadRequest)
		return
	}
	http.Error(w, err.Error(), http.StatusBadGateway)
}

func validateLabel(label string) (string, bool) {
	label = strings.TrimSpace(label)
	if len(label) > 128 {
		return "", false
	}
	if label != "" && !config.Valid(label) {
		return "", false
	}
	return label, true
}

func validateStringList(items []string, maxLen int) ([]string, bool) {
	if items == nil {
		return nil, true
	}
	out := make([]string, 0, len(items))
	for _, item := range items {
		item = strings.TrimSpace(item)
		if item == "" || len(item) > maxLen || !config.Valid(item) {
			return nil, false
		}
		out = append(out, item)
	}
	return out, true
}

func agentsNarrowed(prev, next []string) bool {
	if prev == nil {
		return next != nil
	}
	if next == nil {
		return false
	}
	for _, p := range prev {
		found := false
		for _, n := range next {
			if strings.EqualFold(p, n) {
				found = true
				break
			}
		}
		if !found {
			return true
		}
	}
	return false
}

func dirsNarrowed(prev, next []string) bool {
	if len(prev) == 0 {
		return len(next) > 0
	}
	if len(next) == 0 {
		return false
	}
	for _, p := range prev {
		if !slices.Contains(next, p) {
			return true
		}
	}
	return false
}

func (s *server) closeWorkerSessions(ctx context.Context, gr Grant) {
	if s.h != nil {
		for _, info := range s.h.list() {
			if p := s.h.get(info.ID); p != nil && p.owner == gr.ID {
				s.h.remove(info.ID)
			}
		}
	}
	owner := viewer{role: "owner"}
	if gr.Socket != "" {
		if p := s.workerProxyFor(gr.ID, gr.Socket); p != nil {
			var rows []Info
			if workerJSONCtx(ctx, p, "/api/visible-sessions", owner, &rows) {
				for _, row := range rows {
					if sessionID.MatchString(row.ID) {
						workerPostCtx(ctx, p, "/api/sessions/"+row.ID+"/close", owner)
					}
				}
			}
		}
	}
	if s.proxy != nil {
		var rows []Info
		if workerJSONCtx(ctx, s.proxy, "/api/visible-sessions", owner, &rows) {
			for _, row := range rows {
				if row.Worker == gr.ID && sessionID.MatchString(row.ID) {
					workerPostCtx(ctx, s.proxy, "/api/sessions/"+row.ID+"/close", owner)
				}
			}
		}
	}
}

func (s *server) handleAdmin(w http.ResponseWriter, r *http.Request, parts []string) {
	switch len(parts) {
	case 2:
		if r.Method == http.MethodGet {
			s.handleListGrants(w, r)
			return
		}
		if r.Method == http.MethodPost {
			s.handleCreateGrant(w, r)
			return
		}
	case 3:
		if r.Method == http.MethodPatch {
			s.handlePatchGrant(w, r, parts[2])
			return
		}
		if r.Method == http.MethodDelete {
			s.handleDeleteGrant(w, r, parts[2])
			return
		}
	case 4:
		switch parts[3] {
		case "rotate":
			s.handleRotateGrant(w, r, parts[2])
			return
		case "kick":
			s.handleKickGrant(w, r, parts[2])
			return
		case "qr.svg":
			s.handleGrantQRSVG(w, r, parts[2])
			return
		}
	}
	missing(w)
}

func (s *server) handleListGrants(w http.ResponseWriter, r *http.Request) {
	jsonOut(w, s.listGrantViews(r.Context()))
}

func (s *server) handleCreateGrant(w http.ResponseWriter, r *http.Request) {
	if s.grants == nil {
		http.Error(w, "Хранилище доступов недоступно", http.StatusServiceUnavailable)
		return
	}
	var req createGrantReq
	if !decode(w, r, &req) {
		return
	}
	if !ValidWorkerID(req.ID) {
		http.Error(w, "Недопустимый идентификатор воркера", http.StatusBadRequest)
		return
	}
	if _, exists := s.grants.Get(req.ID); exists {
		http.Error(w, "Доступ с таким именем уже существует", http.StatusConflict)
		return
	}
	label, ok := validateLabel(req.Label)
	if !ok {
		http.Error(w, "Некорректная метка", http.StatusBadRequest)
		return
	}
	allowedAgents, ok := validateStringList(req.AllowedAgents, 128)
	if !ok {
		http.Error(w, "Некорректный список агентов", http.StatusBadRequest)
		return
	}
	isolatedAgents, ok := validateStringList(req.IsolatedAgents, 128)
	if !ok {
		http.Error(w, "Некорректный список отдельных агентов", http.StatusBadRequest)
		return
	}
	allowedDirs, ok := validateStringList(req.AllowedDirs, 4096)
	if !ok {
		http.Error(w, "Некорректный список папок", http.StatusBadRequest)
		return
	}
	provAllowedDirs, err := expandWorkerDirs(req.ID, allowedDirs)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	if req.MaxSessions < 0 || req.MemoryMB < 0 || req.CPUPercent < 0 || req.ExpiresAt < 0 {
		http.Error(w, "Некорректные лимиты доступа", http.StatusBadRequest)
		return
	}
	status := req.Status
	if status == "" {
		status = "active"
	}
	if !validGrantStatus(status) {
		http.Error(w, "Недопустимый статус доступа", http.StatusBadRequest)
		return
	}
	allowDesktop := true
	if req.AllowDesktop != nil {
		allowDesktop = *req.AllowDesktop
	}
	allowWeb := true
	if req.AllowWeb != nil {
		allowWeb = *req.AllowWeb
	}

	gr := Grant{
		ID:             req.ID,
		Label:          label,
		Token:          secret(24),
		TokenVersion:   1,
		Status:         status,
		ReadOnly:       req.ReadOnly,
		AllowDesktop:   allowDesktop,
		AllowWeb:       allowWeb,
		AllowShell:     req.AllowShell,
		AllowedAgents:  allowedAgents,
		IsolatedAgents: isolatedAgents,
		AllowedDirs:    allowedDirs,
		MaxSessions:    req.MaxSessions,
		MemoryMB:       req.MemoryMB,
		CPUPercent:     req.CPUPercent,
		Socket:         req.Socket,
		ExpiresAt:      req.ExpiresAt,
	}

	if s.adminClient != nil {
		resp, err := s.adminClient.ensure(r.Context(), adminEnsureReq{
			ID:             gr.ID,
			MemoryMB:       gr.MemoryMB,
			CPUPercent:     gr.CPUPercent,
			AllowedDirs:    provAllowedDirs,
			IsolatedAgents: gr.IsolatedAgents,
		})
		if err != nil {
			writeAdminUpstreamError(w, err)
			return
		}
		if resp.Socket != "" {
			gr.Socket = resp.Socket
		}
		if gr.Status == "paused" || gr.Status == "revoked" {
			if err := s.adminClient.freeze(r.Context(), gr.ID); err != nil {
				writeAdminUpstreamError(w, err)
				return
			}
		}
	}

	if err := s.grants.Upsert(gr); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	saved, _ := s.grants.Get(gr.ID)
	s.notifyEvents()

	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	view := s.makeGrantView(saved, 0, stats)
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusCreated)
	_ = json.NewEncoder(w).Encode(view)
}

func (s *server) handlePatchGrant(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	prev, ok := s.grants.Get(id)
	if !ok {
		missing(w)
		return
	}
	var req patchGrantReq
	if !decode(w, r, &req) {
		return
	}

	next := cloneGrant(prev)
	if req.Label != nil {
		label, ok := validateLabel(*req.Label)
		if !ok {
			http.Error(w, "Некорректная метка", http.StatusBadRequest)
			return
		}
		next.Label = label
	}
	if req.Status != nil {
		if !validGrantStatus(*req.Status) {
			http.Error(w, "Недопустимый статус доступа", http.StatusBadRequest)
			return
		}
		next.Status = *req.Status
	}
	if req.ReadOnly != nil {
		next.ReadOnly = *req.ReadOnly
	}
	if req.AllowDesktop != nil {
		next.AllowDesktop = *req.AllowDesktop
	}
	if req.AllowWeb != nil {
		next.AllowWeb = *req.AllowWeb
	}
	if req.AllowShell != nil {
		next.AllowShell = *req.AllowShell
	}
	if req.AllowedAgents.set {
		agentsList, ok := validateStringList(req.AllowedAgents.value, 128)
		if !ok {
			http.Error(w, "Некорректный список агентов", http.StatusBadRequest)
			return
		}
		next.AllowedAgents = agentsList
	}
	if req.IsolatedAgents.set {
		isolatedList, ok := validateStringList(req.IsolatedAgents.value, 128)
		if !ok {
			http.Error(w, "Некорректный список отдельных агентов", http.StatusBadRequest)
			return
		}
		next.IsolatedAgents = isolatedList
	}
	if req.AllowedDirs.set {
		dirsList, ok := validateStringList(req.AllowedDirs.value, 4096)
		if !ok {
			http.Error(w, "Некорректный список папок", http.StatusBadRequest)
			return
		}
		next.AllowedDirs = dirsList
	}
	if req.MaxSessions != nil {
		if *req.MaxSessions < 0 {
			http.Error(w, "Некорректный лимит сессий", http.StatusBadRequest)
			return
		}
		next.MaxSessions = *req.MaxSessions
	}
	if req.MemoryMB != nil {
		if *req.MemoryMB < 0 {
			http.Error(w, "Некорректный лимит памяти", http.StatusBadRequest)
			return
		}
		next.MemoryMB = *req.MemoryMB
	}
	if req.CPUPercent != nil {
		if *req.CPUPercent < 0 {
			http.Error(w, "Некорректный лимит CPU", http.StatusBadRequest)
			return
		}
		next.CPUPercent = *req.CPUPercent
	}
	if req.ExpiresAt != nil {
		if *req.ExpiresAt < 0 {
			http.Error(w, "Некорректный срок действия", http.StatusBadRequest)
			return
		}
		next.ExpiresAt = *req.ExpiresAt
	}
	if req.Socket != nil {
		next.Socket = *req.Socket
	}

	limitsOrDirsChanged := next.MemoryMB != prev.MemoryMB || next.CPUPercent != prev.CPUPercent || !slices.Equal(next.AllowedDirs, prev.AllowedDirs) || !slices.Equal(next.IsolatedAgents, prev.IsolatedAgents)
	statusChanged := next.Status != prev.Status

	provNextDirs, err := expandWorkerDirs(id, next.AllowedDirs)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}

	if s.adminClient != nil {
		if limitsOrDirsChanged {
			provPrevDirs, err := expandWorkerDirs(id, prev.AllowedDirs)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			if err := s.adminClient.update(r.Context(), adminUpdateReq{
				ID:             id,
				MemoryMB:       next.MemoryMB,
				CPUPercent:     next.CPUPercent,
				AllowedDirs:    provNextDirs,
				PreviousDirs:   provPrevDirs,
				IsolatedAgents: next.IsolatedAgents,
			}); err != nil {
				writeAdminUpstreamError(w, err)
				return
			}
		}
		if statusChanged {
			if next.Status == "paused" || next.Status == "revoked" {
				if err := s.adminClient.freeze(r.Context(), id); err != nil {
					writeAdminUpstreamError(w, err)
					return
				}
			} else if next.Status == "active" && (prev.Status == "paused" || prev.Status == "revoked") {
				if err := s.adminClient.unfreeze(r.Context(), id); err != nil {
					writeAdminUpstreamError(w, err)
					return
				}
			}
		}
	}

	if err := s.grants.Upsert(next); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if next.Socket != prev.Socket {
		s.dropWorkerProxy(id)
	}
	narrowed := !next.Active(time.Now()) ||
		(prev.AllowDesktop && !next.AllowDesktop) ||
		(prev.AllowWeb && !next.AllowWeb) ||
		(!prev.ReadOnly && next.ReadOnly) ||
		(prev.AllowShell && !next.AllowShell) ||
		next.Socket != prev.Socket ||
		agentsNarrowed(prev.AllowedAgents, next.AllowedAgents) ||
		dirsNarrowed(prev.AllowedDirs, next.AllowedDirs) ||
		(next.MaxSessions > 0 && (prev.MaxSessions == 0 || next.MaxSessions < prev.MaxSessions))
	if narrowed {
		s.grants.Retire(id)
	}
	s.notifyEvents()

	saved, _ := s.grants.Get(id)
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleRotateGrant(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	gr, ok := s.grants.Get(id)
	if !ok {
		missing(w)
		return
	}
	gr.Token = secret(24)
	gr.TokenVersion++
	if err := s.grants.Upsert(gr); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	s.grants.Retire(id)
	s.notifyEvents()

	saved, _ := s.grants.Get(id)
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleKickGrant(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	gr, ok := s.grants.Get(id)
	if !ok {
		missing(w)
		return
	}
	s.closeWorkerSessions(r.Context(), gr)
	s.grants.Retire(id)
	if s.adminClient != nil {
		if err := s.adminClient.kick(r.Context(), id); err != nil {
			writeAdminUpstreamError(w, err)
			return
		}
	}
	s.notifyEvents()
	w.WriteHeader(http.StatusNoContent)
}

func (s *server) handleGrantQRSVG(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	gr, ok := s.grants.Get(id)
	if !ok {
		missing(w)
		return
	}
	qr, err := qrcode.New(s.grantWebURL(gr.Token), qrcode.Medium)
	if err != nil {
		http.Error(w, "Не удалось сформировать QR", http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "image/svg+xml")
	w.WriteHeader(http.StatusOK)
	_, _ = io.WriteString(w, renderQRSVG(qr.Bitmap()))
}

func (s *server) handleDeleteGrant(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	gr, ok := s.grants.Get(id)
	if !ok {
		missing(w)
		return
	}
	purge := r.URL.Query().Get("purge") == "1" || strings.EqualFold(r.URL.Query().Get("purge"), "true")
	s.closeWorkerSessions(r.Context(), gr)
	s.grants.Retire(id)
	if s.adminClient != nil {
		provPrevDirs, err := expandWorkerDirs(id, gr.AllowedDirs)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		if err := s.adminClient.delete(r.Context(), adminDeleteReq{
			ID:           id,
			PurgeFiles:   purge,
			PreviousDirs: provPrevDirs,
		}); err != nil {
			writeAdminUpstreamError(w, err)
			return
		}
	}
	if _, _, err := s.grants.Delete(id); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	s.dropWorkerProxy(id)
	s.notifyEvents()
	w.WriteHeader(http.StatusNoContent)
}

func renderQRSVG(bitmap [][]bool) string {
	n := len(bitmap)
	var b strings.Builder
	fmt.Fprintf(&b, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" shape-rendering="crispEdges"><rect width="%d" height="%d" fill="#fff"/><path fill="#000" d="`, n, n, n, n)
	for y, row := range bitmap {
		for x := 0; x < len(row); {
			if !row[x] {
				x++
				continue
			}
			run := 1
			for x+run < len(row) && row[x+run] {
				run++
			}
			fmt.Fprintf(&b, "M%d %dh%dv1h-%dz", x, y, run, run)
			x += run
		}
	}
	b.WriteString(`"/></svg>`)
	return b.String()
}
