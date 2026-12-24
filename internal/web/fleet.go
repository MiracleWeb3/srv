//go:build !windows

package web

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/sessionwire"
)

const (
	maxFleetBatch    = 32
	maxAskBatchItems = 32
)

var (
	trustFileMu sync.Mutex
	repoWtMu    sync.Mutex
	repoWtLocks = map[string]*sync.Mutex{}

	ctxPctRegex = regexp.MustCompile(`(?i)(?:ctx[^0-9%]{0,30}(\d{1,3})%|(\d{1,3})%\s*(?:\([^)]+\)|ctx|context))`)
	agyBarRegex = regexp.MustCompile(`(?i)(?:●|•|\*)?\s*(READY|WORKING|THINKING|RUNNING|WAITING)\s*\|\s*([^|\n]+?)(?:\s*\|\s*|\s*$)`)
	effortParen = regexp.MustCompile(`^(.+?)\s*\((None|Low|Medium|High|XHigh|Max)\)\s*$`)
)

func lockForRepo(repoAbs string) *sync.Mutex {
	repoWtMu.Lock()
	defer repoWtMu.Unlock()
	m := repoWtLocks[repoAbs]
	if m == nil {
		m = &sync.Mutex{}
		repoWtLocks[repoAbs] = m
	}
	return m
}

func expandHomePath(p string) string {
	p = strings.TrimSpace(p)
	if p == "" {
		return p
	}
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		return filepath.Clean(p)
	}
	if p == "~" {
		return home
	}
	if strings.HasPrefix(p, "~/") {
		return filepath.Join(home, p[2:])
	}
	if !filepath.IsAbs(p) {
		return filepath.Join(home, p)
	}
	return filepath.Clean(p)
}

// resolveAgyModel maps human-friendly names ("Gemini Neon (XHigh)", "neon", "opus") + optional effort
// into exact agy CLI `--model` IDs while passing unknown explicit IDs through verbatim.
func resolveAgyModel(model, effort string) (resolvedModel, resolvedEffort string) {
	m := strings.TrimSpace(model)
	e := strings.ToLower(strings.TrimSpace(effort))
	if m == "" {
		return "", e
	}
	// Extract inline "(XHigh)" effort suffix if caller passed display name like "Gemini Neon (XHigh)".
	if sub := effortParen.FindStringSubmatch(m); len(sub) == 3 {
		m = strings.TrimSpace(sub[1])
		if e == "" {
			e = strings.ToLower(sub[2])
		}
	}
	low := strings.ToLower(m)
	// Already an explicit CLI model ID (contains hyphen and starts with gemini-/claude-)
	if strings.HasPrefix(low, "gemini-") || strings.HasPrefix(low, "claude-") {
		// If effort was passed separately and matches suffix pattern, upgrade suffix cleanly.
		if e != "" && !strings.HasSuffix(low, "-"+e) {
			for _, suf := range []string{"-low", "-medium", "-high", "-xhigh", "-max"} {
				if strings.HasSuffix(low, suf) {
					return strings.TrimSuffix(low, suf) + "-" + e, e
				}
			}
		}
		return low, e
	}
	pickEffort := func(def string, allowed ...string) string {
		if e != "" && slices.Contains(allowed, e) {
			return e
		}
		return def
	}
	switch low {
	case "neon", "gemini neon", "gemini 4 neon":
		eff := pickEffort("high", "low", "medium", "high", "xhigh")
		return "gemini-4-neon-" + eff, eff
	case "carbon", "gemini carbon", "gemini 4 carbon":
		eff := pickEffort("medium", "low", "medium", "high")
		return "gemini-4-carbon-" + eff, eff
	case "helium", "gemini helium":
		eff := pickEffort("high", "low", "medium", "high", "xhigh")
		return "gemini-helium-" + eff, eff
	case "hydrogen", "gemini hydrogen", "gemini 4 hydrogen":
		eff := pickEffort("high", "low", "medium", "high", "xhigh")
		return "gemini-4-hydrogen-" + eff, eff
	case "orchestrator neon", "orchestrator (neon)":
		return "gemini-pro-orchestrator-neon", e
	case "orchestrator", "orchestrator carbon", "orchestrator (carbon)":
		return "gemini-pro-orchestrator", e
	case "opus", "claude opus", "claude opus 5.5":
		eff := pickEffort("high", "low", "medium", "high")
		return "claude-opus-5-5-" + eff, eff
	case "sonnet", "claude sonnet", "claude sonnet 5.5":
		eff := pickEffort("high", "low", "medium", "high")
		return "claude-sonnet-5-5-" + eff, eff
	default:
		return m, e
	}
}

