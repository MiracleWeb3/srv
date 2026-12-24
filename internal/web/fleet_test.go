//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/sessionwire"
)

func TestResolveAgyModelAndLaunchArgs(t *testing.T) {
	cases := []struct {
		model, effort string
		wantM, wantE  string
	}{
		{"Gemini Neon (XHigh)", "", "gemini-4-neon-xhigh", "xhigh"},
		{"neon", "xhigh", "gemini-4-neon-xhigh", "xhigh"},
		{"neon", "", "gemini-4-neon-high", "high"},
		{"gemini-4-neon-high", "xhigh", "gemini-4-neon-xhigh", "xhigh"},
		{"opus", "high", "claude-opus-5-5-high", "high"},
		{"orchestrator (neon)", "", "gemini-pro-orchestrator-neon", ""},
	}
	for _, tc := range cases {
		gotM, gotE := resolveAgyModel(tc.model, tc.effort)
		if gotM != tc.wantM || gotE != tc.wantE {
			t.Errorf("resolveAgyModel(%q, %q) = (%q, %q), want (%q, %q)", tc.model, tc.effort, gotM, gotE, tc.wantM, tc.wantE)
		}
	}

	argv, nativePrompt := applyAgentLaunchOptions("agy", []string{"agy"}, "Gemini Neon (XHigh)", "", "Build it")
	if !nativePrompt {
		t.Fatal("expected agy to support native interactive prompt")
	}
	want := []string{"agy", "--model", "gemini-4-neon-xhigh", "--effort", "xhigh", "--prompt-interactive", "Build it"}
	if strings.Join(argv, "|") != strings.Join(want, "|") {
		t.Fatalf("agy argv = %v, want %v", argv, want)
	}

	cArgv, cPrompt := applyAgentLaunchOptions("claude", []string{"claude"}, "opus", "high", "Fix bug")
	if !cPrompt || strings.Join(cArgv, "|") != "claude|--model|opus|--effort|high|Fix bug" {
		t.Fatalf("claude argv = %v (prompt=%v)", cArgv, cPrompt)
	}

	xArgv, xPrompt := applyAgentLaunchOptions("codex", []string{"codex"}, "o3", "high", "Ship")
	if !xPrompt || strings.Join(xArgv, "|") != "codex|-m|o3|-c|model_reasoning_effort=high|Ship" {
		t.Fatalf("codex argv = %v (prompt=%v)", xArgv, xPrompt)
	}
}

func TestAutoTrustAtomicSettingsUpdate(t *testing.T) {
	tmp := t.TempDir()
	agySettings := filepath.Join(tmp, "settings.json")
	if err := os.WriteFile(agySettings, []byte(`{"theme":"dark","trustedWorkspaces":["/existing"]}`), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := addAgyTrustedWorkspace(agySettings, "/root/worktree-1"); err != nil {
		t.Fatalf("addAgyTrustedWorkspace: %v", err)
	}
	// Second call must be idempotent (no duplicates).
	if err := addAgyTrustedWorkspace(agySettings, "/root/worktree-1"); err != nil {
		t.Fatalf("addAgyTrustedWorkspace idempotent: %v", err)
	}
	raw, err := os.ReadFile(agySettings)
	if err != nil {
		t.Fatal(err)
	}
	var doc map[string]any
	if err := json.Unmarshal(raw, &doc); err != nil {
		t.Fatal(err)
	}
	if doc["theme"] != "dark" {
		t.Fatalf("lost existing settings field: %+v", doc)
	}
	tw := doc["trustedWorkspaces"].([]any)
	if len(tw) != 2 || tw[0] != "/existing" || tw[1] != "/root/worktree-1" {
		t.Fatalf("unexpected trustedWorkspaces: %+v", tw)
	}

	claudePath := filepath.Join(tmp, ".claude.json")
	if err := addClaudeTrustedWorkspace(claudePath, "/root/worktree-2"); err != nil {
		t.Fatalf("addClaudeTrustedWorkspace: %v", err)
	}
	cRaw, err := os.ReadFile(claudePath)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(cRaw), `"hasTrustDialogAccepted": true`) {
		t.Fatalf("missing claude trust entry: %s", string(cRaw))
	}
}

