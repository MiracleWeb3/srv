//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/config"
)

// PathGrant records an explicit Super Root approval granting a user read-only or full access
// to a specific protected Super Root directory.
type PathGrant struct {
	Path      string `json:"path"`
	Mode      string `json:"mode"` // "read_only" | "full"
	GrantedAt int64  `json:"granted_at"`
	ExpiresAt int64  `json:"expires_at,omitempty"`
}

func (pg PathGrant) Active(now time.Time) bool {
	if pg.Path == "" || (pg.Mode != "read_only" && pg.Mode != "full") {
		return false
	}
	return pg.ExpiresAt == 0 || now.Unix() < pg.ExpiresAt
}

// AccessRequest represents a live Super Root approval prompt created when a non-superroot
// user attempts to open a session, browse/edit files, or run commands targeting a protected Super Root folder.
type AccessRequest struct {
	ID            string `json:"id"`
	GrantID       string `json:"grant_id"`
	GrantLabel    string `json:"grant_label,omitempty"`
	Path          string `json:"path"`
	ProtectedRoot string `json:"protected_root"`
	Action        string `json:"action"` // "create_session" | "browse_dir" | "read_file" | "write_file" | "exec" | "cross_session"
	Detail        string `json:"detail,omitempty"`
	RequestedMode string `json:"requested_mode"` // "read_only" | "full"
	Status        string `json:"status"`         // "pending" | "approved_read" | "approved_full" | "denied"
	CreatedAt     int64  `json:"created_at"`
	ResolvedAt    int64  `json:"resolved_at,omitempty"`
}

type accessRequestsDisk struct {
	Version        int             `json:"version"`
	ProtectedPaths []string        `json:"protected_paths"`
	Requests       []AccessRequest `json:"requests"`
}

func defaultSuperrootProtectedPaths() []string {
	home := "/root"
	if h, err := os.UserHomeDir(); err == nil && h != "" && os.Geteuid() == 0 {
		home = h
	}
	return []string{
		filepath.Join(home, "srv"),
		filepath.Join(home, ".ssh"),
		filepath.Join(home, ".config"),
		filepath.Join(home, ".gemini"),
		"/etc/srv",
	}
}

func normalizeProtectedPath(raw string) string {
	p := strings.TrimSpace(raw)
	if p == "" {
		return ""
	}
	if p == "~" {
		p = "/root"
	} else if strings.HasPrefix(p, "~/") {
		p = filepath.Join("/root", p[2:])
	}
	if !filepath.IsAbs(p) {
		p = filepath.Join("/root", p)
	}
	p = filepath.Clean(p)
	// Resolve symlinks on existing prefix so a symlink like /tmp/link -> /root/srv cannot bypass protection.
	if resolved, err := evalSymlinksAllowMissing(p); err == nil && resolved != "" {
		p = filepath.Clean(resolved)
	}
	return p
}

func evalSymlinksAllowMissing(p string) (string, error) {
	p = filepath.Clean(p)
	if resolved, err := filepath.EvalSymlinks(p); err == nil {
		return resolved, nil
	}
	var tail []string
	cur := p
	for {
		parent := filepath.Dir(cur)
		if parent == cur {
			break
		}
		tail = append(tail, filepath.Base(cur))
		cur = parent
		if resolved, err := filepath.EvalSymlinks(cur); err == nil {
			for i := len(tail) - 1; i >= 0; i-- {
				resolved = filepath.Join(resolved, tail[i])
			}
			return resolved, nil
		}
	}
	return p, nil
}

func pathWithinRoot(target, root string) bool {
	if target == "" || root == "" {
		return false
	}
	if target == root {
		return true
	}
	if root == "/" {
		return strings.HasPrefix(target, "/")
	}
	return strings.HasPrefix(target, root+"/")
}

// PathGuardStore persists Super Root protected directories and live approval requests in `access_requests.json`.
type PathGuardStore struct {
	mu             sync.RWMutex
	path           string
	protectedPaths []string
	requests       []AccessRequest
}

