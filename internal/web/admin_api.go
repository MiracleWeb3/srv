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
	"strconv"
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
	Role            string            `json:"role"`
	InviteCode      string            `json:"invite_code,omitempty"`
	InviteURL       string            `json:"invite_url,omitempty"`
	InviteExpiresAt int64             `json:"invite_expires_at,omitempty"`
	DeepLink        string            `json:"deep_link,omitempty"`
	DownloadURL     string            `json:"download_url"`
	Devices         []GrantDeviceView `json:"devices"`
	WebURL          string            `json:"web_url"`
	JoinCmd         string            `json:"join_cmd"`
	InstallCmd      string            `json:"install_cmd,omitempty"`
	InstallWinCmd   string            `json:"install_win_cmd,omitempty"`
	Sessions        int               `json:"sessions"`
	Stats           *adminWorkerStats `json:"stats,omitempty"`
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
	FullAccess     bool     `json:"full_access,omitempty"`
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
	FullAccess     *bool               `json:"full_access,omitempty"`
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
	if len(parts) < 2 || parts[0] != "admin" {
		return false
	}
	if parts[1] == "access-requests" {
		if len(parts) == 2 {
			return r.Method == http.MethodGet
		}
		if len(parts) == 4 && parts[3] == "decide" && r.Method == http.MethodPost {
			return true
		}
		return false
	}
	if parts[1] == "protected-paths" {
		return len(parts) == 2 && r.Method == http.MethodPut
	}
	if parts[1] != "grants" {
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
		case "rotate", "kick", "invite":
			return r.Method == http.MethodPost
		case "qr.svg":
			return r.Method == http.MethodGet
		case "paths":
			return r.Method == http.MethodDelete || r.Method == http.MethodPost
		}
	case 5:
		return ValidWorkerID(parts[2]) && parts[3] == "devices" && ValidDeviceID(parts[4]) && r.Method == http.MethodDelete
	}
	return false
}

const defaultDownloadReleasesURL = "https://github.com/MiracleWeb3/srv/releases/latest"

func (s *server) grantWebURL(token string) string {
	return "https://" + s.cfg.Domain + "/?key=" + url.QueryEscape(token)
}

func (s *server) grantInviteURL(code string) string {
	return "https://" + s.cfg.Domain + "/join/" + url.PathEscape(code)
}

func (s *server) grantDeepLink(code string) string {
	return "srv://join?host=" + url.QueryEscape(s.cfg.Domain) + "&code=" + url.QueryEscape(code)
}

func (s *server) makeGrantView(gr Grant, sessions int, stats map[string]adminWorkerStats) GrantView {
	webURL := s.grantWebURL(gr.Token)
	redacted := cloneGrant(gr)
	redacted.Devices = nil // never serialize raw token hashes via embedded Grant
	v := GrantView{
		Grant:       redacted,
		Role:        gr.RoleName(),
		DownloadURL: defaultDownloadReleasesURL,
		Devices:     gr.DeviceViews(),
		WebURL:      webURL,
		JoinCmd:     "srv join '" + webURL + "'",
		Sessions:    sessions,
	}
	if gr.PendingInvite.Valid(time.Now()) {
		v.InviteCode = gr.PendingInvite.Code
		v.InviteURL = s.grantInviteURL(gr.PendingInvite.Code)
		v.InviteExpiresAt = gr.PendingInvite.ExpiresAt
		v.DeepLink = s.grantDeepLink(gr.PendingInvite.Code)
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
	if gr.FullAccess {
		target := s.ownerProxy
		if target == nil {
			target = s.proxy
		}
		if target != nil {
			for _, sid := range s.grantSessionIDs(gr.ID) {
				if sessionID.MatchString(sid) {
					workerPostCtx(ctx, target, "/api/sessions/"+sid+"/close", owner)
				}
				s.deleteGrantSession(sid)
			}
		}
		return
	}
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
	if len(parts) >= 2 && (parts[1] == "access-requests" || parts[1] == "protected-paths") {
		s.handleAdminAccessRequests(w, r, parts)
		return
	}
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
		case "invite":
			s.handleIssueInvite(w, r, parts[2])
			return
		case "qr.svg":
			s.handleGrantQRSVG(w, r, parts[2])
			return
		case "paths":
			if r.Method == http.MethodDelete {
				s.handleRevokeGrantPath(w, r, parts[2])
				return
			}
			if r.Method == http.MethodPost {
				s.handleSetGrantPath(w, r, parts[2])
				return
			}
		}
	case 5:
		if parts[3] == "devices" && r.Method == http.MethodDelete {
			s.handleRevokeGrantDevice(w, r, parts[2], parts[4])
			return
		}
	}
	missing(w)
}