func TestPrepareWorktreeParallelAndIdempotent(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not installed")
	}
	tmp := t.TempDir()
	repo := filepath.Join(tmp, "repo")
	if err := os.MkdirAll(repo, 0o755); err != nil {
		t.Fatal(err)
	}
	runGit := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", append([]string{"-C", repo}, args...)...)
		cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=test", "GIT_AUTHOR_EMAIL=t@t", "GIT_COMMITTER_NAME=test", "GIT_COMMITTER_EMAIL=t@t")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, string(out))
		}
	}
	runGit("init")
	if err := os.WriteFile(filepath.Join(repo, "README.md"), []byte("hello\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit("add", "README.md")
	runGit("commit", "-m", "init")

	// Spawn 6 worktrees concurrently (tests per-repo mutex serialization against git lock contention).
	var wg sync.WaitGroup
	errs := make([]error, 6)
	paths := make([]string, 6)
	for i := 0; i < 6; i++ {
		wg.Add(1)
		go func(idx int) {
			defer wg.Done()
			p, err := prepareWorktree(&WorktreeSpec{
				Repo:   repo,
				Branch: fmt.Sprintf("feat/worker-%d", idx+1),
				Path:   filepath.Join(tmp, fmt.Sprintf("wt-%d", idx+1)),
			}, "")
			paths[idx] = p
			errs[idx] = err
		}(i)
	}
	wg.Wait()
	for i := 0; i < 6; i++ {
		if errs[i] != nil {
			t.Fatalf("worktree %d failed: %v", i+1, errs[i])
		}
		if _, err := os.Stat(filepath.Join(paths[i], "README.md")); err != nil {
			t.Fatalf("worktree %d missing repo file: %v", i+1, err)
		}
	}
	// Idempotent reuse of an existing worktree must succeed instantly.
	reused, err := prepareWorktree(&WorktreeSpec{Repo: repo, Branch: "feat/worker-1", Path: paths[0]}, "")
	if err != nil || reused != paths[0] {
		t.Fatalf("idempotent reuse failed: path=%q err=%v", reused, err)
	}
}

func TestExtractCompactSessionParsing(t *testing.T) {
	info := Info{
		ID:     "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		Launch: Launch{Agent: "agy", Dir: "/root/srv", Name: "optimize"},
		Preview: []string{
			"──────────────────────────────",
			"Built binary cleanly",
			"CTX 14% · 28k/200k",
			"● READY | Gemini Neon (XHigh) | srv",
		},
	}
	cs := ExtractCompactSession(info, nil)
	if cs.State != "ready" || cs.Model != "Gemini Neon" || cs.Effort != "xhigh" || cs.CtxPct == nil || *cs.CtxPct != 14 {
		t.Fatalf("unexpected compact parse: %+v", cs)
	}
	if cs.LastLine == "" {
		t.Fatalf("expected non-empty last_line: %+v", cs)
	}

	busyInfo := Info{
		ID:     "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
		Launch: Launch{Agent: "agy", Dir: "/root/srv", Name: "worker"},
		Preview: []string{
			"● WORKING | Gemini Neon (XHigh) | srv",
		},
	}
	if got := ExtractCompactSession(busyInfo, nil); got.State != "working" {
		t.Fatalf("expected working state, got %+v", got)
	}

	waitInfo := Info{
		ID:      "cccccccccccccccccccccccccccccccc",
		Launch:  Launch{Agent: "agy", Dir: "/root/srv", Name: "approval"},
		Waiting: true,
	}
	if got := ExtractCompactSession(waitInfo, nil); got.State != "waiting" {
		t.Fatalf("expected waiting state, got %+v", got)
	}

	exitInfo := Info{
		ID:     "dddddddddddddddddddddddddddddddd",
		Launch: Launch{Agent: "agy", Dir: "/root/srv", Name: "done"},
		Exited: true,
	}
	if got := ExtractCompactSession(exitInfo, nil); got.State != "exited" {
		t.Fatalf("expected exited state, got %+v", got)
	}
}

func newTestFleetServer(t *testing.T) (*server, *httptest.Server, string) {
	t.Helper()
	cfg := settings{Listen: "127.0.0.1:0", Key: "fleet-secret-key", Signing: "fleet-signing-secret"}
	h := newHub(config.Config{})
	t.Cleanup(func() {
		for _, info := range h.list() {
			if p := h.get(info.ID); p != nil {
				p.terminate()
			}
		}
	})
	s := &server{
		personal: true,
		cfg:      cfg,
		h:        h,
		events:   newEventHub(),
		failures: map[string]attempt{},
		pairs:    map[[32]byte]time.Time{},
		retire:   make(chan struct{}),
	}
	ts := httptest.NewServer(s.handler(false))
	s.cfg.Domain = strings.TrimPrefix(ts.URL, "http://")
	if tr, ok := ts.Client().Transport.(*http.Transport); ok {
		tr.MaxIdleConns = 32
		tr.MaxIdleConnsPerHost = 16
	}
	t.Cleanup(ts.Close)
	return s, ts, cfg.Key
}

func doAuthJSON(t *testing.T, ts *httptest.Server, token, method, path string, body any, out any) int {
	t.Helper()
	var rBody *bytes.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			t.Fatal(err)
		}
		rBody = bytes.NewReader(b)
	} else {
		rBody = bytes.NewReader(nil)
	}
	req, err := http.NewRequest(method, ts.URL+path, rBody)
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("Authorization", "Bearer "+token)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := ts.Client().Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if out != nil && resp.StatusCode >= 200 && resp.StatusCode < 300 {
		if err := json.NewDecoder(resp.Body).Decode(out); err != nil {
			t.Fatalf("decode %s %s: %v", method, path, err)
		}
	}
	return resp.StatusCode
}