func newPathGuardStore(filePath string) *PathGuardStore {
	st := &PathGuardStore{
		path:           filePath,
		protectedPaths: defaultSuperrootProtectedPaths(),
		requests:       []AccessRequest{},
	}
	st.loadLocked()
	return st
}

func (p *PathGuardStore) loadLocked() {
	if p.path == "" {
		return
	}
	raw, err := os.ReadFile(p.path)
	if err != nil {
		return
	}
	var disk accessRequestsDisk
	if json.Unmarshal(raw, &disk) != nil {
		return
	}
	if disk.ProtectedPaths != nil {
		cleaned := make([]string, 0, len(disk.ProtectedPaths))
		for _, d := range disk.ProtectedPaths {
			if n := normalizeProtectedPath(d); n != "" && !slices.Contains(cleaned, n) {
				cleaned = append(cleaned, n)
			}
		}
		p.protectedPaths = cleaned
	}
	if disk.Requests != nil {
		p.requests = disk.Requests
	}
}

func (p *PathGuardStore) saveLocked() {
	if p.path == "" {
		return
	}
	if len(p.requests) > 200 {
		// Keep all pending requests plus most recent resolved items.
		var pending, resolved []AccessRequest
		for _, r := range p.requests {
			if r.Status == "pending" {
				pending = append(pending, r)
			} else {
				resolved = append(resolved, r)
			}
		}
		if len(resolved) > 100 {
			resolved = resolved[len(resolved)-100:]
		}
		p.requests = append(pending, resolved...)
	}
	disk := accessRequestsDisk{
		Version:        1,
		ProtectedPaths: p.protectedPaths,
		Requests:       p.requests,
	}
	b, err := json.MarshalIndent(disk, "", "  ")
	if err != nil {
		return
	}
	if err := os.MkdirAll(filepath.Dir(p.path), 0o700); err == nil {
		if config.Atomic(p.path, append(b, '\n')) == nil {
			_ = os.Chmod(p.path, 0o600)
		}
	}
}

func (p *PathGuardStore) ProtectedPaths() []string {
	p.mu.RLock()
	defer p.mu.RUnlock()
	return slices.Clone(p.protectedPaths)
}

func (p *PathGuardStore) SetProtectedPaths(paths []string) []string {
	cleaned := make([]string, 0, len(paths))
	for _, raw := range paths {
		if n := normalizeProtectedPath(raw); n != "" && n != "/" && !slices.Contains(cleaned, n) {
			cleaned = append(cleaned, n)
		}
	}
	sort.Strings(cleaned)
	p.mu.Lock()
	p.protectedPaths = cleaned
	p.saveLocked()
	p.mu.Unlock()
	return slices.Clone(cleaned)
}

func (p *PathGuardStore) MatchProtected(rawPath string) (canonicalPath, protectedRoot string, matched bool) {
	if strings.TrimSpace(rawPath) == "" {
		return "", "", false
	}
	canon := normalizeProtectedPath(rawPath)
	p.mu.RLock()
	defer p.mu.RUnlock()
	best := ""
	for _, root := range p.protectedPaths {
		if pathWithinRoot(canon, root) && len(root) > len(best) {
			best = root
		}
	}
	if best == "" {
		return canon, "", false
	}
	return canon, best, true
}

// MatchProtectedInText scans a shell command, argv list, or cross-session prompt for references
// to any Super Root protected path (including `~/srv` shorthand for `/root/srv`).
func (p *PathGuardStore) MatchProtectedInText(text string) (matchedPath, protectedRoot string, matched bool) {
	if strings.TrimSpace(text) == "" {
		return "", "", false
	}
	p.mu.RLock()
	roots := slices.Clone(p.protectedPaths)
	p.mu.RUnlock()
	for _, root := range roots {
		if strings.Contains(text, root) {
			return root, root, true
		}
		if strings.HasPrefix(root, "/root/") {
			tilde := "~/" + strings.TrimPrefix(root, "/root/")
			if strings.Contains(text, tilde) {
				return root, root, true
			}
		}
	}
	return "", "", false
}

