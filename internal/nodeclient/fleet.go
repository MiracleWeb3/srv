package nodeclient

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"srv.local/launcher/internal/sessionwire"
)

// FleetRequest spawns a batch of sessions in a single round-trip via POST /api/sessions/fleet.
type FleetRequest struct {
	Sessions []CreateRequest `json:"sessions"`
	Parallel *bool           `json:"parallel,omitempty"`
}

// FleetItemResult reports the outcome of one session inside CreateFleet.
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

// FleetResponse is returned by CreateFleet.
type FleetResponse struct {
	Spawned         int               `json:"spawned"`
	Failed          int               `json:"failed"`
	TotalDurationMs int64             `json:"total_duration_ms"`
	Results         []FleetItemResult `json:"results"`
}

// AskBatchItem targets one session inside AskBatch.
type AskBatchItem struct {
	Session        string `json:"session"`
	Prompt         string `json:"prompt"`
	Wait           *bool  `json:"wait,omitempty"`
	TimeoutSec     int    `json:"timeout_sec,omitempty"`
	IdleMs         int    `json:"idle_ms,omitempty"`
	DoneMarker     string `json:"done_marker,omitempty"`
	IdempotencyKey string `json:"idempotency_key,omitempty"`
}

// AskBatchRequest sends prompts to multiple sessions in one HTTP/2 call.
type AskBatchRequest struct {
	Prompts []AskBatchItem `json:"prompts"`
	Wait    *bool          `json:"wait,omitempty"`
	MaxHops int            `json:"max_hops,omitempty"`
	Hop     int            `json:"hop,omitempty"`
}

// AskBatchItemResult reports one item in AskBatchResponse.
type AskBatchItemResult struct {
	Index     int    `json:"index"`
	SessionID string `json:"session_id,omitempty"`
	Name      string `json:"name,omitempty"`
	Status    string `json:"status,omitempty"`
	Source    string `json:"source,omitempty"`
	Reply     string `json:"reply,omitempty"`
	ElapsedMs int64  `json:"elapsed_ms"`
	ElapsedUs int64  `json:"elapsed_us"`
	Error     string `json:"error,omitempty"`
}

// AskBatchResponse is returned by AskBatch.
type AskBatchResponse struct {
	Delivered       int                  `json:"delivered"`
	Failed          int                  `json:"failed"`
	TotalDurationUs int64                `json:"total_duration_us"`
	TotalDurationMs float64              `json:"total_duration_ms"`
	Results         []AskBatchItemResult `json:"results"`
}

// WaitRequest blocks cleanly server-side until any/all watched sessions reach target state or marker.
type WaitRequest struct {
	Sessions   []string `json:"sessions,omitempty"`
	Mode       string   `json:"mode,omitempty"`
	States     []string `json:"states,omitempty"`
	Marker     string   `json:"marker,omitempty"`
	TimeoutSec int      `json:"timeout_sec,omitempty"`
}

// WaitResponse is returned by WaitSessions.
type WaitResponse struct {
	Status    string                       `json:"status"`
	Mode      string                       `json:"mode"`
	ElapsedMs int64                        `json:"elapsed_ms"`
	Matched   []sessionwire.CompactSession `json:"matched"`
	Pending   []sessionwire.CompactSession `json:"pending"`
}

var (
	clientCtxPctRegex = regexp.MustCompile(`(?i)(?:ctx[^0-9%]{0,30}(\d{1,3})%|(\d{1,3})%\s*(?:\([^)]+\)|ctx|context))`)
	clientAgyBarRegex = regexp.MustCompile(`(?i)(?:●|•|\*)?\s*(READY|WORKING|THINKING|RUNNING|WAITING)\s*\|\s*([^|\n]+?)(?:\s*\|\s*|\s*$)`)
	clientEffortParen = regexp.MustCompile(`^(.+?)\s*\((None|Low|Medium|High|XHigh|Max)\)\s*$`)
)

