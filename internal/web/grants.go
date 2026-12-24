//go:build !windows

package web

import (
	"crypto/sha256"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/config"
)

var workerIDPattern = regexp.MustCompile(`^[a-z][a-z0-9_-]{1,20}$`)

func ValidWorkerID(id string) bool { return workerIDPattern.MatchString(id) }

func grantsPath() string {
	return filepath.Join(filepath.Dir(settingsPath()), "grants.json")
}

type GrantPolicy struct {
	ReadOnly       bool     `json:"read_only"`
	AllowShell     bool     `json:"allow_shell"`
	AllowedAgents  []string `json:"allowed_agents"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	MaxSessions    int      `json:"max_sessions,omitempty"`
}

func (p GrantPolicy) isIsolatedAgent(name string) bool {
	for _, iso := range p.IsolatedAgents {
		if strings.EqualFold(iso, name) {
			return true
		}
	}
	return false
}

func (p GrantPolicy) allowsAgent(a agents.Agent) bool {
	if p.AllowedAgents == nil {
		return true
	}
	for _, name := range p.AllowedAgents {
		if strings.EqualFold(name, a.ID) || strings.EqualFold(name, a.Name) {
			return true
		}
	}
	return false
}

func (p GrantPolicy) allowsAgentName(name string) bool {
	if p.AllowedAgents == nil {
		return true
	}
	for _, allowed := range p.AllowedAgents {
		if strings.EqualFold(allowed, name) {
			return true
		}
	}
	return false
}

func (p GrantPolicy) allowsLaunch(agentsList []agents.Agent, agentName string, args []string) (isShell bool, errMsg string) {
	if strings.EqualFold(agentName, "shell") && !p.AllowShell {
		return false, "Shell forbidden by access policy"
	}
	if len(args) > 0 {
		for _, a := range agentsList {
			if p.allowsAgent(a) && slices.Equal(args, a.Command) {
				return false, ""
			}
		}
		return false, "Command forbidden by access policy"
	}
	if strings.EqualFold(agentName, "shell") {
		return true, ""
	}
	for _, a := range agentsList {
		if strings.EqualFold(a.ID, agentName) || strings.EqualFold(a.Name, agentName) {
			if !p.allowsAgent(a) {
				return false, "Agent forbidden by access policy"
			}
			return false, ""
		}
	}
	if !p.allowsAgentName(agentName) {
		return false, "Agent forbidden by access policy"
	}
	return false, ""
}

type Grant struct {
	ID             string   `json:"id"`
	Label          string   `json:"label,omitempty"`
	Token          string   `json:"token"`
	TokenVersion   int      `json:"token_version"`
	Status         string   `json:"status"`
	ReadOnly       bool     `json:"read_only"`
	AllowDesktop   bool     `json:"allow_desktop"`
	AllowWeb       bool     `json:"allow_web"`
	AllowShell     bool     `json:"allow_shell"`
	AllowedAgents  []string `json:"allowed_agents"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	MaxSessions    int      `json:"max_sessions,omitempty"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	Socket         string   `json:"socket,omitempty"`
	CreatedAt      int64    `json:"created_at,omitempty"`
	UpdatedAt      int64    `json:"updated_at,omitempty"`
	ExpiresAt      int64    `json:"expires_at,omitempty"`
}

func (g Grant) Active(now time.Time) bool {
	return g.Status == "active" && (g.ExpiresAt == 0 || now.Unix() < g.ExpiresAt)
}

func (g Grant) Policy() GrantPolicy {
	return GrantPolicy{
		ReadOnly:       g.ReadOnly,
		AllowShell:     g.AllowShell,
		AllowedAgents:  slices.Clone(g.AllowedAgents),
		IsolatedAgents: slices.Clone(g.IsolatedAgents),
		AllowedDirs:    slices.Clone(g.AllowedDirs),
		MaxSessions:    g.MaxSessions,
	}
}

func cloneGrant(g Grant) Grant {
	g.AllowedAgents = slices.Clone(g.AllowedAgents)
	g.IsolatedAgents = slices.Clone(g.IsolatedAgents)
	g.AllowedDirs = slices.Clone(g.AllowedDirs)
	return g
}

func validGrantStatus(s string) bool {
	return s == "active" || s == "paused" || s == "revoked"
}

func matchSecret(a, b string) bool {
	if a == "" || b == "" {
		return false
	}
	ha, hb := sha256.Sum256([]byte(a)), sha256.Sum256([]byte(b))
	return subtle.ConstantTimeCompare(ha[:], hb[:]) == 1
}

type grantsFile struct {
	Grants []Grant `json:"grants"`
}

type grantWithHash struct {
	grant Grant
	hash  [32]byte
}

type grantSnapshot struct {
	byID        map[string]Grant
	byTokenHash map[[32]byte]grantWithHash
	sorted      []Grant
}

type GrantStore struct {
	mu      sync.Mutex
	path    string
	grants  map[string]Grant
	retires map[string]chan struct{}
	snap    atomic.Pointer[grantSnapshot]
}

func buildGrantSnapshot(m map[string]Grant) *grantSnapshot {
	byID := make(map[string]Grant, len(m))
	byHash := make(map[[32]byte]grantWithHash, len(m))
	for id, gr := range m {
		c := cloneGrant(gr)
		byID[id] = c
		if c.Token != "" {
			h := sha256.Sum256([]byte(c.Token))
			byHash[h] = grantWithHash{grant: c, hash: h}
		}
	}
	return &grantSnapshot{
		byID:        byID,
		byTokenHash: byHash,
		sorted:      sortedGrants(m),
	}
}

func NewGrantStore(path string) (*GrantStore, error) {
	store := &GrantStore{
		path:    path,
		grants:  make(map[string]Grant),
		retires: make(map[string]chan struct{}),
	}
	store.snap.Store(buildGrantSnapshot(nil))
	st, err := os.Lstat(path)
	if os.IsNotExist(err) {
		return store, nil
	}
	if err != nil {
		return nil, err
	}
	if !st.Mode().IsRegular() {
		return nil, errors.New("grants.json must be a regular file")
	}
	b, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	if len(strings.TrimSpace(string(b))) == 0 {
		return store, nil
	}
	var data grantsFile
	if err := json.Unmarshal(b, &data); err != nil {
		return nil, err
	}
	for _, gr := range data.Grants {
		if !ValidWorkerID(gr.ID) || !validGrantStatus(gr.Status) {
			return nil, errors.New("invalid entry in grants.json")
		}
		store.grants[gr.ID] = cloneGrant(gr)
	}
	store.snap.Store(buildGrantSnapshot(store.grants))
	return store, nil
}

func sortedGrants(m map[string]Grant) []Grant {
	out := make([]Grant, 0, len(m))
	for _, gr := range m {
		out = append(out, cloneGrant(gr))
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].CreatedAt != out[j].CreatedAt {
			return out[i].CreatedAt < out[j].CreatedAt
		}
		return out[i].ID < out[j].ID
	})
	return out
}

func (g *GrantStore) saveLocked(m map[string]Grant) error {
	b, err := json.MarshalIndent(grantsFile{Grants: sortedGrants(m)}, "", "  ")
	if err != nil {
		return err
	}
	if err := config.Atomic(g.path, append(b, '\n')); err != nil {
		return err
	}
	if err := os.Chmod(g.path, 0600); err != nil {
		return err
	}
	g.snap.Store(buildGrantSnapshot(m))
	return nil
}

func (g *GrantStore) snapshot() *grantSnapshot {
	if s := g.snap.Load(); s != nil {
		return s
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	if s := g.snap.Load(); s != nil {
		return s
	}
	s := buildGrantSnapshot(g.grants)
	g.snap.Store(s)
	return s
}

func (g *GrantStore) List() []Grant {
	s := g.snapshot()
	out := make([]Grant, len(s.sorted))
	for i := range s.sorted {
		out[i] = cloneGrant(s.sorted[i])
	}
	return out
}

func (g *GrantStore) Get(id string) (Grant, bool) {
	s := g.snapshot()
	gr, ok := s.byID[id]
	if !ok {
		return Grant{}, false
	}
	return cloneGrant(gr), true
}

func (g *GrantStore) MatchToken(token string) (Grant, bool) {
	if token == "" {
		return Grant{}, false
	}
	want := sha256.Sum256([]byte(token))
	s := g.snapshot()
	entry, ok := s.byTokenHash[want]
	if !ok {
		return Grant{}, false
	}
	if subtle.ConstantTimeCompare(entry.hash[:], want[:]) != 1 {
		return Grant{}, false
	}
	return entry.grant, true
}

func (g *GrantStore) Upsert(gr Grant) error {
	if !ValidWorkerID(gr.ID) {
		return errors.New("invalid worker ID")
	}
	if gr.Status == "" {
		gr.Status = "active"
	}
	if !validGrantStatus(gr.Status) {
		return errors.New("invalid grant status")
	}
	if gr.Token == "" {
		gr.Token = secret(24)
	}
	if gr.TokenVersion <= 0 {
		gr.TokenVersion = 1
	}
	gr = cloneGrant(gr)

	g.mu.Lock()
	defer g.mu.Unlock()
	nowTime := time.Now()
	now := nowTime.Unix()
	prev, existed := g.grants[gr.ID]
	if existed && gr.CreatedAt == 0 {
		gr.CreatedAt = prev.CreatedAt
	}
	if gr.CreatedAt == 0 {
		gr.CreatedAt = now
	}
	gr.UpdatedAt = now

	next := make(map[string]Grant, len(g.grants)+1)
	for k, v := range g.grants {
		next[k] = v
	}
	next[gr.ID] = gr
	if err := g.saveLocked(next); err != nil {
		return err
	}
	g.grants[gr.ID] = gr
	if existed && (!gr.Active(nowTime) || gr.Token != prev.Token || gr.TokenVersion != prev.TokenVersion || (prev.AllowDesktop && !gr.AllowDesktop) || (prev.AllowWeb && !gr.AllowWeb) || (!prev.ReadOnly && gr.ReadOnly) || (prev.AllowShell && !gr.AllowShell) || gr.Socket != prev.Socket) {
		g.retireLocked(gr.ID)
	}
	return nil
}

func (g *GrantStore) Delete(id string) (Grant, bool, error) {
	g.mu.Lock()
	defer g.mu.Unlock()
	prev, ok := g.grants[id]
	if !ok {
		return Grant{}, false, nil
	}
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		if k != id {
			next[k] = v
		}
	}
	if err := g.saveLocked(next); err != nil {
		return Grant{}, false, err
	}
	delete(g.grants, id)
	g.retireLocked(id)
	return cloneGrant(prev), true, nil
}

func (g *GrantStore) RetireChan(id string) <-chan struct{} {
	g.mu.Lock()
	defer g.mu.Unlock()
	ch, ok := g.retires[id]
	if !ok {
		ch = make(chan struct{})
		g.retires[id] = ch
	}
	return ch
}

func (g *GrantStore) Retire(id string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.retireLocked(id)
}

func (g *GrantStore) retireLocked(id string) {
	if ch, ok := g.retires[id]; ok {
		close(ch)
		g.retires[id] = make(chan struct{})
	}
}