// CreateOrReusePending records a pending Super Root access request (deduplicating identical pending requests).
func (p *PathGuardStore) CreateOrReusePending(grantID, grantLabel, targetPath, protectedRoot, action, detail, requestedMode string) AccessRequest {
	if requestedMode != "read_only" && requestedMode != "full" {
		requestedMode = "full"
	}
	now := time.Now().Unix()
	p.mu.Lock()
	defer p.mu.Unlock()
	for i := range p.requests {
		r := &p.requests[i]
		if r.Status == "pending" && r.GrantID == grantID && r.ProtectedRoot == protectedRoot {
			// Escalate requested_mode if user previously requested read_only and now asks for full.
			if requestedMode == "full" {
				r.RequestedMode = "full"
			}
			if targetPath != "" {
				r.Path = targetPath
			}
			if action != "" {
				r.Action = action
			}
			if detail != "" {
				r.Detail = detail
			}
			r.CreatedAt = now
			p.saveLocked()
			return *r
		}
	}
	req := AccessRequest{
		ID:            "req_" + secret(8),
		GrantID:       grantID,
		GrantLabel:    grantLabel,
		Path:          targetPath,
		ProtectedRoot: protectedRoot,
		Action:        action,
		Detail:        detail,
		RequestedMode: requestedMode,
		Status:        "pending",
		CreatedAt:     now,
	}
	p.requests = append(p.requests, req)
	p.saveLocked()
	return req
}

func (p *PathGuardStore) ListAll() []AccessRequest {
	p.mu.RLock()
	defer p.mu.RUnlock()
	out := slices.Clone(p.requests)
	sort.Slice(out, func(i, j int) bool {
		pi := out[i].Status == "pending"
		pj := out[j].Status == "pending"
		if pi != pj {
			return pi
		}
		return out[i].CreatedAt > out[j].CreatedAt
	})
	return out
}

func (p *PathGuardStore) ListForGrant(grantID string) []AccessRequest {
	p.mu.RLock()
	defer p.mu.RUnlock()
	out := make([]AccessRequest, 0, 8)
	for _, r := range p.requests {
		if r.GrantID == grantID {
			out = append(out, r)
		}
	}
	sort.Slice(out, func(i, j int) bool {
		return out[i].CreatedAt > out[j].CreatedAt
	})
	return out
}

func (p *PathGuardStore) Get(id string) (AccessRequest, bool) {
	p.mu.RLock()
	defer p.mu.RUnlock()
	for _, r := range p.requests {
		if r.ID == id {
			return r, true
		}
	}
	return AccessRequest{}, false
}

func (p *PathGuardStore) Decide(id, decision string) (AccessRequest, bool) {
	status := "denied"
	switch decision {
	case "read_only", "view", "approved_read":
		status = "approved_read"
	case "full", "allow", "approved_full":
		status = "approved_full"
	case "deny", "denied":
		status = "denied"
	default:
		return AccessRequest{}, false
	}
	now := time.Now().Unix()
	p.mu.Lock()
	defer p.mu.Unlock()
	for i := range p.requests {
		if p.requests[i].ID == id {
			p.requests[i].Status = status
			p.requests[i].ResolvedAt = now
			// Also resolve any other duplicate pending requests for the same (grant, protected_root).
			gid := p.requests[i].GrantID
			root := p.requests[i].ProtectedRoot
			for j := range p.requests {
				if j != i && p.requests[j].Status == "pending" && p.requests[j].GrantID == gid && p.requests[j].ProtectedRoot == root {
					p.requests[j].Status = status
					p.requests[j].ResolvedAt = now
				}
			}
			p.saveLocked()
			return p.requests[i], true
		}
	}
	return AccessRequest{}, false
}

func (s *server) pathGuard() *PathGuardStore {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.pathGuardStore == nil {
		p := ""
		if s.grants != nil && s.grants.path != "" {
			p = filepath.Join(filepath.Dir(s.grants.path), "access_requests.json")
		}
		s.pathGuardStore = newPathGuardStore(p)
	}
	return s.pathGuardStore
}