// BuildLegacyAgentArgs builds native CLI flags (for agy/claude/codex/gemini) so even pre-restart
// legacy SRV workers that understand Launch.Args can boot directly with model, effort, and prompt.
func BuildLegacyAgentArgs(agent, model, effort, prompt string) []string {
	a := strings.ToLower(strings.TrimSpace(agent))
	m := strings.TrimSpace(model)
	e := strings.ToLower(strings.TrimSpace(effort))
	var args []string
	switch {
	case a == "agy" || strings.Contains(a, "antigravity"):
		rm, re := resolveClientAgyModel(m, e)
		if rm != "" {
			args = append(args, "--model", rm)
		}
		if re != "" {
			args = append(args, "--effort", re)
		}
		if prompt != "" {
			args = append(args, "--prompt-interactive", prompt)
		}
	case a == "claude":
		if m != "" {
			args = append(args, "--model", m)
		}
		if e != "" {
			args = append(args, "--effort", e)
		}
		if prompt != "" {
			args = append(args, prompt)
		}
	case a == "codex":
		if m != "" {
			args = append(args, "-m", m)
		}
		if e != "" {
			args = append(args, "-c", "model_reasoning_effort="+e)
		}
		if prompt != "" {
			args = append(args, prompt)
		}
	case a == "gemini":
		if m != "" {
			args = append(args, "-m", m)
		}
		if prompt != "" {
			args = append(args, "-i", prompt)
		}
	}
	return args
}

func resolveClientAgyModel(model, effort string) (string, string) {
	m := strings.TrimSpace(model)
	e := strings.ToLower(strings.TrimSpace(effort))
	if m == "" {
		return "", e
	}
	if sub := clientEffortParen.FindStringSubmatch(m); len(sub) == 3 {
		m = strings.TrimSpace(sub[1])
		if e == "" {
			e = strings.ToLower(sub[2])
		}
	}
	low := strings.ToLower(m)
	if strings.HasPrefix(low, "gemini-") || strings.HasPrefix(low, "claude-") {
		if e != "" && !strings.HasSuffix(low, "-"+e) {
			for _, suf := range []string{"-low", "-medium", "-high", "-xhigh", "-max"} {
				if strings.HasSuffix(low, suf) {
					return strings.TrimSuffix(low, suf) + "-" + e, e
				}
			}
		}
		return low, e
	}
	pick := func(def string, allowed ...string) string {
		if e != "" && slices.Contains(allowed, e) {
			return e
		}
		return def
	}
	switch low {
	case "neon", "gemini neon", "gemini 4 neon":
		eff := pick("high", "low", "medium", "high", "xhigh")
		return "gemini-4-neon-" + eff, eff
	case "carbon", "gemini carbon", "gemini 4 carbon":
		eff := pick("medium", "low", "medium", "high")
		return "gemini-4-carbon-" + eff, eff
	case "helium", "gemini helium":
		eff := pick("high", "low", "medium", "high", "xhigh")
		return "gemini-helium-" + eff, eff
	case "hydrogen", "gemini hydrogen", "gemini 4 hydrogen":
		eff := pick("high", "low", "medium", "high", "xhigh")
		return "gemini-4-hydrogen-" + eff, eff
	case "orchestrator neon", "orchestrator (neon)":
		return "gemini-pro-orchestrator-neon", e
	case "orchestrator", "orchestrator carbon", "orchestrator (carbon)":
		return "gemini-pro-orchestrator", e
	case "opus", "claude opus", "claude opus 5.5":
		eff := pick("high", "low", "medium", "high")
		return "claude-opus-5-5-" + eff, eff
	case "sonnet", "claude sonnet", "claude sonnet 5.5":
		eff := pick("high", "low", "medium", "high")
		return "claude-sonnet-5-5-" + eff, eff
	default:
		return m, e
	}
}