// applyAgentLaunchOptions appends native CLI flags for model, effort, and initial prompt.
// Returns (augmentedArgv, nativePromptSupported).
func applyAgentLaunchOptions(agent string, baseArgv []string, model, effort, prompt string) ([]string, bool) {
	if len(baseArgv) == 0 {
		return baseArgv, false
	}
	argv := slices.Clone(baseArgv)
	a := strings.ToLower(strings.TrimSpace(agent))
	model = strings.TrimSpace(model)
	effort = strings.ToLower(strings.TrimSpace(effort))

	switch {
	case a == "agy" || strings.Contains(a, "antigravity"):
		rm, re := resolveAgyModel(model, effort)
		if rm != "" {
			argv = append(argv, "--model", rm)
		}
		if re != "" {
			argv = append(argv, "--effort", re)
		}
		if prompt != "" {
			argv = append(argv, "--prompt-interactive", prompt)
			return argv, true
		}
		return argv, false

	case a == "claude":
		if model != "" {
			argv = append(argv, "--model", model)
		}
		if effort != "" {
			argv = append(argv, "--effort", effort)
		}
		if prompt != "" {
			argv = append(argv, prompt)
			return argv, true
		}
		return argv, false

	case a == "codex":
		if model != "" {
			argv = append(argv, "-m", model)
		}
		if effort != "" {
			argv = append(argv, "-c", "model_reasoning_effort="+effort)
		}
		if prompt != "" {
			argv = append(argv, prompt)
			return argv, true
		}
		return argv, false

	case a == "gemini":
		if model != "" {
			argv = append(argv, "-m", model)
		}
		if prompt != "" {
			argv = append(argv, "-i", prompt)
			return argv, true
		}
		return argv, false

	default:
		if model != "" {
			argv = append(argv, "--model", model)
		}
		return argv, false
	}
}

// prepareWorktree atomically creates (or idempotently reuses) a git worktree for a session.
func prepareWorktree(spec *WorktreeSpec, fallbackDir string) (string, error) {
	if spec == nil {
		return fallbackDir, nil
	}
	repo := expandHomePath(spec.Repo)
	branch := strings.TrimSpace(spec.Branch)
	if repo == "" || branch == "" {
		return "", errors.New("worktree requires non-empty repo and branch")
	}
	if strings.ContainsAny(branch, " \t\r\n\x00") || strings.HasPrefix(branch, "-") {
		return "", errors.New("invalid worktree branch name")
	}
	target := strings.TrimSpace(spec.Path)
	if target == "" {
		target = fallbackDir
	}
	if target == "" || target == "~" {
		safeName := strings.NewReplacer("/", "-", "\\", "-", " ", "-").Replace(branch)
		target = filepath.Join(filepath.Dir(repo), filepath.Base(repo)+"-wt", safeName)
	} else {
		target = expandHomePath(target)
	}
	base := strings.TrimSpace(spec.Base)
	if base != "" && (strings.ContainsAny(base, " \t\r\n\x00") || strings.HasPrefix(base, "-")) {
		return "", errors.New("invalid worktree base ref")
	}

	mu := lockForRepo(repo)
	mu.Lock()
	defer mu.Unlock()

	// Idempotent reuse if target already contains a valid git worktree marker.
	if st, err := os.Stat(filepath.Join(target, ".git")); err == nil && (st.Mode().IsRegular() || st.IsDir()) {
		return target, nil
	}
	if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
		return "", fmt.Errorf("mkdir worktree parent: %w", err)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	// Check whether branch already exists in repo.
	branchExists := exec.CommandContext(ctx, "git", "-C", repo, "show-ref", "--verify", "--quiet", "refs/heads/"+branch).Run() == nil
	var args []string
	if branchExists {
		args = []string{"-C", repo, "worktree", "add", target, branch}
	} else {
		args = []string{"-C", repo, "worktree", "add", "-b", branch, target}
		if base != "" {
			args = append(args, base)
		}
	}
	cmd := exec.CommandContext(ctx, "git", args...)
	if out, err := cmd.CombinedOutput(); err != nil {
		return "", fmt.Errorf("git worktree add failed: %s (%w)", strings.TrimSpace(string(out)), err)
	}
	return target, nil
}

// ensureWorkspaceTrusted atomically registers absDir in the agent's native trust config
// so workspace-trust dialogs never block automated fleet launches.
func ensureWorkspaceTrusted(agent, rawDir string) error {
	absDir := expandHomePath(rawDir)
	if absDir == "" {
		return nil
	}
	a := strings.ToLower(strings.TrimSpace(agent))
	trustFileMu.Lock()
	defer trustFileMu.Unlock()

	switch {
	case a == "" || a == "agy" || strings.Contains(a, "antigravity"):
		appDir := strings.TrimSpace(os.Getenv("ANTIGRAVITY_APP_DATA_DIR"))
		if appDir == "" {
			home, err := os.UserHomeDir()
			if err != nil || home == "" {
				return nil
			}
			appDir = filepath.Join(home, ".gemini", "antigravity-cli")
		}
		return addAgyTrustedWorkspace(filepath.Join(appDir, "settings.json"), absDir)

	case a == "claude":
		home, err := os.UserHomeDir()
		if err != nil || home == "" {
			return nil
		}
		return addClaudeTrustedWorkspace(filepath.Join(home, ".claude.json"), absDir)
	}
	return nil
}

