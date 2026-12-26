package nodeclient

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/sessionwire"
)

var (
	sessionIDPattern = regexp.MustCompile(`^[a-f0-9]{32}$`)
	workerIDPattern  = regexp.MustCompile(`^[a-z][a-z0-9_-]{1,20}$`)
)

type Catalog struct {
	Hosts     map[string][]string `json:"hosts"`
	Agents    []agents.Agent      `json:"agents"`
	Personal  bool                `json:"personal"`
	CanInvite bool                `json:"canInvite"`
	Role      string              `json:"role"`
	IsAdmin   bool                `json:"isAdmin"`
}

type FolderListing struct {
	Path       string   `json:"path"`
	Parent     string   `json:"parent"`
	Dirs       []string `json:"dirs"`
	Missing    bool     `json:"missing,omitempty"`
	Suggestion string   `json:"suggestion,omitempty"`
	CanCreate  bool     `json:"can_create,omitempty"`
}

type WorktreeSpec struct {
	Repo   string `json:"repo"`
	Branch string `json:"branch"`
	Base   string `json:"base,omitempty"`
	Path   string `json:"path,omitempty"`
}

type CreateRequest struct {
	Host      string        `json:"host"`
	Dir       string        `json:"dir"`
	Agent     string        `json:"agent"`
	Name      string        `json:"name,omitempty"`
	Cols      int           `json:"cols,omitempty"`
	Rows      int           `json:"rows,omitempty"`
	Args      []string      `json:"args,omitempty"`
	CreateDir bool          `json:"create_dir,omitempty"`
	Model     string        `json:"model,omitempty"`
	Effort    string        `json:"effort,omitempty"`
	AutoTrust bool          `json:"auto_trust,omitempty"`
	Prompt    string        `json:"prompt,omitempty"`
	Worktree  *WorktreeSpec `json:"worktree,omitempty"`
}

type WorkerStats struct {
	MemoryBytes uint64 `json:"memory_bytes"`
	CPUUsec     uint64 `json:"cpu_usec"`
	Active      bool   `json:"active"`
	UID         int    `json:"uid"`
}

type GrantDeviceView struct {
	ID        string `json:"id"`
	Name      string `json:"name,omitempty"`
	Channel   string `json:"channel"`
	CreatedAt int64  `json:"created_at"`
	LastSeen  int64  `json:"last_seen,omitempty"`
}

type GrantView struct {
	ID              string            `json:"id"`
	Label           string            `json:"label,omitempty"`
	Token           string            `json:"token"`
	TokenVersion    int               `json:"token_version"`
	Status          string            `json:"status"`
	Role            string            `json:"role,omitempty"`
	FullAccess      bool              `json:"full_access,omitempty"`
	ReadOnly        bool              `json:"read_only"`
	AllowDesktop    bool              `json:"allow_desktop"`
	AllowWeb        bool              `json:"allow_web"`
	AllowShell      bool              `json:"allow_shell"`
	AllowedAgents   []string          `json:"allowed_agents"`
	IsolatedAgents  []string          `json:"isolated_agents,omitempty"`
	AllowedDirs     []string          `json:"allowed_dirs,omitempty"`
	MaxSessions     int               `json:"max_sessions,omitempty"`
	MemoryMB        int               `json:"memory_mb,omitempty"`
	CPUPercent      int               `json:"cpu_percent,omitempty"`
	Socket          string            `json:"socket,omitempty"`
	InviteCode      string            `json:"invite_code,omitempty"`
	InviteURL       string            `json:"invite_url,omitempty"`
	InviteExpiresAt int64             `json:"invite_expires_at,omitempty"`
	DeepLink        string            `json:"deep_link,omitempty"`
	DownloadURL     string            `json:"download_url,omitempty"`
	Devices         []GrantDeviceView `json:"devices,omitempty"`
	CreatedAt       int64             `json:"created_at,omitempty"`
	UpdatedAt       int64             `json:"updated_at,omitempty"`
	ExpiresAt       int64             `json:"expires_at,omitempty"`
	WebURL          string            `json:"web_url,omitempty"`
	JoinCmd         string            `json:"join_cmd,omitempty"`
	InstallCmd      string            `json:"install_cmd,omitempty"`
	InstallWinCmd   string            `json:"install_win_cmd,omitempty"`
	Sessions        int               `json:"sessions"`
	Stats           *WorkerStats      `json:"stats,omitempty"`
}

