//go:build !windows

package web

import (
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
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
var deviceIDPattern = regexp.MustCompile(`^[a-f0-9]{8,32}$`)

const (
	defaultInviteTTL     = 24 * time.Hour
	inviteCodeAlphabet   = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
	deviceTouchMinPeriod = 60 // seconds between persisted LastSeen writes
)

func ValidWorkerID(id string) bool { return workerIDPattern.MatchString(id) }
func ValidDeviceID(id string) bool { return deviceIDPattern.MatchString(id) }

func NormalizeInviteCode(raw string) string {
	var b strings.Builder
	for _, r := range strings.ToUpper(strings.TrimSpace(raw)) {
		if (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') {
			b.WriteRune(r)
		}
	}
	s := b.String()
	if len(s) == 8 {
		return s[:4] + "-" + s[4:]
	}
	return s
}

func generateInviteCode() string {
	var buf [8]byte
	if _, err := rand.Read(buf[:]); err != nil {
		panic(err)
	}
	var out [9]byte
	for i := 0; i < 4; i++ {
		out[i] = inviteCodeAlphabet[int(buf[i])%len(inviteCodeAlphabet)]
	}
	out[4] = '-'
	for i := 0; i < 4; i++ {
		out[5+i] = inviteCodeAlphabet[int(buf[4+i])%len(inviteCodeAlphabet)]
	}
	return string(out[:])
}

func deviceRetireKey(grantID, deviceID string) string {
	return grantID + ":dev:" + deviceID
}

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

type GrantDevice struct {
	ID        string `json:"id"`
	Name      string `json:"name,omitempty"`
	Channel   string `json:"channel"`
	TokenHash string `json:"token_hash"`
	CreatedAt int64  `json:"created_at"`
	LastSeen  int64  `json:"last_seen,omitempty"`
}

type GrantDeviceView struct {
	ID        string `json:"id"`
	Name      string `json:"name,omitempty"`
	Channel   string `json:"channel"`
	CreatedAt int64  `json:"created_at"`
	LastSeen  int64  `json:"last_seen,omitempty"`
}

type GrantInvite struct {
	Code      string `json:"code"`
	ExpiresAt int64  `json:"expires_at"`
	CreatedAt int64  `json:"created_at"`
}

func (inv *GrantInvite) Valid(now time.Time) bool {
	return inv != nil && inv.Code != "" && (inv.ExpiresAt == 0 || now.Unix() < inv.ExpiresAt)
}

type Grant struct {
	ID             string        `json:"id"`
	Label          string        `json:"label,omitempty"`
	Token          string        `json:"token"`
	TokenVersion   int           `json:"token_version"`
	Status         string        `json:"status"`
	FullAccess     bool          `json:"full_access,omitempty"`
	ReadOnly       bool          `json:"read_only"`
	AllowDesktop   bool          `json:"allow_desktop"`
	AllowWeb       bool          `json:"allow_web"`
	AllowShell     bool          `json:"allow_shell"`
	AllowedAgents  []string      `json:"allowed_agents"`
	IsolatedAgents []string      `json:"isolated_agents,omitempty"`
	AllowedDirs    []string      `json:"allowed_dirs,omitempty"`
	MaxSessions    int           `json:"max_sessions,omitempty"`
	MemoryMB       int           `json:"memory_mb,omitempty"`
	CPUPercent     int           `json:"cpu_percent,omitempty"`
	Socket         string        `json:"socket,omitempty"`
	PendingInvite  *GrantInvite  `json:"pending_invite,omitempty"`
	Devices        []GrantDevice `json:"devices,omitempty"`
	PathGrants     []PathGrant   `json:"path_grants,omitempty"`
	CreatedAt      int64         `json:"created_at,omitempty"`
	UpdatedAt      int64         `json:"updated_at,omitempty"`
	ExpiresAt      int64         `json:"expires_at,omitempty"`
}

func (g Grant) RoleName() string {
	if g.FullAccess {
		return "full"
	}
	if g.ReadOnly {
		return "viewer"
	}
	return "developer"
}

func (g Grant) DeviceViews() []GrantDeviceView {
	if len(g.Devices) == 0 {
		return []GrantDeviceView{}
	}
	out := make([]GrantDeviceView, len(g.Devices))
	for i, d := range g.Devices {
		out[i] = GrantDeviceView{
			ID:        d.ID,
			Name:      d.Name,
			Channel:   d.Channel,
			CreatedAt: d.CreatedAt,
			LastSeen:  d.LastSeen,
		}
	}
	return out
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
	g.Devices = slices.Clone(g.Devices)
	g.PathGrants = slices.Clone(g.PathGrants)
	if g.PendingInvite != nil {
		cp := *g.PendingInvite
		g.PendingInvite = &cp
	}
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
	grant    Grant
	deviceID string
	hash     [32]byte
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
		for _, dev := range c.Devices {
			if raw, err := hex.DecodeString(dev.TokenHash); err == nil && len(raw) == 32 {
				var dh [32]byte
				copy(dh[:], raw)
				byHash[dh] = grantWithHash{grant: c, deviceID: dev.ID, hash: dh}
			}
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
	gr, _, ok := g.MatchTokenWithDevice(token)
	return gr, ok
}

func (g *GrantStore) MatchTokenWithDevice(token string) (Grant, string, bool) {
	if token == "" {
		return Grant{}, "", false
	}
	want := sha256.Sum256([]byte(token))
	s := g.snapshot()
	entry, ok := s.byTokenHash[want]
	if !ok {
		return Grant{}, "", false
	}
	if subtle.ConstantTimeCompare(entry.hash[:], want[:]) != 1 {
		return Grant{}, "", false
	}
	return entry.grant, entry.deviceID, true
}

func (g *GrantStore) HasDevice(grantID, deviceID string) bool {
	if grantID == "" || deviceID == "" {
		return false
	}
	s := g.snapshot()
	gr, ok := s.byID[grantID]
	if !ok {
		return false
	}
	for _, dev := range gr.Devices {
		if dev.ID == deviceID {
			return true
		}
	}
	return false
}

func (g *GrantStore) IssueInvite(grantID string, ttl time.Duration) (Grant, error) {
	if ttl <= 0 {
		ttl = defaultInviteTTL
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	gr, ok := g.grants[grantID]
	if !ok {
		return Grant{}, os.ErrNotExist
	}
	now := time.Now()
	used := map[string]bool{}
	for _, existing := range g.grants {
		if existing.PendingInvite != nil && existing.PendingInvite.Code != "" {
			used[NormalizeInviteCode(existing.PendingInvite.Code)] = true
		}
	}
	code := generateInviteCode()
	for tries := 0; tries < 32 && used[code]; tries++ {
		code = generateInviteCode()
	}
	gr = cloneGrant(gr)
	gr.PendingInvite = &GrantInvite{
		Code:      code,
		CreatedAt: now.Unix(),
		ExpiresAt: now.Add(ttl).Unix(),
	}
	gr.UpdatedAt = now.Unix()
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[grantID] = gr
	if err := g.saveLocked(next); err != nil {
		return Grant{}, err
	}
	g.grants[grantID] = gr
	return cloneGrant(gr), nil
}

func (g *GrantStore) LookupInvite(rawCode string, now time.Time) (Grant, bool) {
	want := NormalizeInviteCode(rawCode)
	if len(want) < 6 {
		return Grant{}, false
	}
	s := g.snapshot()
	var matched Grant
	found := false
	for _, gr := range s.sorted {
		if !gr.PendingInvite.Valid(now) {
			continue
		}
		cand := NormalizeInviteCode(gr.PendingInvite.Code)
		if len(cand) == len(want) && subtle.ConstantTimeCompare([]byte(cand), []byte(want)) == 1 {
			matched = cloneGrant(gr)
			found = true
		}
	}
	return matched, found
}

var (
	errInviteNotFound = errors.New("invite code is invalid, already used, or expired")
	errInviteInactive = errors.New("access for this account is currently paused or revoked")
	errChannelBlocked = errors.New("this sign-in method is disabled for this account")
)

func (g *GrantStore) ClaimInvite(rawCode, channel, deviceName string, now time.Time) (Grant, GrantDevice, string, error) {
	want := NormalizeInviteCode(rawCode)
	if len(want) < 6 {
		return Grant{}, GrantDevice{}, "", errInviteNotFound
	}
	if channel != "web" && channel != "desktop" {
		return Grant{}, GrantDevice{}, "", errors.New("invalid channel")
	}
	deviceName = strings.TrimSpace(deviceName)
	if len(deviceName) > 80 {
		deviceName = deviceName[:80]
	}
	if deviceName == "" || !config.Valid(deviceName) {
		if channel == "desktop" {
			deviceName = "SRV Desktop"
		} else {
			deviceName = "Web Browser"
		}
	}

	g.mu.Lock()
	defer g.mu.Unlock()
	var targetID string
	for id, gr := range g.grants {
		if !gr.PendingInvite.Valid(now) {
			continue
		}
		cand := NormalizeInviteCode(gr.PendingInvite.Code)
		if len(cand) == len(want) && subtle.ConstantTimeCompare([]byte(cand), []byte(want)) == 1 {
			targetID = id
		}
	}
	if targetID == "" {
		return Grant{}, GrantDevice{}, "", errInviteNotFound
	}
	gr := cloneGrant(g.grants[targetID])
	if !gr.Active(now) {
		return Grant{}, GrantDevice{}, "", errInviteInactive
	}
	if (channel == "web" && !gr.AllowWeb) || (channel == "desktop" && !gr.AllowDesktop) {
		return Grant{}, GrantDevice{}, "", errChannelBlocked
	}
	rawToken := secret(24)
	sum := sha256.Sum256([]byte(rawToken))
	dev := GrantDevice{
		ID:        secret(8),
		Name:      deviceName,
		Channel:   channel,
		TokenHash: hex.EncodeToString(sum[:]),
		CreatedAt: now.Unix(),
		LastSeen:  now.Unix(),
	}
	gr.PendingInvite = nil
	gr.Devices = append(gr.Devices, dev)
	gr.UpdatedAt = now.Unix()

	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[targetID] = gr
	if err := g.saveLocked(next); err != nil {
		return Grant{}, GrantDevice{}, "", err
	}
	g.grants[targetID] = gr
	return cloneGrant(gr), dev, rawToken, nil
}

func (g *GrantStore) RevokeDevice(grantID, deviceID string) (Grant, bool, error) {
	if !ValidWorkerID(grantID) || !ValidDeviceID(deviceID) {
		return Grant{}, false, nil
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	prev, ok := g.grants[grantID]
	if !ok {
		return Grant{}, false, nil
	}
	gr := cloneGrant(prev)
	kept := make([]GrantDevice, 0, len(gr.Devices))
	removed := false
	for _, dev := range gr.Devices {
		if dev.ID == deviceID {
			removed = true
			continue
		}
		kept = append(kept, dev)
	}
	if !removed {
		return Grant{}, false, nil
	}
	gr.Devices = kept
	gr.UpdatedAt = time.Now().Unix()
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[grantID] = gr
	if err := g.saveLocked(next); err != nil {
		return Grant{}, false, err
	}
	g.grants[grantID] = gr
	g.retireLocked(deviceRetireKey(grantID, deviceID))
	return cloneGrant(gr), true, nil
}

func (g *GrantStore) TouchDevice(grantID, deviceID string, now time.Time) {
	if grantID == "" || deviceID == "" {
		return
	}
	s := g.snapshot()
	gr, ok := s.byID[grantID]
	if !ok {
		return
	}
	nowSec := now.Unix()
	needUpdate := false
	for _, dev := range gr.Devices {
		if dev.ID == deviceID {
			if nowSec-dev.LastSeen >= deviceTouchMinPeriod {
				needUpdate = true
			}
			break
		}
	}
	if !needUpdate {
		return
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	cur, ok := g.grants[grantID]
	if !ok {
		return
	}
	upd := cloneGrant(cur)
	changed := false
	for i := range upd.Devices {
		if upd.Devices[i].ID == deviceID && nowSec-upd.Devices[i].LastSeen >= deviceTouchMinPeriod {
			upd.Devices[i].LastSeen = nowSec
			changed = true
			break
		}
	}
	if !changed {
		return
	}
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[grantID] = upd
	if g.saveLocked(next) == nil {
		g.grants[grantID] = upd
	}
}

func (g *GrantStore) RetireDeviceChan(grantID, deviceID string) <-chan struct{} {
	return g.RetireChan(deviceRetireKey(grantID, deviceID))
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
	if existed && (!gr.Active(nowTime) || gr.Token != prev.Token || gr.TokenVersion != prev.TokenVersion || gr.FullAccess != prev.FullAccess || (prev.AllowDesktop && !gr.AllowDesktop) || (prev.AllowWeb && !gr.AllowWeb) || (!prev.ReadOnly && gr.ReadOnly) || (prev.AllowShell && !gr.AllowShell) || gr.Socket != prev.Socket) {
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

func (g *GrantStore) SetPathGrant(id string, pg PathGrant) (Grant, error) {
	if !ValidWorkerID(id) || pg.Path == "" || (pg.Mode != "read_only" && pg.Mode != "full") {
		return Grant{}, errors.New("invalid path grant")
	}
	pg.Path = normalizeProtectedPath(pg.Path)
	g.mu.Lock()
	defer g.mu.Unlock()
	gr, ok := g.grants[id]
	if !ok {
		return Grant{}, os.ErrNotExist
	}
	gr = cloneGrant(gr)
	replaced := false
	for i := range gr.PathGrants {
		if normalizeProtectedPath(gr.PathGrants[i].Path) == pg.Path {
			gr.PathGrants[i] = pg
			replaced = true
			break
		}
	}
	if !replaced {
		gr.PathGrants = append(gr.PathGrants, pg)
	}
	gr.UpdatedAt = time.Now().Unix()
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[id] = gr
	if err := g.saveLocked(next); err != nil {
		return Grant{}, err
	}
	g.grants[id] = gr
	return cloneGrant(gr), nil
}

func (g *GrantStore) RevokePathGrant(id, rawPath string) (Grant, bool, error) {
	if !ValidWorkerID(id) {
		return Grant{}, false, nil
	}
	target := normalizeProtectedPath(rawPath)
	g.mu.Lock()
	defer g.mu.Unlock()
	gr, ok := g.grants[id]
	if !ok {
		return Grant{}, false, nil
	}
	gr = cloneGrant(gr)
	kept := make([]PathGrant, 0, len(gr.PathGrants))
	removed := false
	for _, existing := range gr.PathGrants {
		if normalizeProtectedPath(existing.Path) == target {
			removed = true
			continue
		}
		kept = append(kept, existing)
	}
	if !removed {
		return Grant{}, false, nil
	}
	gr.PathGrants = kept
	gr.UpdatedAt = time.Now().Unix()
	next := make(map[string]Grant, len(g.grants))
	for k, v := range g.grants {
		next[k] = v
	}
	next[id] = gr
	if err := g.saveLocked(next); err != nil {
		return Grant{}, false, err
	}
	g.grants[id] = gr
	return cloneGrant(gr), true, nil
}