func atomicWriteJSONFile(path string, data []byte, perm os.FileMode) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".srv-trust-*.tmp")
	if err != nil {
		return err
	}
	tmpPath := tmp.Name()
	if _, err := tmp.Write(data); err != nil {
		_ = tmp.Close()
		_ = os.Remove(tmpPath)
		return err
	}
	if err := tmp.Close(); err != nil {
		_ = os.Remove(tmpPath)
		return err
	}
	_ = os.Chmod(tmpPath, perm)
	if err := os.Rename(tmpPath, path); err != nil {
		_ = os.Remove(tmpPath)
		return err
	}
	return nil
}

func addAgyTrustedWorkspace(settingsPath, absDir string) error {
	doc := map[string]any{}
	perm := os.FileMode(0o600)
	if st, err := os.Stat(settingsPath); err == nil {
		perm = st.Mode().Perm()
		raw, rErr := os.ReadFile(settingsPath)
		if rErr != nil {
			return rErr
		}
		if len(strings.TrimSpace(string(raw))) > 0 {
			if err := json.Unmarshal(raw, &doc); err != nil {
				return err
			}
		}
	}
	var list []string
	if rawList, ok := doc["trustedWorkspaces"].([]any); ok {
		for _, item := range rawList {
			if s, ok := item.(string); ok {
				if filepath.Clean(s) == absDir {
					return nil
				}
				list = append(list, s)
			}
		}
	}
	list = append(list, absDir)
	doc["trustedWorkspaces"] = list
	out, err := json.MarshalIndent(doc, "", "  ")
	if err != nil {
		return err
	}
	out = append(out, '\n')
	return atomicWriteJSONFile(settingsPath, out, perm)
}

func addClaudeTrustedWorkspace(claudeCfgPath, absDir string) error {
	doc := map[string]any{}
	perm := os.FileMode(0o600)
	if st, err := os.Stat(claudeCfgPath); err == nil {
		perm = st.Mode().Perm()
		raw, rErr := os.ReadFile(claudeCfgPath)
		if rErr != nil {
			return rErr
		}
		if len(strings.TrimSpace(string(raw))) > 0 {
			if err := json.Unmarshal(raw, &doc); err != nil {
				return err
			}
		}
	}
	projects, ok := doc["projects"].(map[string]any)
	if !ok || projects == nil {
		projects = map[string]any{}
	}
	proj, ok := projects[absDir].(map[string]any)
	if ok && proj["hasTrustDialogAccepted"] == true {
		return nil
	}
	if proj == nil {
		proj = map[string]any{}
	}
	proj["hasTrustDialogAccepted"] = true
	projects[absDir] = proj
	doc["projects"] = projects
	out, err := json.MarshalIndent(doc, "", "  ")
	if err != nil {
		return err
	}
	out = append(out, '\n')
	return atomicWriteJSONFile(claudeCfgPath, out, perm)
}

// attachAutoBootWatcher watches a newly spawned session event-driven via s.changed
// to auto-accept any fallback trust dialog and dispatch an initial prompt once READY appears.
func (s *session) attachAutoBootWatcher(autoTrust bool, pendingPrompt string) {
	deadline := time.NewTimer(30 * time.Second)
	defer deadline.Stop()

	trustSent := false
	promptSent := pendingPrompt == ""

	for !(promptSent && (!autoTrust || trustSent)) {
		info, _, ch := s.waitingAndStatus()
		if info.Exited {
			return
		}
		joined := strings.ToLower(strings.Join(info.Preview, "\n"))

		if autoTrust && !trustSent &&
			(strings.Contains(joined, "trust this folder") ||
				strings.Contains(joined, "do you trust") ||
				strings.Contains(joined, "yes, i trust") ||
				strings.Contains(joined, "trust workspace")) {
			_ = s.write(input{Type: "key", Text: "Enter"})
			trustSent = true
			if promptSent {
				return
			}
		}

		if !promptSent && isSessionReadyForPrompt(info) {
			if info.Shell || strings.EqualFold(info.Agent, "shell") {
				_ = s.write(input{Type: "fast_cmd", Text: pendingPrompt})
			} else {
				_ = s.writePromptAsync(pendingPrompt, "")
			}
			promptSent = true
			if !autoTrust || trustSent {
				return
			}
		}

		select {
		case <-s.done:
			return
		case <-deadline.C:
			return
		case <-ch:
		}
	}
}