type CreateGrantRequest struct {
	ID             string    `json:"id"`
	Label          string    `json:"label,omitempty"`
	FullAccess     *bool     `json:"full_access,omitempty"`
	ReadOnly       *bool     `json:"read_only,omitempty"`
	AllowDesktop   *bool     `json:"allow_desktop,omitempty"`
	AllowWeb       *bool     `json:"allow_web,omitempty"`
	AllowShell     *bool     `json:"allow_shell,omitempty"`
	AllowedAgents  *[]string `json:"allowed_agents,omitempty"`
	IsolatedAgents []string  `json:"isolated_agents,omitempty"`
	AllowedDirs    []string  `json:"allowed_dirs,omitempty"`
	MaxSessions    int       `json:"max_sessions,omitempty"`
	MemoryMB       int       `json:"memory_mb,omitempty"`
	CPUPercent     int       `json:"cpu_percent,omitempty"`
	ExpiresAt      int64     `json:"expires_at,omitempty"`
}

type UpdateGrantRequest struct {
	Label          *string   `json:"label,omitempty"`
	Status         *string   `json:"status,omitempty"`
	FullAccess     *bool     `json:"full_access,omitempty"`
	ReadOnly       *bool     `json:"read_only,omitempty"`
	AllowDesktop   *bool     `json:"allow_desktop,omitempty"`
	AllowWeb       *bool     `json:"allow_web,omitempty"`
	AllowShell     *bool     `json:"allow_shell,omitempty"`
	AllowedAgents  *[]string `json:"allowed_agents,omitempty"`
	IsolatedAgents *[]string `json:"isolated_agents,omitempty"`
	AllowedDirs    *[]string `json:"allowed_dirs,omitempty"`
	MaxSessions    *int      `json:"max_sessions,omitempty"`
	MemoryMB       *int      `json:"memory_mb,omitempty"`
	CPUPercent     *int      `json:"cpu_percent,omitempty"`
	ExpiresAt      *int64    `json:"expires_at,omitempty"`
}

type APIError struct {
	StatusCode int
	Message    string
}

func (e *APIError) Error() string {
	if e.Message != "" {
		return fmt.Sprintf("HTTP %d: %s", e.StatusCode, e.Message)
	}
	return fmt.Sprintf("HTTP %d", e.StatusCode)
}

type Client struct {
	baseURL    string
	token      string
	httpClient *http.Client
}

var (
	poolMu     sync.RWMutex
	clientPool = map[string]*http.Client{}
)

func pooledHTTPClient(baseURL string) *http.Client {
	poolMu.RLock()
	hc := clientPool[baseURL]
	poolMu.RUnlock()
	if hc != nil {
		return hc
	}
	poolMu.Lock()
	defer poolMu.Unlock()
	if hc = clientPool[baseURL]; hc != nil {
		return hc
	}
	tr := http.DefaultTransport.(*http.Transport).Clone()
	tr.MaxIdleConns = 64
	tr.MaxIdleConnsPerHost = 16
	tr.IdleConnTimeout = 90 * time.Second
	tr.ForceAttemptHTTP2 = true
	hc = &http.Client{
		Transport: tr,
		Timeout:   20 * time.Second,
	}
	clientPool[baseURL] = hc
	return hc
}

// For returns a Client backed by a pooled HTTP/2 http.Client for h.URL.
func For(h config.Server) *Client {
	return New(h.URL, h.Token, nil)
}

// New creates a Client with an optional custom *http.Client (nil uses the pooled HTTP/2 client).
func New(baseURL, token string, hc *http.Client) *Client {
	base := strings.TrimRight(strings.TrimSpace(baseURL), "/")
	if hc == nil {
		hc = pooledHTTPClient(base)
	}
	return &Client{
		baseURL:    base,
		token:      strings.TrimSpace(token),
		httpClient: hc,
	}
}

func (c *Client) authHeader() string {
	return "Bearer " + c.token
}