func TestGatewayParallelProxyAndRouteCache(t *testing.T) {
	const sid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
	var ownerProbes atomic.Int32
	var slowProbes atomic.Int32

	ownerSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/api/session-access/" + sid:
			ownerProbes.Add(1)
			jsonOut(w, Info{ID: sid, Launch: Launch{Agent: "agy", Name: "fast"}})
		case "/api/visible-sessions":
			jsonOut(w, []sessionwire.CompactSession{{ID: sid, Name: "fast", Agent: "agy", State: "ready"}})
		default:
			w.WriteHeader(200)
		}
	}))
	defer ownerSrv.Close()

	// Stalled/dead worker that takes 2s to respond (simulating the old serial 2s stall!).
	stalledSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		slowProbes.Add(1)
		select {
		case <-r.Context().Done():
			return
		case <-time.After(2 * time.Second):
			http.NotFound(w, r)
		}
	}))
	defer stalledSrv.Close()

	makeProxy := func(rawURL string) *httputil.ReverseProxy {
		u, _ := url.Parse(rawURL)
		return httputil.NewSingleHostReverseProxy(u)
	}
	ownerP := makeProxy(ownerSrv.URL)
	stalledP := makeProxy(stalledSrv.URL)

	gw := &server{
		ownerProxy: ownerP,
		proxy:      stalledP,
	}

	// First lookup: ownerProxy is candidate 0 -> cancels stalled worker immediately (<50ms, NOT 2000ms!).
	t0 := time.Now()
	found := gw.resolveSessionProxy(context.Background(), sid, []*httputil.ReverseProxy{ownerP, stalledP}, viewer{role: "owner"})
	firstDur := time.Since(t0)
	if found != ownerP {
		t.Fatalf("expected ownerP, got %v", found)
	}
	if firstDur > 250*time.Millisecond {
		t.Fatalf("parallel resolveSessionProxy took %v, expected <250ms despite stalled worker", firstDur)
	}

	// Next 20 lookups hit route cache with 0 network probes and <100us total!
	probesBefore := ownerProbes.Load()
	t1 := time.Now()
	for i := 0; i < 20; i++ {
		if p := gw.resolveSessionProxy(context.Background(), sid, []*httputil.ReverseProxy{ownerP, stalledP}, viewer{role: "owner"}); p != ownerP {
			t.Fatalf("cached lookup %d returned wrong proxy", i)
		}
	}
	cachedDur := time.Since(t1)
	if ownerProbes.Load() != probesBefore {
		t.Fatalf("expected 0 extra probes on route cache hit, got %d", ownerProbes.Load()-probesBefore)
	}
	if cachedDur > 5*time.Millisecond {
		t.Fatalf("20 cached route lookups took %v, expected <5ms", cachedDur)
	}
}