func isSessionReadyForPrompt(info Info) bool {
	if info.Exited || info.Waiting {
		return false
	}
	for i := len(info.Preview) - 1; i >= 0; i-- {
		ln := strings.TrimSpace(info.Preview[i])
		if ln == "" {
			continue
		}
		low := strings.ToLower(ln)
		if strings.Contains(low, "ready |") || strings.Contains(low, "● ready") || strings.Contains(low, "ready ") {
			return true
		}
		if info.Shell || strings.EqualFold(info.Agent, "shell") {
			if strings.HasSuffix(ln, "$") || strings.HasSuffix(ln, "#") || strings.HasSuffix(ln, ">") || strings.HasSuffix(ln, "%") {
				return true
			}
		}
	}
	return false
}

// ExtractCompactSession converts live Info + optional transcript snapshot into a tiny structured summary.
func ExtractCompactSession(info Info, snap *transcriptSnapshot) sessionwire.CompactSession {
	cs := sessionwire.CompactSession{
		ID:     info.ID,
		Name:   info.Name,
		Agent:  info.Agent,
		Dir:    info.Dir,
		Worker: info.Worker,
		Model:  info.Model,
		Effort: info.Effort,
	}
	if info.Exited {
		cs.State = "exited"
	} else if info.Waiting {
		cs.State = "waiting"
	} else if snap != nil {
		if snap.busy {
			cs.State = "working"
		} else {
			cs.State = "ready"
		}
	}

	// Parse model, effort, ctx_pct, state, and last meaningful output line from preview tail.
	var barState string
	var barFallbackLine string
	for i := len(info.Preview) - 1; i >= 0; i-- {
		raw := strings.TrimSpace(info.Preview[i])
		if raw == "" {
			continue
		}
		isStatusBar := false
		if cs.CtxPct == nil {
			if m := ctxPctRegex.FindStringSubmatch(raw); len(m) == 3 {
				numStr := m[1]
				if numStr == "" {
					numStr = m[2]
				}
				if pct, err := strconv.Atoi(numStr); err == nil && pct >= 0 && pct <= 100 {
					cs.CtxPct = &pct
				}
			}
		}
		if m := agyBarRegex.FindStringSubmatch(raw); len(m) == 3 {
			isStatusBar = true
			if barFallbackLine == "" {
				barFallbackLine = raw
			}
			if barState == "" {
				barState = strings.ToUpper(m[1])
				modSpec := strings.TrimSpace(m[2])
				if modSpec != "" {
					if sub := effortParen.FindStringSubmatch(modSpec); len(sub) == 3 {
						if cs.Model == "" {
							cs.Model = strings.TrimSpace(sub[1])
						}
						if cs.Effort == "" {
							cs.Effort = strings.ToLower(sub[2])
						}
					} else if cs.Model == "" {
						cs.Model = modSpec
					}
				}
			}
		}
		if cs.LastLine == "" && !isStatusBar && !isDecorativeLine(raw) {
			ll := raw
			if len(ll) > 60 {
				ll = ll[:57] + "..."
			}
			cs.LastLine = ll
		}
	}
	if cs.LastLine == "" && barFallbackLine != "" {
		ll := barFallbackLine
		if len(ll) > 60 {
			ll = ll[:57] + "..."
		}
		cs.LastLine = ll
	}

	if cs.State == "" {
		switch barState {
		case "READY":
			cs.State = "ready"
		case "WAITING":
			cs.State = "waiting"
		case "WORKING", "THINKING", "RUNNING":
			cs.State = "working"
		default:
			if info.Shell || strings.EqualFold(info.Agent, "shell") {
				cs.State = "ready"
			} else if isSessionReadyForPrompt(info) {
				cs.State = "ready"
			} else {
				cs.State = "working"
			}
		}
	}
	return cs
}

func isDecorativeLine(s string) bool {
	for _, r := range s {
		switch r {
		case '-', '─', '═', '━', '▀', '▄', '█', '░', '▒', '▓', '│', '┃', '┌', '┐', '└', '┘', '╭', '╮', '╰', '╯', ' ', '\t':
			continue
		default:
			return false
		}
	}
	return true
}

func (s *server) compactSessionFor(p *session, v viewer) sessionwire.CompactSession {
	info := s.sessionInfo(p, v, true)
	var snap *transcriptSnapshot
	if !info.Exited && !info.Shell {
		if ts, ok := p.resolveTranscript(); ok {
			snap = ts
		}
	}
	return ExtractCompactSession(info, snap)
}

func (s *server) visibleCompactSessions(v viewer) []sessionwire.CompactSession {
	list := s.h.list()
	out := make([]sessionwire.CompactSession, 0, len(list))
	for _, entry := range list {
		if p := s.h.get(entry.ID); p != nil && s.visible(p, v) {
			out = append(out, s.compactSessionFor(p, v))
		}
	}
	return out
}

// FleetRequest is accepted by POST /api/sessions/fleet.
type FleetRequest struct {
	Sessions []Launch `json:"sessions"`
	Parallel *bool    `json:"parallel,omitempty"`
}