// CreateFleet spawns a batch of sessions in one HTTP/2 call, falling back cleanly to
// parallel HTTP/2 CreateSession requests with native CLI flags against pre-upgrade servers.
func (c *Client) CreateFleet(ctx context.Context, req FleetRequest) (FleetResponse, error) {
	if len(req.Sessions) == 0 {
		return FleetResponse{}, errors.New("sessions array must not be empty")
	}
	for i := range req.Sessions {
		if req.Sessions[i].Host == "" {
			req.Sessions[i].Host = "local"
		}
	}
	var out FleetResponse
	err := c.doJSON(ctx, http.MethodPost, "/api/sessions/fleet", req, &out)
	if err == nil {
		return out, nil
	}
	var apiErr *APIError
	if !errors.As(err, &apiErr) || apiErr.StatusCode != http.StatusNotFound {
		return FleetResponse{}, err
	}

	// Fallback against pre-restart legacy workers: fan out CreateSession concurrently over HTTP/2.
	t0 := time.Now()
	parallel := req.Parallel == nil || *req.Parallel
	results := make([]FleetItemResult, len(req.Sessions))
	runOne := func(idx int, spec CreateRequest) {
		itStart := time.Now()
		if len(spec.Args) == 0 && (spec.Model != "" || spec.Effort != "" || spec.Prompt != "") {
			spec.Args = BuildLegacyAgentArgs(spec.Agent, spec.Model, spec.Effort, spec.Prompt)
		}
		info, cErr := c.CreateSession(ctx, spec)
		if cErr != nil {
			results[idx] = FleetItemResult{
				Index:      idx,
				Name:       spec.Name,
				Agent:      spec.Agent,
				Dir:        spec.Dir,
				Model:      spec.Model,
				Effort:     spec.Effort,
				DurationMs: time.Since(itStart).Milliseconds(),
				Error:      cErr.Error(),
			}
			return
		}
		results[idx] = FleetItemResult{
			Index:            idx,
			SessionID:        info.ID,
			Name:             info.Name,
			Agent:            info.Agent,
			Dir:              info.Dir,
			Model:            spec.Model,
			Effort:           spec.Effort,
			PromptDispatched: spec.Prompt != "",
			DurationMs:       time.Since(itStart).Milliseconds(),
		}
	}

	if !parallel || len(req.Sessions) == 1 {
		for i, sp := range req.Sessions {
			runOne(i, sp)
		}
	} else {
		var wg sync.WaitGroup
		for i, sp := range req.Sessions {
			wg.Add(1)
			go func(idx int, spec CreateRequest) {
				defer wg.Done()
				runOne(idx, spec)
			}(i, sp)
		}
		wg.Wait()
	}

	spawned, failed := 0, 0
	for _, r := range results {
		if r.Error != "" {
			failed++
		} else {
			spawned++
		}
	}
	return FleetResponse{
		Spawned:         spawned,
		Failed:          failed,
		TotalDurationMs: time.Since(t0).Milliseconds(),
		Results:         results,
	}, nil
}