func (c *Client) doRequest(ctx context.Context, method, path string, body io.Reader, contentType string, out any) error {
	if c.baseURL == "" || c.token == "" {
		return errors.New("node URL and token are not configured")
	}
	if ctx == nil {
		ctx = context.Background()
	}
	req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, body)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", c.authHeader())
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return err
	}
	defer func() {
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
		_ = resp.Body.Close()
	}()
	if resp.StatusCode >= 400 {
		msgBytes, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
		return &APIError{
			StatusCode: resp.StatusCode,
			Message:    strings.TrimSpace(string(msgBytes)),
		}
	}
	if out != nil && resp.StatusCode != http.StatusNoContent {
		if err := json.NewDecoder(resp.Body).Decode(out); err != nil {
			return fmt.Errorf("response %s %s: %w", method, path, err)
		}
	}
	return nil
}

func (c *Client) doJSON(ctx context.Context, method, path string, reqBody any, out any) error {
	var body io.Reader
	var ct string
	if reqBody != nil {
		b, err := json.Marshal(reqBody)
		if err != nil {
			return err
		}
		body = bytes.NewReader(b)
		ct = "application/json"
	}
	return c.doRequest(ctx, method, path, body, ct, out)
}

func (c *Client) Catalog(ctx context.Context) (Catalog, error) {
	var cat Catalog
	err := c.doJSON(ctx, http.MethodGet, "/api/catalog", nil, &cat)
	return cat, err
}

func (c *Client) ListSessions(ctx context.Context, preview bool) ([]sessionwire.Info, error) {
	path := "/api/sessions"
	if preview {
		path += "?preview=1"
	}
	rows := []sessionwire.Info{}
	err := c.doJSON(ctx, http.MethodGet, path, nil, &rows)
	if rows == nil {
		rows = []sessionwire.Info{}
	}
	return rows, err
}

func (c *Client) ListDirs(ctx context.Context, dirPath string) (FolderListing, error) {
	q := url.Values{}
	q.Set("host", "local")
	if dirPath != "" {
		q.Set("path", dirPath)
	}
	var out FolderListing
	err := c.doJSON(ctx, http.MethodGet, "/api/dirs?"+q.Encode(), nil, &out)
	return out, err
}

func (c *Client) CreateDir(ctx context.Context, dirPath string) (FolderListing, error) {
	var out FolderListing
	err := c.doJSON(ctx, http.MethodPost, "/api/dirs", map[string]string{"host": "local", "path": dirPath}, &out)
	return out, err
}

func (c *Client) CreateSession(ctx context.Context, req CreateRequest) (sessionwire.Info, error) {
	if req.Host == "" {
		req.Host = "local"
	}
	var info sessionwire.Info
	err := c.doJSON(ctx, http.MethodPost, "/api/sessions", req, &info)
	if err == nil && !sessionIDPattern.MatchString(info.ID) {
		return info, errors.New("server returned invalid session ID")
	}
	return info, err
}

func (c *Client) ChangeSession(ctx context.Context, id, op string) error {
	if !sessionIDPattern.MatchString(id) {
		return errors.New("invalid session ID")
	}
	switch op {
	case "kill", "close":
		return c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/close", nil, nil)
	case "restart", "shell", "redraw":
		return c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/"+op, nil, nil)
	case "share":
		return c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/visibility", map[string]bool{"shared": true}, nil)
	case "unshare":
		return c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/visibility", map[string]bool{"shared": false}, nil)
	default:
		return fmt.Errorf("unknown session operation %q", op)
	}
}

func (c *Client) KillSession(ctx context.Context, id string) error {
	return c.ChangeSession(ctx, id, "close")
}

func (c *Client) RenameSession(ctx context.Context, id, name string) error {
	if !sessionIDPattern.MatchString(id) {
		return errors.New("invalid session ID")
	}
	err := c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/name", map[string]string{"name": name}, nil)
	var apiErr *APIError
	if errors.As(err, &apiErr) && apiErr.StatusCode == http.StatusNotFound {
		return errors.New("update srv on the server to rename sessions")
	}
	return err
}

func (c *Client) ResizeSession(ctx context.Context, id string, size ptyio.Size) error {
	if !sessionIDPattern.MatchString(id) {
		return errors.New("invalid session ID")
	}
	clamped := sessionwire.Size(size.Cols, size.Rows)
	return c.doJSON(ctx, http.MethodPost, "/api/sessions/"+id+"/resize", struct{ Cols, Rows int }{clamped.Cols, clamped.Rows}, nil)
}