// FleetItemResult reports one spawned session in a fleet batch.
type FleetItemResult struct {
	Index            int    `json:"index"`
	SessionID        string `json:"session_id,omitempty"`
	Name             string `json:"name,omitempty"`
	Agent            string `json:"agent,omitempty"`
	Dir              string `json:"dir,omitempty"`
	Model            string `json:"model,omitempty"`
	Effort           string `json:"effort,omitempty"`
	AutoTrusted      bool   `json:"auto_trusted,omitempty"`
	PromptDispatched bool   `json:"prompt_dispatched,omitempty"`
	WorktreeCreated  bool   `json:"worktree_created,omitempty"`
	DurationMs       int64  `json:"duration_ms"`
	Error            string `json:"error,omitempty"`
}

// FleetResponse is returned by POST /api/sessions/fleet.
type FleetResponse struct {
	Spawned         int               `json:"spawned"`
	Failed          int               `json:"failed"`
	TotalDurationMs int64             `json:"total_duration_ms"`
	Results         []FleetItemResult `json:"results"`
}

func (s *server) startSingleForViewer(r *http.Request, l Launch, v viewer) (*session, error) {
	if l.Host == "" {
		l.Host = "local"
	}
	var desktop *desktopLaunch
	if v.policy != nil {
		if v.policy.ReadOnly {
			return nil, errors.New("Read-only access")
		}
		if l.Host != "local" {
			return nil, errors.New("Server forbidden by access policy")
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
			return nil, errors.New("Directory forbidden by access policy")
		}
		l.Dir = resolvedDir
		if l.Worktree != nil {
			return nil, errors.New("worktree creation forbidden by worker policy")
		}
		isShell, msg := v.policy.allowsLaunch(s.h.agents, l.Agent, l.Args)
		if msg != "" {
			return nil, errors.New(msg)
		}
		if len(l.Args) > 0 {
			desktop = &desktopLaunch{Launch: l, Args: l.Args, CreateDir: l.CreateDir}
		} else if isShell {
			l.Agent = "shell"
		}
		exitOnAgent := r.Header.Get("X-Srv-No-Fallback-Shell") == "1"
		return s.h.startPolicyOpts(l, desktop, v.id, !v.policy.AllowShell, exitOnAgent, true, v.policy.MaxSessions, v.policy.IsolatedAgents)
	}
	if len(l.Args) > 0 {
		desktop = &desktopLaunch{Launch: l, Args: l.Args, CreateDir: l.CreateDir}
	}
	exitOnAgent := r.Header.Get("X-Srv-No-Fallback-Shell") == "1"
	return s.h.startPolicyOpts(l, desktop, v.id, false, exitOnAgent, false, 0, nil)
}

func (s *server) handleSessionsFleet(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, 2<<20)
	var req FleetRequest
	if !decode(w, r, &req) {
		return
	}
	if len(req.Sessions) == 0 {
		http.Error(w, "sessions array must not be empty", http.StatusBadRequest)
		return
	}
	if len(req.Sessions) > maxFleetBatch {
		http.Error(w, "fleet batch exceeds 32 sessions limit", http.StatusBadRequest)
		return
	}
	parallel := true
	if req.Parallel != nil {
		parallel = *req.Parallel
	}

	t0 := time.Now()
	results := make([]FleetItemResult, len(req.Sessions))

	runOne := func(idx int, spec Launch) {
		itemStart := time.Now()
		if spec.Cols == 0 {
			spec.Cols = 120
		}
		if spec.Rows == 0 {
			spec.Rows = 40
		}
		sess, err := s.startSingleForViewer(r, spec, v)
		if err != nil {
			results[idx] = FleetItemResult{
				Index:      idx,
				Name:       spec.Name,
				Agent:      spec.Agent,
				Dir:        spec.Dir,
				Model:      spec.Model,
				Effort:     spec.Effort,
				DurationMs: time.Since(itemStart).Milliseconds(),
				Error:      err.Error(),
			}
			return
		}
		info := sess.status()
		results[idx] = FleetItemResult{
			Index:            idx,
			SessionID:        info.ID,
			Name:             info.Name,
			Agent:            info.Agent,
			Dir:              info.Dir,
			Model:            info.Model,
			Effort:           info.Effort,
			AutoTrusted:      spec.AutoTrust,
			PromptDispatched: spec.Prompt != "",
			WorktreeCreated:  spec.Worktree != nil,
			DurationMs:       time.Since(itemStart).Milliseconds(),
		}
	}

	if !parallel || len(req.Sessions) == 1 {
		for i, spec := range req.Sessions {
			runOne(i, spec)
		}
	} else {
		var wg sync.WaitGroup
		for i, spec := range req.Sessions {
			wg.Add(1)
			go func(idx int, sp Launch) {
				defer wg.Done()
				runOne(idx, sp)
			}(i, spec)
		}
		wg.Wait()
	}

	spawned, failed := 0, 0
	for _, rItem := range results {
		if rItem.Error != "" {
			failed++
		} else {
			spawned++
		}
	}
	if spawned > 0 {
		s.notifyEvents()
	}
	jsonOut(w, FleetResponse{
		Spawned:         spawned,
		Failed:          failed,
		TotalDurationMs: time.Since(t0).Milliseconds(),
		Results:         results,
	})
}