// grantPathAccessMode returns the effective Super Root path approval ("full", "read_only", or "")
// for a grant on a canonical target path.
func (g Grant) PathAccessMode(targetPath string, now time.Time) string {
	canon := normalizeProtectedPath(targetPath)
	bestMode := ""
	for _, pg := range g.PathGrants {
		if !pg.Active(now) {
			continue
		}
		if pathWithinRoot(canon, normalizeProtectedPath(pg.Path)) {
			if pg.Mode == "full" {
				return "full"
			}
			if pg.Mode == "read_only" && bestMode == "" {
				bestMode = "read_only"
			}
		}
	}
	return bestMode
}

func writeSuperrootApprovalRequired(w http.ResponseWriter, req AccessRequest) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusForbidden)
	_ = json.NewEncoder(w).Encode(map[string]any{
		"code":           "superroot_approval_required",
		"request_id":     req.ID,
		"path":           req.Path,
		"protected_root": req.ProtectedRoot,
		"action":         req.Action,
		"detail":         req.Detail,
		"requested_mode": req.RequestedMode,
		"status":         req.Status,
		"message":        "This folder belongs to Super Root (" + req.ProtectedRoot + "). An approval request has been sent.",
	})
}

// enforceSuperrootPathGuard intercepts requests from non-superroot grants (including Full Server grants)
// targeting any protected Super Root directory without an active PathGrant.
// Returns true if the request was blocked (response already written) and must not proceed.
func (s *server) enforceSuperrootPathGuard(w http.ResponseWriter, r *http.Request, route string, parts []string, v viewer) bool {
	if v.isRootAdmin() || !v.isGrant() || s.grants == nil {
		return false
	}
	gr, ok := s.grants.Get(v.grantID)
	if !ok {
		return false
	}
	pg := s.pathGuard()
	now := time.Now()

	checkPath := func(rawPath, needMode, action, detail string) bool {
		canon, root, isProtected := pg.MatchProtected(rawPath)
		if !isProtected {
			return false
		}
		cur := gr.PathAccessMode(canon, now)
		if cur == "full" || (needMode == "read_only" && cur == "read_only") {
			return false
		}
		req := pg.CreateOrReusePending(gr.ID, gr.Label, canon, root, action, detail, needMode)
		s.notifyEvents()
		writeSuperrootApprovalRequired(w, req)
		return true
	}

	// 1. Directory browser & File operations
	if route == "dirs" {
		if r.Method == http.MethodGet {
			return checkPath(r.URL.Query().Get("path"), "read_only", "browse_dir", "Browse protected folder")
		}
		if r.Method == http.MethodPost {
			body, err := io.ReadAll(io.LimitReader(r.Body, 256<<10))
			if err == nil {
				r.Body = io.NopCloser(bytes.NewReader(body))
				r.ContentLength = int64(len(body))
				var req struct {
					Path string `json:"path"`
				}
				if json.Unmarshal(body, &req) == nil && req.Path != "" {
					return checkPath(req.Path, "full", "write_file", "Create folder inside protected directory")
				}
			}
		}
		return false
	}

	if parts[0] == "files" {
		sub := ""
		if len(parts) > 1 {
			sub = parts[1]
		}
		// Read-only file routes require at least "read_only"
		if r.Method == http.MethodGet || r.Method == http.MethodHead {
			return checkPath(r.URL.Query().Get("path"), "read_only", "read_file", "View files in protected folder")
		}
		if r.Method == http.MethodDelete && sub == "" {
			return checkPath(r.URL.Query().Get("path"), "full", "write_file", "Delete file in protected folder")
		}
		if r.Method == http.MethodPost {
			need := "full"
			action := "write_file"
			detail := "Modify files in protected folder"
			if sub == "manifest" {
				need = "read_only"
				action = "read_file"
				detail = "Inspect protected folder manifest"
			}
			for _, qk := range []string{"path", "dir", "from", "to"} {
				if qv := r.URL.Query().Get(qk); qv != "" && checkPath(qv, need, action, detail) {
					return true
				}
			}
			body, err := io.ReadAll(io.LimitReader(r.Body, 4<<20))
			if err == nil {
				r.Body = io.NopCloser(bytes.NewReader(body))
				r.ContentLength = int64(len(body))
				var req struct {
					Path string `json:"path"`
					Dir  string `json:"dir"`
					From string `json:"from"`
					To   string `json:"to"`
				}
				if json.Unmarshal(body, &req) == nil {
					for _, candidate := range []string{req.Path, req.Dir, req.From, req.To} {
						if candidate != "" && checkPath(candidate, need, action, detail) {
							return true
						}
					}
				}
			}
		}
		return false
	}

	// 2. Creating a PTY session or fleet targeting a protected Super Root folder
	if (route == "sessions" || route == "sessions/fleet") && r.Method == http.MethodPost {
		body, err := io.ReadAll(io.LimitReader(r.Body, 2<<20))
		if err != nil {
			return false
		}
		r.Body = io.NopCloser(bytes.NewReader(body))
		r.ContentLength = int64(len(body))
		if route == "sessions" {
			var l Launch
			if json.Unmarshal(body, &l) == nil {
				detail := "Create " + l.Agent + " session in " + l.Dir
				if strings.TrimSpace(l.Agent) == "" {
					detail = "Create session in " + l.Dir
				}
				if checkPath(l.Dir, "full", "create_session", detail) {
					return true
				}
				if l.Worktree != nil {
					if checkPath(l.Worktree.Repo, "full", "create_session", "Create git worktree from protected repo") {
						return true
					}
					if l.Worktree.Path != "" && checkPath(l.Worktree.Path, "full", "create_session", "Create worktree inside protected folder") {
						return true
					}
				}
			}
		} else {
			var f struct {
				Sessions []Launch `json:"sessions"`
			}
			if json.Unmarshal(body, &f) == nil {
				for _, l := range f.Sessions {
					if checkPath(l.Dir, "full", "create_session", "Create fleet session in "+l.Dir) {
						return true
					}
				}
			}
		}
		return false
	}

	// 3. Non-PTY Exec: check dir AND shell command/argv references to protected folders!
	if route == "exec" && r.Method == http.MethodPost {
		body, err := io.ReadAll(io.LimitReader(r.Body, 2<<20))
		if err != nil {
			return false
		}
		r.Body = io.NopCloser(bytes.NewReader(body))
		r.ContentLength = int64(len(body))
		var req ExecAPIRequest
		if json.Unmarshal(body, &req) == nil {
			items := append([]ExecCommandItem{req.ExecCommandItem}, req.Commands...)
			for _, it := range items {
				if it.Dir != "" && checkPath(it.Dir, "full", "exec", "Run command inside protected folder") {
					return true
				}
				joined := it.Cmd + " " + strings.Join(it.Argv, " ")
				if mp, root, hit := pg.MatchProtectedInText(joined); hit {
					if gr.PathAccessMode(mp, now) != "full" {
						ar := pg.CreateOrReusePending(gr.ID, gr.Label, mp, root, "exec", "Run command referencing "+root, "full")
						s.notifyEvents()
						writeSuperrootApprovalRequired(w, ar)
						return true
					}
				}
			}
		}
		return false
	}

	// 4. Cross-session input / ask guard: block referencing protected Super Root paths from another session!
	if len(parts) == 3 && parts[0] == "sessions" && (parts[2] == "input" || parts[2] == "ask") && r.Method == http.MethodPost {
		body, err := io.ReadAll(io.LimitReader(r.Body, 1<<20))
		if err != nil {
			return false
		}
		r.Body = io.NopCloser(bytes.NewReader(body))
		r.ContentLength = int64(len(body))
		var payload struct {
			Text   string `json:"text"`
			Prompt string `json:"prompt"`
		}
		if json.Unmarshal(body, &payload) == nil {
			combined := payload.Text + " " + payload.Prompt
			if mp, root, hit := pg.MatchProtectedInText(combined); hit {
				if gr.PathAccessMode(mp, now) != "full" {
					ar := pg.CreateOrReusePending(
						gr.ID,
						gr.Label,
						mp,
						root,
						"cross_session",
						"Access or modify "+root+" from another session",
						"full",
					)
					s.notifyEvents()
					writeSuperrootApprovalRequired(w, ar)
					return true
				}
			}
		}
	}

	return false
}