func (c *Client) UploadPNG(ctx context.Context, sessionID string, data []byte) (string, error) {
	if !sessionIDPattern.MatchString(sessionID) {
		return "", errors.New("invalid session ID")
	}
	var resp struct {
		Path string `json:"path"`
	}
	if err := c.doRequest(ctx, http.MethodPost, "/api/sessions/"+sessionID+"/png", bytes.NewReader(data), "image/png", &resp); err != nil {
		return "", err
	}
	if resp.Path == "" {
		return "", errors.New("server did not return PNG path")
	}
	return resp.Path, nil
}

func (c *Client) ListGrants(ctx context.Context) ([]GrantView, error) {
	out := []GrantView{}
	err := c.doJSON(ctx, http.MethodGet, "/api/admin/grants", nil, &out)
	if out == nil {
		out = []GrantView{}
	}
	return out, err
}

func (c *Client) CreateGrant(ctx context.Context, req CreateGrantRequest) (GrantView, error) {
	if !workerIDPattern.MatchString(req.ID) {
		return GrantView{}, fmt.Errorf("invalid worker ID %q", req.ID)
	}
	var out GrantView
	err := c.doJSON(ctx, http.MethodPost, "/api/admin/grants", req, &out)
	return out, err
}

func (c *Client) UpdateGrant(ctx context.Context, id string, req UpdateGrantRequest) (GrantView, error) {
	if !workerIDPattern.MatchString(id) {
		return GrantView{}, fmt.Errorf("invalid worker ID %q", id)
	}
	var out GrantView
	err := c.doJSON(ctx, http.MethodPatch, "/api/admin/grants/"+url.PathEscape(id), req, &out)
	return out, err
}

func (c *Client) RotateGrant(ctx context.Context, id string) (GrantView, error) {
	if !workerIDPattern.MatchString(id) {
		return GrantView{}, fmt.Errorf("invalid worker ID %q", id)
	}
	var out GrantView
	err := c.doJSON(ctx, http.MethodPost, "/api/admin/grants/"+url.PathEscape(id)+"/rotate", nil, &out)
	return out, err
}

func (c *Client) IssueInvite(ctx context.Context, id string) (GrantView, error) {
	if !workerIDPattern.MatchString(id) {
		return GrantView{}, fmt.Errorf("invalid worker ID %q", id)
	}
	var out GrantView
	err := c.doJSON(ctx, http.MethodPost, "/api/admin/grants/"+url.PathEscape(id)+"/invite", nil, &out)
	return out, err
}

func (c *Client) RevokeDevice(ctx context.Context, id, deviceID string) (GrantView, error) {
	if !workerIDPattern.MatchString(id) {
		return GrantView{}, fmt.Errorf("invalid worker ID %q", id)
	}
	var out GrantView
	err := c.doJSON(ctx, http.MethodDelete, "/api/admin/grants/"+url.PathEscape(id)+"/devices/"+url.PathEscape(deviceID), nil, &out)
	return out, err
}

type ClaimInviteResponse struct {
	OK       bool   `json:"ok"`
	Host     string `json:"host"`
	URL      string `json:"url"`
	Token    string `json:"token"`
	DeviceID string `json:"device_id"`
	GrantID  string `json:"grant_id"`
	Label    string `json:"label"`
	Role     string `json:"role"`
}

func ClaimInvite(ctx context.Context, baseURL, code, deviceName string) (ClaimInviteResponse, error) {
	base := strings.TrimRight(baseURL, "/")
	c := &Client{
		baseURL:    base,
		httpClient: pooledHTTPClient(base),
	}
	var out ClaimInviteResponse
	err := c.doJSON(ctx, http.MethodPost, "/api/invite/claim", map[string]string{
		"code":        code,
		"channel":     "desktop",
		"device_name": deviceName,
	}, &out)
	return out, err
}

func (c *Client) KickGrant(ctx context.Context, id string) error {
	if !workerIDPattern.MatchString(id) {
		return fmt.Errorf("invalid worker ID %q", id)
	}
	return c.doJSON(ctx, http.MethodPost, "/api/admin/grants/"+url.PathEscape(id)+"/kick", nil, nil)
}

func (c *Client) DeleteGrant(ctx context.Context, id string, purge bool) error {
	if !workerIDPattern.MatchString(id) {
		return fmt.Errorf("invalid worker ID %q", id)
	}
	path := "/api/admin/grants/" + url.PathEscape(id)
	if purge {
		path += "?purge=1"
	}
	return c.doJSON(ctx, http.MethodDelete, path, nil, nil)
}