// AskBatchItem describes one target prompt inside POST /api/sessions/ask-batch.
type AskBatchItem struct {
	Session        string `json:"session"`
	Prompt         string `json:"prompt"`
	Wait           *bool  `json:"wait,omitempty"`
	TimeoutSec     int    `json:"timeout_sec,omitempty"`
	IdleMs         int    `json:"idle_ms,omitempty"`
	DoneMarker     string `json:"done_marker,omitempty"`
	IdempotencyKey string `json:"idempotency_key,omitempty"`
}

// AskBatchRequest is accepted by POST /api/sessions/ask-batch.
type AskBatchRequest struct {
	Prompts []AskBatchItem `json:"prompts"`
	Wait    *bool          `json:"wait,omitempty"`
	MaxHops int            `json:"max_hops,omitempty"`
	Hop     int            `json:"hop,omitempty"`
}

// AskBatchItemResult is one entry in AskBatchResponse.
type AskBatchItemResult struct {
	Index      int    `json:"index"`
	SessionID  string `json:"session_id,omitempty"`
	Name       string `json:"name,omitempty"`
	Status     string `json:"status,omitempty"`
	Source     string `json:"source,omitempty"`
	Reply      string `json:"reply,omitempty"`
	ElapsedMs  int64  `json:"elapsed_ms"`
	ElapsedUs  int64  `json:"elapsed_us"`
	Error      string `json:"error,omitempty"`
}

// AskBatchResponse is returned by POST /api/sessions/ask-batch.
type AskBatchResponse struct {
	Delivered       int                  `json:"delivered"`
	Failed          int                  `json:"failed"`
	TotalDurationUs int64                `json:"total_duration_us"`
	TotalDurationMs float64              `json:"total_duration_ms"`
	Results         []AskBatchItemResult `json:"results"`
}

func (s *server) resolveSessionLocal(selector string, v viewer) (*session, error) {
	sel := strings.TrimSpace(selector)
	if sel == "" {
		return nil, errors.New("session selector is required")
	}
	if p := s.h.get(sel); p != nil && s.visible(p, v) {
		return p, nil
	}
	low := strings.ToLower(sel)
	var prefixMatch, exactName, fuzzy []*session
	for _, entry := range s.h.list() {
		p := s.h.get(entry.ID)
		if p == nil || !s.visible(p, v) {
			continue
		}
		if strings.HasPrefix(strings.ToLower(entry.ID), low) {
			prefixMatch = append(prefixMatch, p)
		}
		if strings.EqualFold(strings.TrimSpace(entry.Name), sel) {
			exactName = append(exactName, p)
		} else if strings.Contains(strings.ToLower(entry.Name+" "+entry.Agent+" "+entry.Dir), low) {
			fuzzy = append(fuzzy, p)
		}
	}
	for _, list := range [][]*session{prefixMatch, exactName, fuzzy} {
		if len(list) == 1 {
			return list[0], nil
		}
	}
	return nil, fmt.Errorf("session %q not found", sel)
}