func (s *server) handleListGrants(w http.ResponseWriter, r *http.Request) {
	jsonOut(w, s.listGrantViews(r.Context()))
}

func normalizeFullAccessGrant(gr *Grant) {
	if !gr.FullAccess {
		return
	}
	gr.ReadOnly = false
	gr.AllowShell = true
	gr.AllowedAgents = nil
	gr.IsolatedAgents = nil
	gr.AllowedDirs = nil
	gr.MaxSessions = 0
	gr.MemoryMB = 0
	gr.CPUPercent = 0
	gr.Socket = ""
}

func (s *server) handleCreateGrant(w http.ResponseWriter, r *http.Request) {
	if s.grants == nil {
		http.Error(w, "Grant store unavailable", http.StatusServiceUnavailable)
		return
	}
	var req createGrantReq
	if !decode(w, r, &req) {
		return
	}
	if !ValidWorkerID(req.ID) {
		http.Error(w, "Invalid worker ID", http.StatusBadRequest)
		return
	}
	if _, exists := s.grants.Get(req.ID); exists {
		http.Error(w, "Grant with this ID already exists", http.StatusConflict)
		return
	}
	label, ok := validateLabel(req.Label)
	if !ok {
		http.Error(w, "Invalid label", http.StatusBadRequest)
		return
	}
	allowedAgents, ok := validateStringList(req.AllowedAgents, 128)
	if !ok {
		http.Error(w, "Invalid agent list", http.StatusBadRequest)
		return
	}
	isolatedAgents, ok := validateStringList(req.IsolatedAgents, 128)
	if !ok {
		http.Error(w, "Invalid isolated agent list", http.StatusBadRequest)
		return
	}
	allowedDirs, ok := validateStringList(req.AllowedDirs, 4096)
	if !ok {
		http.Error(w, "Invalid directory list", http.StatusBadRequest)
		return
	}
	provAllowedDirs, err := expandWorkerDirs(req.ID, allowedDirs)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	if req.MaxSessions < 0 || req.MemoryMB < 0 || req.CPUPercent < 0 || req.ExpiresAt < 0 {
		http.Error(w, "Invalid access limits", http.StatusBadRequest)
		return
	}
	status := req.Status
	if status == "" {
		status = "active"
	}
	if !validGrantStatus(status) {
		http.Error(w, "Invalid grant status", http.StatusBadRequest)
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
		FullAccess:     req.FullAccess,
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
	normalizeFullAccessGrant(&gr)

	if s.adminClient != nil && !gr.FullAccess {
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
	saved, err := s.grants.IssueInvite(gr.ID, defaultInviteTTL)
	if err != nil {
		saved, _ = s.grants.Get(gr.ID)
	}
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
			http.Error(w, "Invalid label", http.StatusBadRequest)
			return
		}
		next.Label = label
	}
	if req.Status != nil {
		if !validGrantStatus(*req.Status) {
			http.Error(w, "Invalid grant status", http.StatusBadRequest)
			return
		}
		next.Status = *req.Status
	}
	if req.FullAccess != nil {
		next.FullAccess = *req.FullAccess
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
			http.Error(w, "Invalid agent list", http.StatusBadRequest)
			return
		}
		next.AllowedAgents = agentsList
	}
	if req.IsolatedAgents.set {
		isolatedList, ok := validateStringList(req.IsolatedAgents.value, 128)
		if !ok {
			http.Error(w, "Invalid isolated agent list", http.StatusBadRequest)
			return
		}
		next.IsolatedAgents = isolatedList
	}
	if req.AllowedDirs.set {
		dirsList, ok := validateStringList(req.AllowedDirs.value, 4096)
		if !ok {
			http.Error(w, "Invalid directory list", http.StatusBadRequest)
			return
		}
		next.AllowedDirs = dirsList
	}
	if req.MaxSessions != nil {
		if *req.MaxSessions < 0 {
			http.Error(w, "Invalid session limit", http.StatusBadRequest)
			return
		}
		next.MaxSessions = *req.MaxSessions
	}
	if req.MemoryMB != nil {
		if *req.MemoryMB < 0 {
			http.Error(w, "Invalid memory limit", http.StatusBadRequest)
			return
		}
		next.MemoryMB = *req.MemoryMB
	}
	if req.CPUPercent != nil {
		if *req.CPUPercent < 0 {
			http.Error(w, "Invalid CPU limit", http.StatusBadRequest)
			return
		}
		next.CPUPercent = *req.CPUPercent
	}
	if req.ExpiresAt != nil {
		if *req.ExpiresAt < 0 {
			http.Error(w, "Invalid expiration time", http.StatusBadRequest)
			return
		}
		next.ExpiresAt = *req.ExpiresAt
	}
	if req.Socket != nil {
		next.Socket = *req.Socket
	}

	normalizeFullAccessGrant(&next)

	limitsOrDirsChanged := next.MemoryMB != prev.MemoryMB || next.CPUPercent != prev.CPUPercent || !slices.Equal(next.AllowedDirs, prev.AllowedDirs) || !slices.Equal(next.IsolatedAgents, prev.IsolatedAgents)
	statusChanged := next.Status != prev.Status

	provNextDirs, err := expandWorkerDirs(id, next.AllowedDirs)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}

	if !prev.FullAccess && next.FullAccess {
		s.closeWorkerSessions(r.Context(), prev)
		if s.adminClient != nil && prev.Socket != "" {
			provPrevDirs, err := expandWorkerDirs(id, prev.AllowedDirs)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			if err := s.adminClient.delete(r.Context(), adminDeleteReq{
				ID:           id,
				PurgeFiles:   false,
				PreviousDirs: provPrevDirs,
			}); err != nil {
				writeAdminUpstreamError(w, err)
				return
			}
		}
	} else if prev.FullAccess && !next.FullAccess {
		if s.adminClient != nil {
			resp, err := s.adminClient.ensure(r.Context(), adminEnsureReq{
				ID:             id,
				MemoryMB:       next.MemoryMB,
				CPUPercent:     next.CPUPercent,
				AllowedDirs:    provNextDirs,
				IsolatedAgents: next.IsolatedAgents,
			})
			if err != nil {
				writeAdminUpstreamError(w, err)
				return
			}
			if resp.Socket != "" {
				next.Socket = resp.Socket
			}
			if next.Status == "paused" || next.Status == "revoked" {
				if err := s.adminClient.freeze(r.Context(), id); err != nil {
					writeAdminUpstreamError(w, err)
					return
				}
			}
		}
	} else if s.adminClient != nil && !next.FullAccess {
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
	if next.Socket != prev.Socket || prev.FullAccess != next.FullAccess {
		s.dropWorkerProxy(id)
	}
	narrowed := !next.Active(time.Now()) ||
		prev.FullAccess != next.FullAccess ||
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
	gr.Devices = nil
	if err := s.grants.Upsert(gr); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	saved, err := s.grants.IssueInvite(id, defaultInviteTTL)
	if err != nil {
		saved, _ = s.grants.Get(id)
	}
	s.grants.Retire(id)
	s.notifyEvents()

	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleIssueInvite(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	ttl := defaultInviteTTL
	if r.ContentLength > 0 {
		var req struct {
			TTLSec int64 `json:"ttl_sec,omitempty"`
		}
		if !decode(w, r, &req) {
			return
		}
		if req.TTLSec > 0 {
			if req.TTLSec < 60 {
				req.TTLSec = 60
			}
			if req.TTLSec > 30*86400 {
				req.TTLSec = 30 * 86400
			}
			ttl = time.Duration(req.TTLSec) * time.Second
		}
	}
	saved, err := s.grants.IssueInvite(id, ttl)
	if errors.Is(err, os.ErrNotExist) {
		missing(w)
		return
	}
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	s.notifyEvents()
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleRevokeGrantDevice(w http.ResponseWriter, r *http.Request, id, deviceID string) {
	if s.grants == nil {
		missing(w)
		return
	}
	saved, ok, err := s.grants.RevokeDevice(id, deviceID)
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if !ok {
		missing(w)
		return
	}
	s.notifyEvents()
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleSetGrantPath(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	var req struct {
		Path   string `json:"path"`
		Mode   string `json:"mode"` // "read_only" | "full"
		TTLSec int64  `json:"ttl_sec,omitempty"`
	}
	if !decode(w, r, &req) {
		return
	}
	if req.Path == "" || (req.Mode != "read_only" && req.Mode != "full") {
		http.Error(w, "invalid path or mode", http.StatusBadRequest)
		return
	}
	var exp int64
	if req.TTLSec > 0 {
		exp = time.Now().Unix() + req.TTLSec
	}
	saved, err := s.grants.SetPathGrant(id, PathGrant{
		Path:      normalizeProtectedPath(req.Path),
		Mode:      req.Mode,
		GrantedAt: time.Now().Unix(),
		ExpiresAt: exp,
	})
	if err != nil {
		missing(w)
		return
	}
	s.notifyEvents()
	var stats map[string]adminWorkerStats
	if s.adminClient != nil {
		stats, _ = s.adminClient.stats(r.Context())
	}
	counts := s.workerSessionCounts(r.Context())
	jsonOut(w, s.makeGrantView(saved, counts[id], stats))
}

func (s *server) handleRevokeGrantPath(w http.ResponseWriter, r *http.Request, id string) {
	if s.grants == nil {
		missing(w)
		return
	}
	target := strings.TrimSpace(r.URL.Query().Get("path"))
	if target == "" {
		http.Error(w, "missing path query param", http.StatusBadRequest)
		return
	}
	saved, ok, err := s.grants.RevokePathGrant(id, target)
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if !ok {
		missing(w)
		return
	}
	s.notifyEvents()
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
	if s.adminClient != nil && !gr.FullAccess {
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
	qrTarget := s.grantWebURL(gr.Token)
	if gr.PendingInvite.Valid(time.Now()) {
		qrTarget = s.grantInviteURL(gr.PendingInvite.Code)
	}
	qr, err := qrcode.New(qrTarget, qrcode.Medium)
	if err != nil {
		http.Error(w, "Failed to generate QR code", http.StatusInternalServerError)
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
	if s.adminClient != nil && (!gr.FullAccess || gr.Socket != "") {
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

func (s *server) checkAuthRateLimit(ip string, now time.Time) (int, bool) {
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
		return 0, true
	}
	if a.count >= 10 {
		return max(1, int(time.Until(a.until).Seconds())+1), false
	}
	return 0, true
}

func (s *server) recordAuthFailure(ip string, now time.Time) {
	s.mu.Lock()
	defer s.mu.Unlock()
	a := s.failures[ip]
	if !now.Before(a.until) {
		a = attempt{}
	}
	a.count++
	a.until = now.Add(15 * time.Minute)
	s.failures[ip] = a
}

func (s *server) clearAuthFailure(ip string) {
	s.mu.Lock()
	delete(s.failures, ip)
	s.mu.Unlock()
}

func (s *server) handleLookupInvite(w http.ResponseWriter, r *http.Request, rawCode string) {
	if s.grants == nil {
		missing(w)
		return
	}
	now := time.Now()
	ip := clientIP(r)
	if retryAfter, ok := s.checkAuthRateLimit(ip, now); !ok {
		w.Header().Set("Retry-After", strconv.Itoa(retryAfter))
		http.Error(w, "Too many attempts. Try again later.", http.StatusTooManyRequests)
		return
	}
	gr, ok := s.grants.LookupInvite(rawCode, now)
	if !ok {
		s.recordAuthFailure(ip, now)
		http.Error(w, errInviteNotFound.Error(), http.StatusNotFound)
		return
	}
	s.clearAuthFailure(ip)
	code := ""
	var exp int64
	if gr.PendingInvite != nil {
		code = gr.PendingInvite.Code
		exp = gr.PendingInvite.ExpiresAt
	}
	jsonOut(w, map[string]any{
		"valid":         gr.Active(now),
		"status":        gr.Status,
		"host":          s.cfg.Domain,
		"id":            gr.ID,
		"label":         gr.Label,
		"role":          gr.RoleName(),
		"full_access":   gr.FullAccess,
		"read_only":     gr.ReadOnly,
		"allow_web":     gr.AllowWeb,
		"allow_desktop": gr.AllowDesktop,
		"code":          code,
		"expires_at":    exp,
		"deep_link":     s.grantDeepLink(code),
		"download_url":  defaultDownloadReleasesURL,
	})
}

func (s *server) handleClaimInvite(w http.ResponseWriter, r *http.Request) {
	if s.grants == nil {
		missing(w)
		return
	}
	now := time.Now()
	ip := clientIP(r)
	if retryAfter, ok := s.checkAuthRateLimit(ip, now); !ok {
		w.Header().Set("Retry-After", strconv.Itoa(retryAfter))
		http.Error(w, "Too many attempts. Try again later.", http.StatusTooManyRequests)
		return
	}
	var req struct {
		Code       string `json:"code"`
		Channel    string `json:"channel"`
		DeviceName string `json:"device_name,omitempty"`
	}
	if !decode(w, r, &req) {
		return
	}
	channel := strings.ToLower(strings.TrimSpace(req.Channel))
	if channel == "" {
		channel = "web"
	}
	if channel == "web" && !sameOrigin(r) {
		http.Error(w, "Invalid origin", http.StatusForbidden)
		return
	}
	if channel == "desktop" && r.Header.Get("Origin") != "" && !sameOrigin(r) {
		http.Error(w, "Invalid origin", http.StatusForbidden)
		return
	}
	gr, dev, rawToken, err := s.grants.ClaimInvite(req.Code, channel, req.DeviceName, now)
	if err != nil {
		if errors.Is(err, errInviteNotFound) {
			s.recordAuthFailure(ip, now)
			http.Error(w, err.Error(), http.StatusNotFound)
			return
		}
		if errors.Is(err, errInviteInactive) || errors.Is(err, errChannelBlocked) {
			http.Error(w, err.Error(), http.StatusForbidden)
			return
		}
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	s.clearAuthFailure(ip)
	s.notifyEvents()

	if channel == "web" {
		expiry := now.Add(365 * 24 * time.Hour)
		payload := "device:" + strconv.FormatInt(expiry.Unix(), 10) + ":" + gr.ID + ":" + strconv.Itoa(gr.TokenVersion) + ":" + dev.ID
		s.writeAuthCookie(w, payload, "team", expiry)
		jsonOut(w, map[string]any{
			"ok":        true,
			"redirect":  s.prefix("team"),
			"device_id": dev.ID,
			"grant_id":  gr.ID,
			"label":     gr.Label,
			"role":      gr.RoleName(),
		})
		return
	}

	jsonOut(w, map[string]any{
		"ok":        true,
		"host":      s.cfg.Domain,
		"url":       "https://" + s.cfg.Domain,
		"token":     rawToken,
		"device_id": dev.ID,
		"grant_id":  gr.ID,
		"label":     gr.Label,
		"role":      gr.RoleName(),
	})
}