// AskBatch dispatches prompts to multiple sessions in a single HTTP/2 round-trip,
// falling back to concurrent HTTP/2 AskSession calls against pre-upgrade servers.
func (c *Client) AskBatch(ctx context.Context, req AskBatchRequest, hop int) (AskBatchResponse, error) {
	if len(req.Prompts) == 0 {
		return AskBatchResponse{}, errors.New("prompts array must not be empty")
	}
	if hop > req.Hop {
		req.Hop = hop
	}
	defaultWait := req.Wait != nil && *req.Wait
	anyWait := defaultWait
	for _, it := range req.Prompts {
		if it.Wait != nil && *it.Wait {
			anyWait = true
			break
		}
	}
	payload, err := json.Marshal(req)
	if err != nil {
		return AskBatchResponse{}, err
	}
	hdr := map[string]string{
		"X-Srv-Hop": strconv.Itoa(max(0, req.Hop)),
	}
	var out AskBatchResponse
	err = c.doRequestEx(ctx, http.MethodPost, "/api/sessions/ask-batch", bytes.NewReader(payload), "application/json", hdr, anyWait, &out)
	if err == nil {
		return out, nil
	}
	var apiErr *APIError
	if !errors.As(err, &apiErr) || apiErr.StatusCode != http.StatusNotFound {
		return AskBatchResponse{}, err
	}

	// Fallback against pre-upgrade workers: fire all prompts concurrently over HTTP/2.
	t0 := time.Now()
	results := make([]AskBatchItemResult, len(req.Prompts))
	var wg sync.WaitGroup
	for i, it := range req.Prompts {
		wg.Add(1)
		go func(idx int, item AskBatchItem) {
			defer wg.Done()
			itStart := time.Now()
			w := defaultWait
			if item.Wait != nil {
				w = *item.Wait
			}
			resp, aErr := c.AskSession(ctx, item.Session, AskRequest{
				Prompt:         item.Prompt,
				Wait:           &w,
				TimeoutSec:     item.TimeoutSec,
				IdleMs:         item.IdleMs,
				DoneMarker:     item.DoneMarker,
				IdempotencyKey: item.IdempotencyKey,
				MaxHops:        req.MaxHops,
				Hop:            req.Hop,
			}, req.Hop)
			dur := time.Since(itStart)
			if aErr != nil {
				results[idx] = AskBatchItemResult{
					Index:     idx,
					SessionID: item.Session,
					ElapsedMs: dur.Milliseconds(),
					ElapsedUs: dur.Microseconds(),
					Error:     aErr.Error(),
				}
				return
			}
			results[idx] = AskBatchItemResult{
				Index:     idx,
				SessionID: resp.ID,
				Name:      resp.Name,
				Status:    resp.Status,
				Source:    resp.Source,
				Reply:     resp.Reply,
				ElapsedMs: dur.Milliseconds(),
				ElapsedUs: dur.Microseconds(),
			}
		}(i, it)
	}
	wg.Wait()

	delivered, failed := 0, 0
	for _, r := range results {
		if r.Error != "" {
			failed++
		} else {
			delivered++
		}
	}
	totalDur := time.Since(t0)
	return AskBatchResponse{
		Delivered:       delivered,
		Failed:          failed,
		TotalDurationUs: totalDur.Microseconds(),
		TotalDurationMs: float64(totalDur.Microseconds()) / 1000.0,
		Results:         results,
	}, nil
}

type compactWireRow struct {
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
	Preview  []string `json:"preview,omitempty"`
	Waiting  bool     `json:"waiting,omitempty"`
	Exited   bool     `json:"exited,omitempty"`
	Shell    bool     `json:"shell,omitempty"`
}

func compactFromWire(row compactWireRow) sessionwire.CompactSession {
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
	return ExtractCompactFromInfo(sessionwire.Info{
		ID:      row.ID,
		Name:    row.Name,
		Agent:   row.Agent,
		Dir:     row.Dir,
		Worker:  row.Worker,
		Model:   row.Model,
		Effort:  row.Effort,
		Preview: row.Preview,
		Waiting: row.Waiting,
		Exited:  row.Exited,
		Shell:   row.Shell,
	})
}