func (s *server) handleSessionsAskBatch(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, 4<<20)
	var req AskBatchRequest
	if !decode(w, r, &req) {
		return
	}
	if len(req.Prompts) == 0 {
		http.Error(w, "prompts array must not be empty", http.StatusBadRequest)
		return
	}
	if len(req.Prompts) > maxAskBatchItems {
		http.Error(w, "ask batch exceeds 32 prompts limit", http.StatusBadRequest)
		return
	}
	maxHops := req.MaxHops
	if maxHops <= 0 {
		maxHops = defaultMaxHops
	}
	if maxHops > hardMaxHops {
		maxHops = hardMaxHops
	}
	hop := max(parseHopHeader(r), req.Hop)
	if hop >= maxHops {
		http.Error(w, fmt.Sprintf("agent hop limit reached (hop %d >= max_hops %d)", hop, maxHops), http.StatusTooManyRequests)
		return
	}

	defaultWait := false
	if req.Wait != nil {
		defaultWait = *req.Wait
	}

	t0 := time.Now()
	results := make([]AskBatchItemResult, len(req.Prompts))
	var wg sync.WaitGroup
	for i, item := range req.Prompts {
		wg.Add(1)
		go func(idx int, it AskBatchItem) {
			defer wg.Done()
			itStart := time.Now()
			if it.Prompt == "" || len(it.Prompt) > maxAskPromptBytes || strings.ContainsAny(it.Prompt, "\x1b\x00") {
				results[idx] = AskBatchItemResult{Index: idx, Error: "invalid prompt text"}
				return
			}
			sess, err := s.resolveSessionLocal(it.Session, v)
			if err != nil {
				results[idx] = AskBatchItemResult{Index: idx, Error: err.Error()}
				return
			}
			if !s.writable(sess, v) {
				results[idx] = AskBatchItemResult{Index: idx, SessionID: sess.status().ID, Error: "session is read-only"}
				return
			}
			wait := defaultWait
			if it.Wait != nil {
				wait = *it.Wait
			}
			info := sess.status()
			if !wait {
				var wErr error
				if (info.Shell || strings.EqualFold(info.Agent, "shell")) && it.DoneMarker != "" && it.IdempotencyKey == "" {
					wErr = sess.writeOnce(input{Type: "fast_cmd", Text: it.Prompt}, "")
				} else {
					wErr = sess.writePromptAsync(it.Prompt, it.IdempotencyKey)
				}
				dur := time.Since(itStart)
				if wErr != nil {
					results[idx] = AskBatchItemResult{Index: idx, SessionID: info.ID, Name: info.Name, ElapsedMs: dur.Milliseconds(), ElapsedUs: dur.Microseconds(), Error: wErr.Error()}
					return
				}
				results[idx] = AskBatchItemResult{
					Index:     idx,
					SessionID: info.ID,
					Name:      info.Name,
					Status:    "sent",
					Source:    "async_pty",
					ElapsedMs: dur.Milliseconds(),
					ElapsedUs: dur.Microseconds(),
				}
				return
			}

			// Blocking ask path executed concurrently across all targets.
			askResp, askErr := s.executeAskSync(r.Context(), sess, AskRequest{
				Prompt:         it.Prompt,
				Wait:           &wait,
				TimeoutSec:     it.TimeoutSec,
				IdleMs:         it.IdleMs,
				DoneMarker:     it.DoneMarker,
				IdempotencyKey: it.IdempotencyKey,
				MaxHops:        maxHops,
				Hop:            hop,
			})
			dur := time.Since(itStart)
			if askErr != nil {
				results[idx] = AskBatchItemResult{Index: idx, SessionID: info.ID, Name: info.Name, ElapsedMs: dur.Milliseconds(), ElapsedUs: dur.Microseconds(), Error: askErr.Error()}
				return
			}
			results[idx] = AskBatchItemResult{
				Index:     idx,
				SessionID: askResp.ID,
				Name:      askResp.Name,
				Status:    askResp.Status,
				Source:    askResp.Source,
				Reply:     askResp.Reply,
				ElapsedMs: dur.Milliseconds(),
				ElapsedUs: dur.Microseconds(),
			}
		}(i, item)
	}
	wg.Wait()

	delivered, failed := 0, 0
	for _, res := range results {
		if res.Error != "" {
			failed++
		} else {
			delivered++
		}
	}
	totalDur := time.Since(t0)
	jsonOut(w, AskBatchResponse{
		Delivered:       delivered,
		Failed:          failed,
		TotalDurationUs: totalDur.Microseconds(),
		TotalDurationMs: float64(totalDur.Microseconds()) / 1000.0,
		Results:         results,
	})
}

// WaitRequest is accepted by POST /api/sessions/wait.
type WaitRequest struct {
	Sessions   []string `json:"sessions,omitempty"` // session IDs/prefixes/names; empty or ["*"] watches all visible sessions
	Mode       string   `json:"mode,omitempty"`     // "any" (default) or "all"
	States     []string `json:"states,omitempty"`   // target states, default ["ready", "waiting", "exited"]
	Marker     string   `json:"marker,omitempty"`   // optional output substring sentinel
	TimeoutSec int      `json:"timeout_sec,omitempty"`
}

// WaitResponse is returned by POST /api/sessions/wait.
type WaitResponse struct {
	Status    string                       `json:"status"` // "matched" | "timeout"
	Mode      string                       `json:"mode"`
	ElapsedMs int64                        `json:"elapsed_ms"`
	Matched   []sessionwire.CompactSession `json:"matched"`
	Pending   []sessionwire.CompactSession `json:"pending"`
}