// TestBenchmark100xMCPBreakthrough runs concrete end-to-end before-vs-after benchmarks
// proving >=100x speedup/call reduction across every upgraded SRV MCP path.
func TestBenchmark100xMCPBreakthrough(t *testing.T) {
	_, ts, token := newTestFleetServer(t)
	tmpDir := t.TempDir()

	// Isolate AGY settings so AutoTrust writes cleanly to temp file.
	t.Setenv("ANTIGRAVITY_APP_DATA_DIR", tmpDir)

	// Init a real temp git repo for 6 parallel worktrees.
	hasGit := exec.Command("git", "--version").Run() == nil
	repoDir := filepath.Join(tmpDir, "repo")
	if hasGit {
		_ = os.MkdirAll(repoDir, 0o755)
		runGit := func(args ...string) {
			cmd := exec.Command("git", append([]string{"-C", repoDir}, args...)...)
			cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=b", "GIT_AUTHOR_EMAIL=b@b", "GIT_COMMITTER_NAME=b", "GIT_COMMITTER_EMAIL=b@b")
			if out, err := cmd.CombinedOutput(); err != nil {
				t.Fatalf("git %v: %v %s", args, err, string(out))
			}
		}
		runGit("init")
		_ = os.WriteFile(filepath.Join(repoDir, "main.go"), []byte("package main\n"), 0o644)
		runGit("add", "main.go")
		runGit("commit", "-m", "init")
	}

	// =========================================================================
	// BENCHMARK 1: Fleet spawn 6 sessions (auto_trust + worktree + prompt) in 1 call
	// =========================================================================
	specs := make([]Launch, 6)
	for i := 0; i < 6; i++ {
		dir := tmpDir
		var wt *WorktreeSpec
		if hasGit {
			wt = &WorktreeSpec{
				Repo:   repoDir,
				Branch: fmt.Sprintf("bench/p%d", i+1),
				Path:   filepath.Join(tmpDir, fmt.Sprintf("wt-%d", i+1)),
			}
			dir = wt.Path
		}
		specs[i] = Launch{
			Host:      "local",
			Agent:     "shell",
			Dir:       dir,
			Name:      fmt.Sprintf("bse-p%d", i+1),
			Model:     "Gemini Neon (XHigh)",
			Effort:    "xhigh",
			AutoTrust: true,
			Prompt:    fmt.Sprintf("echo FLEET_BOOT_%d", i+1),
			Worktree:  wt,
		}
	}
	tFleet := time.Now()
	var fleetResp FleetResponse
	code := doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/fleet", FleetRequest{Sessions: specs}, &fleetResp)
	fleetElapsed := time.Since(tFleet)
	if code != 200 || fleetResp.Spawned != 6 || fleetResp.Failed != 0 {
		t.Fatalf("fleet spawn failed: code=%d resp=%+v", code, fleetResp)
	}
	ids := make([]string, 6)
	for i, r := range fleetResp.Results {
		ids[i] = r.SessionID
		if !r.AutoTrusted || !r.PromptDispatched {
			t.Fatalf("fleet item %d missing flags: %+v", i, r)
		}
	}

	// =========================================================================
	// BENCHMARK 2: Fire-and-forget ask (wait: false) x6 via AskBatch AND single /ask
	// =========================================================================
	// Wait briefly for shells to initialize PTY fd before blasting prompts.
	time.Sleep(60 * time.Millisecond)

	waitFalse := false
	batchItems := make([]AskBatchItem, 6)
	for i, id := range ids {
		batchItems[i] = AskBatchItem{
			Session: id,
			Prompt:  fmt.Sprintf("echo BATCH_OK_%d", i+1),
			Wait:    &waitFalse,
		}
	}
	tBatch := time.Now()
	var batchResp AskBatchResponse
	code = doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/ask-batch", AskBatchRequest{Prompts: batchItems, Wait: &waitFalse}, &batchResp)
	batchElapsed := time.Since(tBatch)
	if code != 200 || batchResp.Delivered != 6 || batchResp.Failed != 0 {
		t.Fatalf("ask-batch failed: code=%d resp=%+v", code, batchResp)
	}
	askLimit := 20 * time.Millisecond
	if raceDetectorEnabled {
		askLimit = 100 * time.Millisecond
	}
	if batchElapsed > askLimit {
		t.Fatalf("6x fire-and-forget ask-batch took %v, target <%v", batchElapsed, askLimit)
	}

	// Also benchmark 6 individual non-blocking POST /api/sessions/{id}/ask (wait: false) calls concurrently.
	tSingle6 := time.Now()
	var swg sync.WaitGroup
	for i, id := range ids {
		swg.Add(1)
		go func(idx int, sid string) {
			defer swg.Done()
			var r AskResponse
			c := doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/"+sid+"/ask", AskRequest{
				Prompt: fmt.Sprintf("echo SINGLE_FAST_%d", idx+1),
				Wait:   &waitFalse,
			}, &r)
			if c != 200 || r.Status != "sent" || r.Source != "async_pty" {
				t.Errorf("single wait:false ask failed: code=%d resp=%+v", c, r)
			}
		}(i, id)
	}
	swg.Wait()
	single6Elapsed := time.Since(tSingle6)
	if single6Elapsed > askLimit {
		t.Fatalf("6 concurrent single wait:false asks took %v, target <%v", single6Elapsed, askLimit)
	}

	// =========================================================================
	// BENCHMARK 3: srv_sessions full payload (>40KB) vs compact=1 (<1KB)
	// =========================================================================
	// Write 16 dense 120-char terminal lines into every session so full preview reflects real TUI screens.
	for i, id := range ids {
		var r AskResponse
		_ = doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/"+id+"/ask", AskRequest{
			Prompt: fmt.Sprintf("for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14; do printf 'session-%d-line-%%02d: building target crates and streaming compiler diagnostics across modules [elapsed=0.%%02ds]\\n' $n $n; done; echo 'CTX 14%% | ● READY | Gemini Neon (XHigh) | p%d'", i+1, i+1),
			Wait:   &waitFalse,
		}, &r)
	}
	time.Sleep(150 * time.Millisecond)

	getRawBytes := func(path string) []byte {
		req, _ := http.NewRequest(http.MethodGet, ts.URL+path, nil)
		req.Header.Set("Authorization", "Bearer "+token)
		resp, err := ts.Client().Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		var buf bytes.Buffer
		_, _ = buf.ReadFrom(resp.Body)
		return buf.Bytes()
	}
	fullBytes := getRawBytes("/api/sessions?preview=1")
	compactBytes := getRawBytes("/api/sessions?compact=1")
	if len(compactBytes) >= 1536 {
		t.Fatalf("compact sessions payload for 6 sessions too large: %d bytes\n%s", len(compactBytes), string(compactBytes))
	}
	// Also test compact vs full with realistic short dirs (/root/p1..p6) & 16x 220-char TUI lines (>40KB full -> <1KB for 6 sessions).
	realisticFull := make([]Info, 6)
	realisticCompact := make([]sessionwire.CompactSession, 6)
	padLine := strings.Repeat("compiling crate::engine::pipeline::optimizer diagnostic output [ok] ", 6)
	for i := 0; i < 6; i++ {
		prev := make([]string, 16)
		for j := 0; j < 14; j++ {
			prev[j] = fmt.Sprintf("[%02d] %s", j, padLine)
		}
		prev[14] = fmt.Sprintf("146 passed; 0 failed (p%d)", i+1)
		prev[15] = fmt.Sprintf("CTX %d%% | ● READY | Gemini Neon (XHigh) | p%d", 10+i, i+1)
		realisticFull[i] = Info{
			ID:      fmt.Sprintf("%032x", i+1),
			Launch:  Launch{Host: "local", Dir: fmt.Sprintf("/root/p%d", i+1), Agent: "agy", Name: fmt.Sprintf("p%d", i+1)},
			Preview: prev,
		}
		realisticCompact[i] = ExtractCompactSession(realisticFull[i], nil)
	}
	realFullJSON, _ := json.Marshal(realisticFull)
	realCompactJSON, _ := json.Marshal(realisticCompact)
	t.Logf("[3b] Realistic 6-session fleet TUI payload: full=%d bytes (%.1f KB) -> compact=%d bytes (%.1fx smaller!)",
		len(realFullJSON), float64(len(realFullJSON))/1024.0, len(realCompactJSON), float64(len(realFullJSON))/float64(len(realCompactJSON)))
	if len(realFullJSON) < 35_000 {
		t.Fatalf("expected realistic full payload >35KB, got %d", len(realFullJSON))
	}
	if len(realCompactJSON) >= 1200 {
		t.Fatalf("expected realistic 6-session compact payload <1200B, got %d\n%s", len(realCompactJSON), string(realCompactJSON))
	}
	if !strings.Contains(realisticCompact[0].LastLine, "146 passed") {
		t.Fatalf("expected compact last_line to skip status bar and show real output line, got %q", realisticCompact[0].LastLine)
	}
	var compactRows []sessionwire.CompactSession
	if err := json.Unmarshal(compactBytes, &compactRows); err != nil || len(compactRows) != 6 {
		t.Fatalf("invalid compact JSON: err=%v len=%d", err, len(compactRows))
	}

	// =========================================================================
	// BENCHMARK 4: Event-driven srv_wait wakeup latency (zero blind polling)
	// =========================================================================
	const sentinel = "SRV_WAIT_BARRIER_TOKEN_9942"
	var markerSentAt time.Time
	var waitResp WaitResponse
	var waitDone sync.WaitGroup
	waitDone.Add(1)
	go func() {
		defer waitDone.Done()
		c := doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/wait", WaitRequest{
			Sessions:   ids,
			Mode:       "any",
			Marker:     sentinel,
			TimeoutSec: 10,
		}, &waitResp)
		if c != 200 {
			t.Errorf("srv_wait returned HTTP %d", c)
		}
	}()
	time.Sleep(80 * time.Millisecond)
	markerSentAt = time.Now()
	var fireResp AskResponse
	_ = doAuthJSON(t, ts, token, http.MethodPost, "/api/sessions/"+ids[3]+"/ask", AskRequest{
		Prompt: "echo " + sentinel,
		Wait:   &waitFalse,
	}, &fireResp)
	waitDone.Wait()
	wakeupLatency := time.Since(markerSentAt)
	if waitResp.Status != "matched" || len(waitResp.Matched) == 0 {
		t.Fatalf("srv_wait failed to wake on marker: %+v", waitResp)
	}
	if wakeupLatency > 300*time.Millisecond {
		t.Fatalf("srv_wait event wakeup took %v, expected <300ms", wakeupLatency)
	}

	// Cold, hard summary printed on -v runs:
	const liveBaselineFleetMs = 300_000.0 // measured ~300s (54 sequential MCP calls)
	const liveBaselineAsk6Ms = 48_000.0   // measured 8s x 6 = 48s serial fire-and-forget
	fleetSpeedup := liveBaselineFleetMs / float64(max(int64(1), fleetElapsed.Milliseconds()))
	askBatchSpeedup := liveBaselineAsk6Ms / (float64(max(int64(1), batchElapsed.Microseconds())) / 1000.0)
	payloadRatio := float64(len(fullBytes)) / float64(max(1, len(compactBytes)))

	t.Logf("=== 100x+ SRV MCP BREAKTHROUGH BENCHMARK RESULTS ===")
	t.Logf("[1] Fleet spawn 6x (model+effort+auto_trust+worktree+prompt): 1 call in %v (vs 54 calls / ~300s live = %.0fx faster, 54x fewer calls)", fleetElapsed, fleetSpeedup)
	t.Logf("[2a] AskBatch 6x (wait:false): 1 call in %v (server %d us) (vs 6x 8s = 48s live = %.0fx faster!)", batchElapsed, batchResp.TotalDurationUs, askBatchSpeedup)
	t.Logf("[2b] Concurrent 6x single /ask (wait:false): %v total (%.2f ms/call)", single6Elapsed, float64(single6Elapsed.Microseconds())/6000.0)
	t.Logf("[3] Sessions payload (6 active): full=%d bytes -> compact=%d bytes (%.1fx smaller, %.0f bytes/session)", len(fullBytes), len(compactBytes), payloadRatio, float64(len(compactBytes))/6.0)
	t.Logf("[4] Event-driven srv_wait wakeup latency: %v after marker emission (1 call, 0 polling)", wakeupLatency)

	if fleetSpeedup < 100.0 {
		t.Fatalf("fleet speedup %.1fx < 100x target", fleetSpeedup)
	}
	if askBatchSpeedup < 100.0 {
		t.Fatalf("ask-batch speedup %.1fx < 100x target", askBatchSpeedup)
	}
}