// handleAdminAccessRequests serves Super Root admin endpoints for protected paths and live approval decisions.
func (s *server) handleAdminAccessRequests(w http.ResponseWriter, r *http.Request, parts []string) {
	pg := s.pathGuard()
	// GET /api/admin/access-requests
	if len(parts) == 2 && parts[1] == "access-requests" && r.Method == http.MethodGet {
		jsonOut(w, map[string]any{
			"protected_paths": pg.ProtectedPaths(),
			"requests":        pg.ListAll(),
		})
		return
	}
	// PUT /api/admin/protected-paths
	if len(parts) == 2 && parts[1] == "protected-paths" && r.Method == http.MethodPut {
		var req struct {
			ProtectedPaths []string `json:"protected_paths"`
		}
		if !decode(w, r, &req) {
			return
		}
		updated := pg.SetProtectedPaths(req.ProtectedPaths)
		s.notifyEvents()
		jsonOut(w, map[string]any{"protected_paths": updated})
		return
	}
	// POST /api/admin/access-requests/{id}/decide
	if len(parts) == 4 && parts[1] == "access-requests" && parts[3] == "decide" && r.Method == http.MethodPost {
		var req struct {
			Decision string `json:"decision"` // "deny" | "read_only" | "full"
			TTLSec   int64  `json:"ttl_sec,omitempty"`
		}
		if !decode(w, r, &req) {
			return
		}
		resolved, ok := pg.Decide(parts[2], req.Decision)
		if !ok {
			missing(w)
			return
		}
		if s.grants != nil && (resolved.Status == "approved_read" || resolved.Status == "approved_full") {
			mode := "read_only"
			if resolved.Status == "approved_full" {
				mode = "full"
			}
			var exp int64
			if req.TTLSec > 0 {
				exp = time.Now().Unix() + req.TTLSec
			}
			_, _ = s.grants.SetPathGrant(resolved.GrantID, PathGrant{
				Path:      resolved.ProtectedRoot,
				Mode:      mode,
				GrantedAt: time.Now().Unix(),
				ExpiresAt: exp,
			})
		}
		s.notifyEvents()
		jsonOut(w, resolved)
		return
	}
	missing(w)
}