func (s *server) handleSessionsWait(w http.ResponseWriter, r *http.Request, v viewer) {
	r.Body = http.MaxBytesReader(w, r.Body, 256<<10)
	var req WaitRequest
	if !decode(w, r, &req) {
		return
	}
	mode := strings.ToLower(strings.TrimSpace(req.Mode))
	if mode == "" {
		mode = "any"
	}
	if mode != "any" && mode != "all" {
		http.Error(w, `mode must be "any" or "all"`, http.StatusBadRequest)
		return
	}
	timeoutSec := req.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = defaultAskTimeout
	}
	if timeoutSec > maxAskTimeout {
		timeoutSec = maxAskTimeout
	}
	rc := http.NewResponseController(w)
	_ = rc.SetWriteDeadline(time.Now().Add(time.Duration(timeoutSec)*time.Second + 15*time.Second))

	targetStates := map[string]bool{}
	if len(req.States) == 0 && req.Marker == "" {
		targetStates["ready"] = true
		targetStates["waiting"] = true
		targetStates["exited"] = true
	} else {
		for _, st := range req.States {
			st = strings.ToLower(strings.TrimSpace(st))
			if st != "" {
				targetStates[st] = true
			}
		}
	}

	var watched []*session
	seen := map[string]bool{}
	watchAll := len(req.Sessions) == 0 || (len(req.Sessions) == 1 && strings.TrimSpace(req.Sessions[0]) == "*")
	if watchAll {
		for _, entry := range s.h.list() {
			if p := s.h.get(entry.ID); p != nil && s.visible(p, v) && entry.Name != "__srv_exec_runner__" {
				watched = append(watched, p)
			}
		}
	} else {
		for _, sel := range req.Sessions {
			p, err := s.resolveSessionLocal(sel, v)
			if err != nil {
				http.Error(w, err.Error(), http.StatusNotFound)
				return
			}
			id := p.status().ID
			if !seen[id] {
				seen[id] = true
				watched = append(watched, p)
			}
		}
	}
	if len(watched) == 0 {
		jsonOut(w, WaitResponse{Status: "matched", Mode: mode, Matched: []sessionwire.CompactSession{}, Pending: []sessionwire.CompactSession{}})
		return
	}

	startedAt := time.Now()
	evaluate := func() (matched, pending []sessionwire.CompactSession, done bool) {
		matched = make([]sessionwire.CompactSession, 0, len(watched))
		pending = make([]sessionwire.CompactSession, 0, len(watched))
		for _, p := range watched {
			cs := s.compactSessionFor(p, v)
			hit := false
			if req.Marker != "" {
				lines, _, _ := p.cleanLines(120)
				if strings.Contains(strings.Join(lines, "\n"), req.Marker) {
					hit = true
				}
			}
			if !hit && len(targetStates) > 0 && targetStates[cs.State] {
				hit = true
			}
			if hit {
				matched = append(matched, cs)
			} else {
				pending = append(pending, cs)
			}
		}
		if mode == "all" {
			return matched, pending, len(pending) == 0
		}
		return matched, pending, len(matched) > 0
	}

	if matched, pending, done := evaluate(); done {
		jsonOut(w, WaitResponse{
			Status:    "matched",
			Mode:      mode,
			ElapsedMs: time.Since(startedAt).Milliseconds(),
			Matched:   matched,
			Pending:   pending,
		})
		return
	}

	// Event-driven fan-in across every watched session's changed & done channels (zero busy-wait!).
	wakeCh := make(chan struct{}, 1)
	stopWatch := make(chan struct{})
	defer close(stopWatch)

	notifyWake := func() {
		select {
		case wakeCh <- struct{}{}:
		default:
		}
	}
	for _, p := range watched {
		go func(sess *session) {
			for {
				sess.mu.Lock()
				ch := sess.changed
				exited := sess.info.Exited
				sess.mu.Unlock()
				if exited {
					notifyWake()
					return
				}
				select {
				case <-stopWatch:
					return
				case <-sess.done:
					notifyWake()
					return
				case <-ch:
					notifyWake()
				}
			}
		}(p)
	}

	deadline := time.NewTimer(time.Duration(timeoutSec) * time.Second)
	defer deadline.Stop()
	// Lightweight transcript heartbeat (for JSONL completion events after PTY output stops).
	transcriptTick := time.NewTicker(200 * time.Millisecond)
	defer transcriptTick.Stop()

	for {
		select {
		case <-r.Context().Done():
			return
		case <-deadline.C:
			matched, pending, _ := evaluate()
			jsonOut(w, WaitResponse{
				Status:    "timeout",
				Mode:      mode,
				ElapsedMs: time.Since(startedAt).Milliseconds(),
				Matched:   matched,
				Pending:   pending,
			})
			return
		case <-wakeCh:
			if matched, pending, done := evaluate(); done {
				jsonOut(w, WaitResponse{
					Status:    "matched",
					Mode:      mode,
					ElapsedMs: time.Since(startedAt).Milliseconds(),
					Matched:   matched,
					Pending:   pending,
				})
				return
			}
		case <-transcriptTick.C:
			if matched, pending, done := evaluate(); done {
				jsonOut(w, WaitResponse{
					Status:    "matched",
					Mode:      mode,
					ElapsedMs: time.Since(startedAt).Milliseconds(),
					Matched:   matched,
					Pending:   pending,
				})
				return
			}
		}
	}
}