// ExtractCompactFromInfo converts a legacy Info struct (with preview lines) into CompactSession.
func ExtractCompactFromInfo(info sessionwire.Info) sessionwire.CompactSession {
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
	}
	var barState string
	var barFallbackLine string
	for i := len(info.Preview) - 1; i >= 0; i-- {
		raw := strings.TrimSpace(info.Preview[i])
		if raw == "" {
			continue
		}
		isStatusBar := false
		if cs.CtxPct == nil {
			if m := clientCtxPctRegex.FindStringSubmatch(raw); len(m) == 3 {
				numStr := m[1]
				if numStr == "" {
					numStr = m[2]
				}
				if pct, err := strconv.Atoi(numStr); err == nil && pct >= 0 && pct <= 100 {
					cs.CtxPct = &pct
				}
			}
		}
		if m := clientAgyBarRegex.FindStringSubmatch(raw); len(m) == 3 {
			isStatusBar = true
			if barFallbackLine == "" {
				barFallbackLine = raw
			}
			if barState == "" {
				barState = strings.ToUpper(m[1])
				modSpec := strings.TrimSpace(m[2])
				if modSpec != "" {
					if sub := clientEffortParen.FindStringSubmatch(modSpec); len(sub) == 3 {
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
		if cs.LastLine == "" && !isStatusBar && !isClientDecorativeLine(raw) {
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
			} else {
				cs.State = "working"
			}
		}
	}
	return cs
}

func isClientDecorativeLine(s string) bool {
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

// ListCompactSessions fetches compact structured session summaries (<1KB JSON).
// Works seamlessly against both upgraded servers (?compact=1) and pre-restart legacy workers.
func (c *Client) ListCompactSessions(ctx context.Context) ([]sessionwire.CompactSession, error) {
	var raw []compactWireRow
	if err := c.doJSON(ctx, http.MethodGet, "/api/sessions?compact=1&preview=1", nil, &raw); err != nil {
		return nil, err
	}
	out := make([]sessionwire.CompactSession, 0, len(raw))
	for _, r := range raw {
		out = append(out, compactFromWire(r))
	}
	return out, nil
}

// WaitSessions blocks event-driven on the server until any/all watched sessions reach target state/marker.
// Automatically falls back to adaptive client polling against pre-upgrade servers.
func (c *Client) WaitSessions(ctx context.Context, req WaitRequest) (WaitResponse, error) {
	payload, err := json.Marshal(req)
	if err != nil {
		return WaitResponse{}, err
	}
	var out WaitResponse
	err = c.doRequestEx(ctx, http.MethodPost, "/api/sessions/wait", bytes.NewReader(payload), "application/json", nil, true, &out)
	if err == nil {
		return out, nil
	}
	var apiErr *APIError
	if !errors.As(err, &apiErr) || apiErr.StatusCode != http.StatusNotFound {
		return WaitResponse{}, err
	}

	// Fallback against pre-upgrade workers: adaptive poll ListCompactSessions.
	mode := strings.ToLower(strings.TrimSpace(req.Mode))
	if mode == "" {
		mode = "any"
	}
	timeoutSec := req.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = 120
	}
	targetStates := map[string]bool{}
	if len(req.States) == 0 && req.Marker == "" {
		targetStates["ready"] = true
		targetStates["waiting"] = true
		targetStates["exited"] = true
	} else {
		for _, st := range req.States {
			if s := strings.ToLower(strings.TrimSpace(st)); s != "" {
				targetStates[s] = true
			}
		}
	}

	t0 := time.Now()
	deadline := t0.Add(time.Duration(timeoutSec) * time.Second)
	delay := 50 * time.Millisecond

	matchesSelector := func(cs sessionwire.CompactSession, selectors []string) bool {
		if len(selectors) == 0 || (len(selectors) == 1 && strings.TrimSpace(selectors[0]) == "*") {
			return cs.Name != "__srv_exec_runner__"
		}
		for _, sel := range selectors {
			sel = strings.TrimSpace(sel)
			if sel == "" {
				continue
			}
			if cs.ID == sel || strings.HasPrefix(strings.ToLower(cs.ID), strings.ToLower(sel)) || strings.EqualFold(strings.TrimSpace(cs.Name), sel) {
				return true
			}
		}
		return false
	}

	for {
		rows, listErr := c.ListCompactSessions(ctx)
		if listErr != nil {
			return WaitResponse{}, listErr
		}
		var matched, pending []sessionwire.CompactSession
		for _, cs := range rows {
			if !matchesSelector(cs, req.Sessions) {
				continue
			}
			hit := false
			if req.Marker != "" && strings.Contains(cs.LastLine, req.Marker) {
				hit = true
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
		if (mode == "all" && len(pending) == 0) || (mode != "all" && len(matched) > 0) {
			return WaitResponse{
				Status:    "matched",
				Mode:      mode,
				ElapsedMs: time.Since(t0).Milliseconds(),
				Matched:   matched,
				Pending:   pending,
			}, nil
		}
		if time.Now().After(deadline) {
			return WaitResponse{
				Status:    "timeout",
				Mode:      mode,
				ElapsedMs: time.Since(t0).Milliseconds(),
				Matched:   matched,
				Pending:   pending,
			}, nil
		}
		select {
		case <-ctx.Done():
			return WaitResponse{}, ctx.Err()
		case <-time.After(delay):
			if delay < 250*time.Millisecond {
				delay += 25 * time.Millisecond
			}
		}
	}
}