func (s *server) handleUserAccessRequests(w http.ResponseWriter, r *http.Request, parts []string, v viewer) {
	if !v.isGrant() {
		jsonOut(w, []AccessRequest{})
		return
	}
	pg := s.pathGuard()
	// GET /api/access-requests
	if len(parts) == 1 && r.Method == http.MethodGet {
		jsonOut(w, pg.ListForGrant(v.grantID))
		return
	}
	// GET /api/access-requests/{id}
	if len(parts) == 2 && r.Method == http.MethodGet {
		ar, ok := pg.Get(parts[1])
		if !ok || ar.GrantID != v.grantID {
			missing(w)
			return
		}
		jsonOut(w, ar)
		return
	}
	// POST /api/access-requests (explicit request from UI)
	if len(parts) == 1 && r.Method == http.MethodPost {
		var req struct {
			Path          string `json:"path"`
			Action        string `json:"action,omitempty"`
			Detail        string `json:"detail,omitempty"`
			RequestedMode string `json:"requested_mode,omitempty"`
		}
		if !decode(w, r, &req) {
			return
		}
		canon, root, matched := pg.MatchProtected(req.Path)
		if !matched {
			root = normalizeProtectedPath(req.Path)
			canon = root
		}
		label := ""
		if s.grants != nil {
			if gr, ok := s.grants.Get(v.grantID); ok {
				label = gr.Label
			}
		}
		action := req.Action
		if action == "" {
			action = "create_session"
		}
		mode := req.RequestedMode
		if mode == "" {
			mode = "full"
		}
		ar := pg.CreateOrReusePending(v.grantID, label, canon, root, action, req.Detail, mode)
		s.notifyEvents()
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusCreated)
		_ = json.NewEncoder(w).Encode(ar)
		return
	}
	missing(w)
}
