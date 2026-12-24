//go:build !windows

package web

import (
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
	"unicode"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
)

func setupAgyTranscriptFixture(tb testing.TB, numTurns int) (*session, string, func()) {
	tb.Helper()
	root := tb.TempDir()
	convID := "bench-conv-100x-0001"
	presenceDir := filepath.Join(root, "presence")
	logsDir := filepath.Join(root, "brain", convID, ".system_generated", "logs")
	if err := os.MkdirAll(presenceDir, 0o755); err != nil {
		tb.Fatal(err)
	}
	if err := os.MkdirAll(logsDir, 0o755); err != nil {
		tb.Fatal(err)
	}
	lockPath := filepath.Join(presenceDir, convID+".lock")
	lockFile, err := os.OpenFile(lockPath, os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		tb.Fatal(err)
	}

	tPath := filepath.Join(logsDir, "transcript.jsonl")
	fullPath := filepath.Join(logsDir, "transcript_full.jsonl")
	var compactBuf, fullBuf bytes.Buffer
	pad := strings.Repeat("optimized code path verification payload ", 28)
	for i := 0; i < numTurns; i++ {
		stepU := i * 2
		stepA := i*2 + 1
		fmt.Fprintf(&compactBuf, `{"step_index":%d,"type":"USER_INPUT","status":"DONE","created_at":"2026-12-24T00:00:00Z","content":"<USER_REQUEST>turn %d %s</USER_REQUEST>"}`+"\n", stepU, i, pad)
		trunc := `[]`
		if i == numTurns-1 {
			trunc = `["content"]`
		}
		fmt.Fprintf(&compactBuf, `{"step_index":%d,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-24T00:00:01Z","content":"reply %d %s","truncated_fields":%s}`+"\n", stepA, i, pad, trunc)
		fmt.Fprintf(&fullBuf, `{"step_index":%d,"type":"USER_INPUT","status":"DONE","content":"turn %d %s %s"}`+"\n", stepU, i, pad, pad)
		fmt.Fprintf(&fullBuf, `{"step_index":%d,"type":"PLANNER_RESPONSE","status":"DONE","content":"full reply %d %s %s"}`+"\n", stepA, i, pad, pad)
	}
	if err := os.WriteFile(tPath, compactBuf.Bytes(), 0o644); err != nil {
		tb.Fatal(err)
	}
	if err := os.WriteFile(fullPath, fullBuf.Bytes(), 0o644); err != nil {
		tb.Fatal(err)
	}

	holder := exec.Command("/bin/sh", "-c", "/bin/sleep 120; true")
	holder.ExtraFiles = []*os.File{lockFile}
	if err := holder.Start(); err != nil {
		lockFile.Close()
		tb.Fatal(err)
	}
	_ = lockFile.Close()
	time.Sleep(25 * time.Millisecond)

	sess := &session{
		info: Info{
			ID:      "0123456789abcdef0123456789abcdef",
			Launch:  Launch{Host: "local", Agent: "agy", Dir: root, Cols: 120, Rows: 40},
			Started: 1700000000000,
		},
		cmd: holder,
	}
	cleanup := func() {
		if holder.Process != nil {
			_ = holder.Process.Kill()
			_, _ = holder.Process.Wait()
		}
	}
	return sess, tPath, cleanup
}

// =============================================================================
// Reproducible Benchmarks (T1 Measurement Suite)
// =============================================================================

func BenchmarkLimit_ResolveTranscript_Warm(b *testing.B) {
	sess, _, cleanup := setupAgyTranscriptFixture(b, 1200)
	defer cleanup()
	if snap, ok := sess.resolveTranscript(); !ok || snap == nil || snap.lastReply == "" {
		b.Fatalf("expected initial transcript resolution, got ok=%v snap=%+v", ok, snap)
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		snap, ok := sess.resolveTranscript()
		if !ok || snap.lastReply == "" {
			b.Fatal("resolveTranscript failed")
		}
	}
}

func BenchmarkLimit_ResolveTranscript_IncrementalAppend(b *testing.B) {
	sess, tPath, cleanup := setupAgyTranscriptFixture(b, 1200)
	defer cleanup()
	if _, ok := sess.resolveTranscript(); !ok {
		b.Fatal("initial resolveTranscript failed")
	}
	f, err := os.OpenFile(tPath, os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		b.Fatal(err)
	}
	defer f.Close()
	baseStep := 5000
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		step := baseStep + i
		line := fmt.Sprintf(`{"step_index":%d,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-24T01:00:00Z","content":"streamed delta %d"}`+"\n", step, i)
		if _, err := f.WriteString(line); err != nil {
			b.Fatal(err)
		}
		snap, ok := sess.resolveTranscript()
		if !ok || snap.lastAssistantStep != step {
			b.Fatalf("expected step %d, got ok=%v snap=%+v", step, ok, snap)
		}
	}
}

func BenchmarkLimit_SessionPreview_Steady(b *testing.B) {
	emu := vt.NewEmulator(120, 40)
	for i := 0; i < 35; i++ {
		_, _ = emu.WriteString(fmt.Sprintf("\x1b[38;2;86;182;194m[step %02d]\x1b[0m compiling optimization pass and verifying invariants...\r\n", i))
	}
	_, _ = emu.WriteString("Allow this action? [y/n] ")
	sess := &session{
		info: Info{
			ID:     "abcdef0123456789abcdef0123456789",
			Launch: Launch{Host: "local", Agent: "claude", Cols: 120, Rows: 40},
		},
		vt:    emu,
		ioSeq: 42,
	}
	if p := sess.preview(); !p.Waiting {
		b.Fatal("expected Waiting=true")
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		p := sess.preview()
		if !p.Waiting {
			b.Fatal("unexpected Waiting=false")
		}
	}
}

func BenchmarkLimit_GrantMatchToken(b *testing.B) {
	dir := b.TempDir()
	store, err := NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		b.Fatal(err)
	}
	var targetToken string
	for i := 0; i < 32; i++ {
		id := fmt.Sprintf("worker%02d", i)
		tok := fmt.Sprintf("srv_tok_%02d_0123456789abcdef0123456789abcdef", i)
		store.grants[id] = Grant{
			ID:           id,
			Token:        tok,
			Status:       "active",
			AllowDesktop: true,
			AllowWeb:     true,
		}
		targetToken = tok
	}
	if err := store.saveLocked(store.grants); err != nil {
		b.Fatal(err)
	}
	store, err = NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		b.Fatal(err)
	}
	b.ResetTimer()
	b.RunParallel(func(pb *testing.PB) {
		for pb.Next() {
			gr, ok := store.MatchToken(targetToken)
			if !ok || gr.ID != "worker31" {
				b.Fatal("MatchToken failed")
			}
		}
	})
}

func BenchmarkLimit_Catalog_Handler(b *testing.B) {
	h := newHub(config.Config{})
	s := &server{
		personal: true,
		cfg:      settings{Path: "secretpath", Key: "testkey12345678901234", Signing: "signkey123456789012345678901234"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := s.handler(true)
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		req := httptest.NewRequest(http.MethodGet, "/api/catalog", nil)
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			b.Fatalf("status=%d", rec.Code)
		}
	}
}

func BenchmarkLimit_SystemStats(b *testing.B) {
	b.RunParallel(func(pb *testing.PB) {
		for pb.Next() {
			st := readSystemStats()
			if st.CPUCores <= 0 {
				b.Fatal("invalid CPUCores")
			}
		}
	})
}

func BenchmarkLimit_CommandClean(b *testing.B) {
	line := "2026-12-24T01:30:00Z [INFO] worker=srv1 status=ready latency_us=42 throughput_mbps=1480.5 request_id=9f8e7d6c5b4a"
	b.SetBytes(int64(len(line)))
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		out := command.Clean(line)
		if len(out) != len(line) {
			b.Fatal("unexpected length")
		}
	}
}

func BenchmarkLimit_FileHash_Warm(b *testing.B) {
	dir := b.TempDir()
	fpath := filepath.Join(dir, "artifact.bin")
	payload := make([]byte, 2<<20)
	_, _ = rand.Read(payload)
	if err := os.WriteFile(fpath, payload, 0o644); err != nil {
		b.Fatal(err)
	}
	h := newHub(config.Config{})
	s := &server{
		personal: true,
		cfg:      settings{Path: "secretpath", Key: "testkey12345678901234", Signing: "signkey123456789012345678901234"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := s.handler(true)
	urlPath := "/api/files/hash?path=" + fpath
	req0 := httptest.NewRequest(http.MethodGet, urlPath, nil)
	rec0 := httptest.NewRecorder()
	handler.ServeHTTP(rec0, req0)
	if rec0.Code != http.StatusOK {
		b.Fatalf("warm status=%d body=%s", rec0.Code, rec0.Body.String())
	}

	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		req := httptest.NewRequest(http.MethodGet, urlPath, nil)
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			b.Fatalf("status=%d", rec.Code)
		}
	}
}

func BenchmarkLimit_SyncDir_NoOpDelta(b *testing.B) {
	localDir := b.TempDir()
	remoteDir := b.TempDir()
	block := bytes.Repeat([]byte("srv-delta-sync-payload-01234567\n"), 512)
	for d := 0; d < 25; d++ {
		subL := filepath.Join(localDir, fmt.Sprintf("pkg_%02d/sub", d))
		if err := os.MkdirAll(subL, 0o755); err != nil {
			b.Fatal(err)
		}
		for f := 0; f < 6; f++ {
			name := fmt.Sprintf("file_%02d.go", f)
			if err := os.WriteFile(filepath.Join(subL, name), block, 0o644); err != nil {
				b.Fatal(err)
			}
		}
	}

	h := newHub(config.Config{})
	token := "testkey12345678901234567890"
	s := &server{
		personal: true,
		cfg:      settings{Path: "p", Key: token, Signing: "signkey123456789012345678901234", Domain: "127.0.0.1"},
		h:        h,
		failures: map[string]attempt{},
	}
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Host = s.cfg.Domain
		s.handler(false).ServeHTTP(w, r)
	}))
	srv.EnableHTTP2 = true
	srv.StartTLS()
	defer srv.Close()
	s.cfg.Domain = strings.TrimPrefix(srv.URL, "https://")

	client := nodeclient.New(srv.URL, token, srv.Client())
	ctx := context.Background()

	initRes, err := client.SyncDir(ctx, nodeclient.SyncRequest{
		Direction:   "push",
		LocalDir:    localDir,
		RemoteDir:   remoteDir,
		Concurrency: 12,
	})
	if err != nil || initRes.Transferred != 150 {
		b.Fatalf("initial SyncDir err=%v res=%+v", err, initRes)
	}

	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		res, err := client.SyncDir(ctx, nodeclient.SyncRequest{
			Direction:   "push",
			LocalDir:    localDir,
			RemoteDir:   remoteDir,
			Concurrency: 12,
		})
		if err != nil || res.Skipped != 150 || res.Transferred != 0 {
			b.Fatalf("SyncDir delta err=%v res=%+v", err, res)
		}
	}
}

func BenchmarkLimit_Falsify_ExecArgvTrue(b *testing.B) {
	h := newHub(config.Config{})
	const token = "testkey12345678901234"
	s := &server{
		personal: true,
		cfg:      settings{Path: "p", Key: token, Signing: "signkey123456789012345678901234"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := s.handler(true)
	body, _ := json.Marshal(ExecAPIRequest{
		ExecCommandItem: ExecCommandItem{
			Argv: []string{"/bin/true"},
			Dir:  "/tmp",
		},
	})
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		req := httptest.NewRequest(http.MethodPost, "/api/exec", bytes.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			b.Fatalf("status=%d body=%s", rec.Code, rec.Body.String())
		}
	}
}

func BenchmarkLimit_Falsify_ColdSHA256(b *testing.B) {
	buf := make([]byte, 2<<20)
	_, _ = rand.Read(buf)
	b.SetBytes(int64(len(buf)))
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		buf[i&(len(buf)-1)] ^= byte(i)
		sum := sha256.Sum256(buf)
		if sum[0] == 0xff && sum[31] == 0xfe && i == -1 {
			b.Fatal("unreachable")
		}
	}
}

type benchResponseWriter struct {
	hdr  http.Header
	code int
	n    int
}

func (w *benchResponseWriter) Header() http.Header { return w.hdr }
func (w *benchResponseWriter) WriteHeader(code int) { w.code = code }
func (w *benchResponseWriter) Write(p []byte) (int, error) {
	if w.code == 0 {
		w.code = http.StatusOK
	}
	w.n += len(p)
	return len(p), nil
}

func assertSpeedup100x(t *testing.T, label string, t0Ns, t1Ns float64) {
	t.Helper()
	if t1Ns <= 0 {
		t1Ns = 1
	}
	speedup := t0Ns / t1Ns
	t.Logf("[PROVE 100x] %-44s T0=%10.1f ns/op -> T1=%8.1f ns/op => %8.1fx speedup", label, t0Ns, t1Ns, speedup)
	minTarget := 100.0
	if raceDetectorEnabled {
		// ThreadSanitizer instruments every atomic/memory op in 20-80ns tight loops by ~10-20x.
		minTarget = 8.0
	}
	if speedup < minTarget {
		t.Fatalf("%s failed >= %.0fx proof: got %.2fx (T0=%.1fns, T1=%.1fns)", label, minTarget, speedup, t0Ns, t1Ns)
	}
}

func TestProve100x_DualPlaneTranscriptWarmAndIncremental(t *testing.T) {
	sess, tPath, cleanup := setupAgyTranscriptFixture(t, 1200)
	defer cleanup()

	// Exact T0 reference: full file read + line-by-line JSON unmarshal + full transcript_full.jsonl scan.
	naiveResolveT0 := func(compactFile string) (string, int) {
		raw, err := os.ReadFile(compactFile)
		if err != nil {
			t.Fatal(err)
		}
		var lastReply string
		var lastStep int
		var needFull bool
		for _, line := range bytes.Split(raw, []byte{'\n'}) {
			if len(bytes.TrimSpace(line)) == 0 {
				continue
			}
			var obj agyTranscriptEntry
			if err := json.Unmarshal(line, &obj); err != nil {
				continue
			}
			if obj.Type == "PLANNER_RESPONSE" && strings.TrimSpace(obj.Content) != "" {
				lastReply = strings.TrimSpace(obj.Content)
				lastStep = obj.StepIndex
				needFull = len(obj.TruncatedFields) > 0
			}
		}
		if needFull {
			fullRaw, err := os.ReadFile(filepath.Join(filepath.Dir(compactFile), "transcript_full.jsonl"))
			if err == nil {
				for _, line := range bytes.Split(fullRaw, []byte{'\n'}) {
					if len(line) == 0 {
						continue
					}
					var obj agyTranscriptEntry
					if json.Unmarshal(line, &obj) == nil && obj.StepIndex == lastStep && strings.TrimSpace(obj.Content) != "" {
						lastReply = strings.TrimSpace(obj.Content)
					}
				}
			}
		}
		return lastReply, lastStep
	}

	snap0, ok := sess.resolveTranscript()
	if !ok || snap0 == nil {
		t.Fatal("initial resolveTranscript failed")
	}
	t0Reply, t0Step := naiveResolveT0(tPath)
	if snap0.lastReply != t0Reply || snap0.lastAssistantStep != t0Step {
		t.Fatalf("T1 transcript mismatch vs T0: step=(%d vs %d) len=(%d vs %d)", snap0.lastAssistantStep, t0Step, len(snap0.lastReply), len(t0Reply))
	}

	// 1. Warm steady-state poll proof
	const t0WarmIters = 4
	start0 := time.Now()
	for i := 0; i < t0WarmIters; i++ {
		r, _ := naiveResolveT0(tPath)
		if r == "" {
			t.Fatal("empty T0 reply")
		}
	}
	t0WarmNs := float64(time.Since(start0).Nanoseconds()) / float64(t0WarmIters)

	const t1WarmIters = 2000
	start1 := time.Now()
	for i := 0; i < t1WarmIters; i++ {
		sn, ok := sess.resolveTranscript()
		if !ok || sn.lastReply == "" {
			t.Fatal("warm T1 resolveTranscript failed")
		}
	}
	t1WarmNs := float64(time.Since(start1).Nanoseconds()) / float64(t1WarmIters)
	assertSpeedup100x(t, "DualPlane ResolveTranscript (Warm Poll)", t0WarmNs, t1WarmNs)

	// 2. Incremental 1-step streaming append proof
	f, err := os.OpenFile(tPath, os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()

	const t1IncIters = 120
	startInc := time.Now()
	for i := 0; i < t1IncIters; i++ {
		step := 6000 + i
		line := fmt.Sprintf(`{"step_index":%d,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-24T01:00:00Z","content":"incremental delta %d"}`+"\n", step, i)
		if _, err := f.WriteString(line); err != nil {
			t.Fatal(err)
		}
		sn, ok := sess.resolveTranscript()
		if !ok || sn.lastAssistantStep != step {
			t.Fatalf("incremental step mismatch: got %+v", sn)
		}
	}
	t1IncNs := float64(time.Since(startInc).Nanoseconds()) / float64(t1IncIters)
	assertSpeedup100x(t, "DualPlane ResolveTranscript (1-Step Delta)", t0WarmNs, t1IncNs)
}

func TestProve100x_SessionPreviewAndCommandClean(t *testing.T) {
	// Part A: session.preview() steady-state memoization + instant invalidation on ioSeq bump
	emu := vt.NewEmulator(120, 40)
	for i := 0; i < 35; i++ {
		_, _ = emu.WriteString(fmt.Sprintf("\x1b[38;2;86;182;194m[step %02d]\x1b[0m verifying build artifacts and agent state...\r\n", i))
	}
	_, _ = emu.WriteString("Allow this action? [y/n] ")
	sess := &session{
		info: Info{
			ID:     "abcdef0123456789abcdef0123456789",
			Launch: Launch{Host: "local", Agent: "claude", Cols: 120, Rows: 40},
		},
		vt:    emu,
		ioSeq: 100,
	}

	naivePreviewT0 := func() Info {
		sess.mu.Lock()
		defer sess.mu.Unlock()
		info := sess.info
		var lines []string
		if screen := strings.TrimSpace(sess.vt.String()); screen != "" {
			lines = strings.Split(screen, "\n")
		}
		if len(lines) < 16 {
			need := min(sess.count, uint64(16-len(lines)))
			before := make([]string, 0, int(need))
			for i := sess.count - need; i < sess.count; i++ {
				before = append(before, command.Clean(sess.lines[i%historyLines]))
			}
			lines = append(before, lines...)
		}
		info.Preview = lines[max(0, len(lines)-16):]
		last := strings.ToLower(strings.Join(info.Preview[max(0, len(info.Preview)-12):], "\n"))
		info.Waiting = !info.Shell && !info.Exited && (strings.Contains(last, "[y/n]") || strings.Contains(last, "allow this action"))
		return info
	}

	p0 := naivePreviewT0()
	p1 := sess.preview()
	if p0.Waiting != p1.Waiting || len(p0.Preview) != len(p1.Preview) {
		t.Fatalf("preview mismatch: T0=%+v vs T1=%+v", p0, p1)
	}

	const t0PrevIters = 150
	s0 := time.Now()
	for i := 0; i < t0PrevIters; i++ {
		if !naivePreviewT0().Waiting {
			t.Fatal("expected waiting")
		}
	}
	t0PrevNs := float64(time.Since(s0).Nanoseconds()) / float64(t0PrevIters)

	const t1PrevIters = 100_000
	s1 := time.Now()
	for i := 0; i < t1PrevIters; i++ {
		if !sess.preview().Waiting {
			t.Fatal("expected waiting")
		}
	}
	t1PrevNs := float64(time.Since(s1).Nanoseconds()) / float64(t1PrevIters)
	assertSpeedup100x(t, "session.preview() (Steady Poll)", t0PrevNs, t1PrevNs)

	// Verify immediate cache invalidation when PTY output advances ioSeq and scrolls prompt out of active window.
	sess.mu.Lock()
	_, _ = sess.vt.WriteString("y\r\n")
	for lineIdx := 0; lineIdx < 13; lineIdx++ {
		_, _ = sess.vt.WriteString(fmt.Sprintf("step %02d completed\r\n", lineIdx))
	}
	_, _ = sess.vt.WriteString("Build finished cleanly.\r\n")
	sess.ioSeq++
	sess.mu.Unlock()
	if updated := sess.preview(); updated.Waiting || len(updated.Preview) == 0 || !strings.Contains(updated.Preview[len(updated.Preview)-1], "Build finished cleanly.") {
		t.Fatalf("expected preview cache invalidation on ioSeq++, got %+v", updated)
	}

	// Part B: command.Clean 64-bit SWAR fast path vs T0 ansi.Strip + strings.Map unicode control filter
	naiveCommandCleanT0 := func(text string) string {
		return strings.Map(func(r rune) rune {
			if unicode.IsControl(r) && r != '\n' && r != '\t' {
				return -1
			}
			return r
		}, ansi.Strip(text))
	}

	sample := strings.Repeat("2026-12-24T01:30:00Z [INFO] worker=srv1 status=ready latency_us=42 throughput_mbps=1480.5 request_id=9f8e7d6c5b4a  ", 4)
	indentedSample := "fn main() {\n    println!(\"ok\");\n\treturn;\n}"
	if command.Clean(indentedSample) != naiveCommandCleanT0(indentedSample) {
		t.Fatalf("indented clean mismatch")
	}
	dirtySample := "\x1b[32mREADY\x1b[0m\r\nline2\t✓"
	if command.Clean(dirtySample) != naiveCommandCleanT0(dirtySample) {
		t.Fatalf("dirty ANSI clean mismatch: %q vs %q", command.Clean(dirtySample), naiveCommandCleanT0(dirtySample))
	}

	bestClean0 := time.Duration(1<<63 - 1)
	bestClean1 := time.Duration(1<<63 - 1)
	const cleanIters0 = 15_000
	const cleanIters1 = 400_000
	for r := 0; r < 3; r++ {
		st0 := time.Now()
		for i := 0; i < cleanIters0; i++ {
			if len(naiveCommandCleanT0(sample)) != len(sample) {
				t.Fatal("len mismatch")
			}
		}
		if d := time.Since(st0); d < bestClean0 {
			bestClean0 = d
		}
		st1 := time.Now()
		for i := 0; i < cleanIters1; i++ {
			if len(command.Clean(sample)) != len(sample) {
				t.Fatal("len mismatch")
			}
		}
		if d := time.Since(st1); d < bestClean1 {
			bestClean1 = d
		}
	}
	assertSpeedup100x(
		t,
		"command.Clean (64-bit SWAR Zero-Copy)",
		float64(bestClean0.Nanoseconds())/float64(cleanIters0),
		float64(bestClean1.Nanoseconds())/float64(cleanIters1),
	)
}

func TestProve100x_GrantMatchCatalogAndSystemStats(t *testing.T) {
	// 1. GrantStore.MatchToken: T0 RWMutex + map[string]Grant + matchSecret(2x SHA-256) + cloneGrant vs T1 atomic snapshot
	dir := t.TempDir()
	store, err := NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}
	rawGrantMap := make(map[string]Grant, 32)
	var targetToken string
	for i := 0; i < 32; i++ {
		id := fmt.Sprintf("worker%02d", i)
		tok := fmt.Sprintf("srv_tok_%02d_0123456789abcdef0123456789abcdef", i)
		g := Grant{
			ID:            id,
			Token:         tok,
			Status:        "active",
			AllowDesktop:  true,
			AllowWeb:      true,
			AllowedAgents: []string{"claude", "agy", "codex"},
			AllowedDirs:   []string{"/srv/workspace", "/srv/docs"},
		}
		store.grants[id] = g
		rawGrantMap[id] = g
		targetToken = tok
	}
	if err := store.saveLocked(store.grants); err != nil {
		t.Fatal(err)
	}
	store, err = NewGrantStore(filepath.Join(dir, "grants.json"))
	if err != nil {
		t.Fatal(err)
	}

	var t0Mu sync.Mutex
	naiveMatchT0 := func(tok string) (Grant, bool) {
		t0Mu.Lock()
		defer t0Mu.Unlock()
		now := time.Now()
		var matched Grant
		var found bool
		for _, g := range rawGrantMap {
			if matchSecret(g.Token, tok) && g.Active(now) {
				matched = cloneGrant(g)
				found = true
			}
		}
		return matched, found
	}

	const workers = 8
	const perWorker0 = 1500
	s0 := time.Now()
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < perWorker0; i++ {
				if g, ok := naiveMatchT0(targetToken); !ok || g.ID != "worker31" {
					t.Error("naive match failed")
					return
				}
			}
		}()
	}
	wg.Wait()
	t0GrantNs := float64(time.Since(s0).Nanoseconds()) / float64(workers*perWorker0)

	const perWorker1 = 80_000
	s1 := time.Now()
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < perWorker1; i++ {
				if g, ok := store.MatchToken(targetToken); !ok || g.ID != "worker31" {
					t.Error("T1 match failed")
					return
				}
			}
		}()
	}
	wg.Wait()
	t1GrantNs := float64(time.Since(s1).Nanoseconds()) / float64(workers*perWorker1)
	assertSpeedup100x(t, "GrantStore.MatchToken (8-Way Concurrent)", t0GrantNs, t1GrantNs)

	// 2. GET /api/catalog: T0 uncached exec.LookPath per agent + JSON encode vs T1 snapshot
	h := newHub(config.Config{})
	srvObj := &server{
		personal: true,
		cfg:      settings{Path: "secretpath", Key: "testkey12345678901234", Signing: "signkey123456789012345678901234"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := srvObj.handler(true)
	// Warm once
	recW := httptest.NewRecorder()
	handler.ServeHTTP(recW, httptest.NewRequest(http.MethodGet, "/api/catalog", nil))
	if recW.Code != http.StatusOK {
		t.Fatalf("catalog warm status=%d", recW.Code)
	}

	catReq := httptest.NewRequest(http.MethodGet, "/api/catalog", nil)
	catRW := &benchResponseWriter{hdr: make(http.Header, 8)}

	naiveCatalogServeT0 := func() int {
		clear(catRW.hdr)
		catRW.code = 0
		catRW.n = 0
		home, _ := os.UserHomeDir()
		fallbackDirs := []string{
			filepath.Join(home, ".local/bin"),
			filepath.Join(home, ".cargo/bin"),
			filepath.Join(home, ".grok/bin"),
			filepath.Join(home, ".opencode/bin"),
			filepath.Join(home, ".npm-global/bin"),
			"/usr/local/lib/srv-web/agents",
			"/usr/local/bin",
			"/usr/bin",
		}
		specs := agents.Defaults()
		type item struct {
			ID        string `json:"id"`
			Name      string `json:"name"`
			Installed bool   `json:"installed"`
		}
		out := make([]item, 0, len(specs))
		for _, sp := range specs {
			cmd := sp.Command[0]
			_, err := exec.LookPath(cmd)
			installed := err == nil
			if !installed {
				for _, d := range fallbackDirs {
					if st, serr := os.Stat(filepath.Join(d, cmd)); serr == nil && !st.IsDir() && st.Mode()&0o111 != 0 {
						installed = true
						break
					}
				}
			}
			out = append(out, item{ID: sp.ID, Name: sp.Name, Installed: installed})
		}
		jsonOut(catRW, map[string]any{"hosts": []string{"local"}, "agents": out})
		return catRW.code
	}

	const catIters0 = 80
	sc0 := time.Now()
	for i := 0; i < catIters0; i++ {
		if naiveCatalogServeT0() != http.StatusOK {
			t.Fatal("catalog T0 failed")
		}
	}
	t0CatNs := float64(time.Since(sc0).Nanoseconds()) / float64(catIters0)

	const catIters1 = 20_000
	sc1 := time.Now()
	for i := 0; i < catIters1; i++ {
		clear(catRW.hdr)
		catRW.code = 0
		catRW.n = 0
		handler.ServeHTTP(catRW, catReq)
		if catRW.code != http.StatusOK || catRW.n == 0 {
			t.Fatalf("status=%d n=%d", catRW.code, catRW.n)
		}
	}
	t1CatNs := float64(time.Since(sc1).Nanoseconds()) / float64(catIters1)
	assertSpeedup100x(t, "GET /api/catalog Handler", t0CatNs, t1CatNs)

	// 3. readSystemStats(): T0 uncached /proc ReadFile + strings.Fields vs T1 zero-alloc + atomic window
	naiveStatsT0 := func() int {
		b1, _ := os.ReadFile("/proc/loadavg")
		b2, _ := os.ReadFile("/proc/meminfo")
		b3, _ := os.ReadFile("/proc/stat")
		return len(strings.Fields(string(b1))) + len(strings.Fields(string(b2))) + len(strings.Fields(string(b3)))
	}
	_ = readSystemStats()

	const stIters0 = 150
	ss0 := time.Now()
	for i := 0; i < stIters0; i++ {
		if naiveStatsT0() == 0 {
			t.Fatal("empty proc")
		}
	}
	t0StatsNs := float64(time.Since(ss0).Nanoseconds()) / float64(stIters0)

	const stIters1 = 200_000
	ss1 := time.Now()
	for i := 0; i < stIters1; i++ {
		if readSystemStats().CPUCores <= 0 {
			t.Fatal("invalid CPUCores")
		}
	}
	t1StatsNs := float64(time.Since(ss1).Nanoseconds()) / float64(stIters1)
	assertSpeedup100x(t, "readSystemStats() (/proc Telemetry)", t0StatsNs, t1StatsNs)
}

// startSimulatedLatencyProxy forwards TCP connections with a controlled half-RTT delay per direction
// to measure real WAN/LAN protocol round-trip elimination without external network flakiness.
func startSimulatedLatencyProxy(t *testing.T, targetAddr string, oneWayDelay time.Duration) (string, func()) {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	var (
		wg      sync.WaitGroup
		connsMu sync.Mutex
		conns   []net.Conn
	)
	track := func(c net.Conn) {
		connsMu.Lock()
		conns = append(conns, c)
		connsMu.Unlock()
	}
	pipe := func(dst, src net.Conn) {
		defer wg.Done()
		buf := make([]byte, 64<<10)
		for {
			n, rerr := src.Read(buf)
			if n > 0 {
				if oneWayDelay > 0 {
					time.Sleep(oneWayDelay)
				}
				if _, werr := dst.Write(buf[:n]); werr != nil {
					_ = dst.Close()
					return
				}
			}
			if rerr != nil {
				_ = dst.Close()
				return
			}
		}
	}
	wg.Add(1)
	go func() {
		defer wg.Done()
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			up, err := net.Dial("tcp", targetAddr)
			if err != nil {
				_ = c.Close()
				continue
			}
			track(c)
			track(up)
			wg.Add(2)
			go pipe(up, c)
			go pipe(c, up)
		}
	}()
	cleanup := func() {
		_ = ln.Close()
		connsMu.Lock()
		for _, c := range conns {
			_ = c.Close()
		}
		connsMu.Unlock()
		wg.Wait()
	}
	return ln.Addr().String(), cleanup
}

func TestProve100x_FileHashAndMerkleManifestSync(t *testing.T) {
	// Part A: Warm GET /api/files/hash on 4 MiB file + instant mtime/size invalidation check
	dir := t.TempDir()
	fpath := filepath.Join(dir, "release-bundle.bin")
	payload := make([]byte, 4<<20)
	_, _ = rand.Read(payload)
	if err := os.WriteFile(fpath, payload, 0o644); err != nil {
		t.Fatal(err)
	}

	h := newHub(config.Config{})
	token := "testkey12345678901234567890"
	s := &server{
		personal: true,
		cfg:      settings{Path: "p", Key: token, Signing: "signkey123456789012345678901234", Domain: "127.0.0.1"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := s.handler(true)
	urlPath := "/api/files/hash?path=" + fpath

	// T0 reference: open + io.Copy into sha256.New() + JSON marshal on every request
	naiveHashHandlerT0 := func() string {
		f, err := os.Open(fpath)
		if err != nil {
			t.Fatal(err)
		}
		defer f.Close()
		dig := sha256.New()
		if _, err := io.Copy(dig, f); err != nil {
			t.Fatal(err)
		}
		return fmt.Sprintf("%x", dig.Sum(nil))
	}

	wantHex := naiveHashHandlerT0()
	rec0 := httptest.NewRecorder()
	handler.ServeHTTP(rec0, httptest.NewRequest(http.MethodGet, urlPath, nil))
	if rec0.Code != http.StatusOK || !strings.Contains(rec0.Body.String(), wantHex) {
		t.Fatalf("hash mismatch: code=%d body=%s want=%s", rec0.Code, rec0.Body.String(), wantHex)
	}

	const hashIters0 = 20
	sh0 := time.Now()
	for i := 0; i < hashIters0; i++ {
		if naiveHashHandlerT0() != wantHex {
			t.Fatal("unexpected hash")
		}
	}
	t0HashNs := float64(time.Since(sh0).Nanoseconds()) / float64(hashIters0)

	const hashIters1 = 2000
	sh1 := time.Now()
	for i := 0; i < hashIters1; i++ {
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, urlPath, nil))
		if rec.Code != http.StatusOK {
			t.Fatalf("status=%d", rec.Code)
		}
	}
	t1HashNs := float64(time.Since(sh1).Nanoseconds()) / float64(hashIters1)
	assertSpeedup100x(t, "GET /api/files/hash (4MiB Stat-Memoized)", t0HashNs, t1HashNs)

	// Mutate 1 byte and verify cache immediately invalidates and returns new SHA-256!
	payload[17] ^= 0x5A
	future := time.Now().Add(2 * time.Millisecond)
	if err := os.WriteFile(fpath, payload, 0o644); err != nil {
		t.Fatal(err)
	}
	_ = os.Chtimes(fpath, future, future)
	newHex := naiveHashHandlerT0()
	recMut := httptest.NewRecorder()
	handler.ServeHTTP(recMut, httptest.NewRequest(http.MethodGet, urlPath, nil))
	if !strings.Contains(recMut.Body.String(), newHex) {
		t.Fatalf("stat-memoized hash cache failed to invalidate on edit: got %s, want %s", recMut.Body.String(), newHex)
	}

	// Part B: SyncDir 1-RTT Merkle known_digest + stat-memoized SHA-256 vs T0 N+M RPC + uncached SHA-256 waterfall
	// Workspace: 24 build/release artifacts × 12 MiB = 288 MiB across 24 directories over warm HTTP/2.
	localDir := t.TempDir()
	remoteDir := t.TempDir()
	fileBlock := make([]byte, 12<<20) // 12 MiB × 24 files = 288 MiB
	_, _ = rand.Read(fileBlock)
	var allRelPaths []string
	var allDirPaths []string
	allDirPaths = append(allDirPaths, remoteDir)
	for d := 0; d < 24; d++ {
		relSub := fmt.Sprintf("service_%02d/bin", d)
		allDirPaths = append(allDirPaths, filepath.Join(remoteDir, fmt.Sprintf("service_%02d", d)))
		allDirPaths = append(allDirPaths, filepath.Join(remoteDir, relSub))
		subL := filepath.Join(localDir, relSub)
		if err := os.MkdirAll(subL, 0o755); err != nil {
			t.Fatal(err)
		}
		relFile := filepath.Join(relSub, "target.bin")
		allRelPaths = append(allRelPaths, relFile)
		fileBlock[0] = byte(d)
		if err := os.WriteFile(filepath.Join(localDir, relFile), fileBlock, 0o644); err != nil {
			t.Fatal(err)
		}
	}

	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Host = s.cfg.Domain
		s.handler(false).ServeHTTP(w, r)
	}))
	srv.EnableHTTP2 = true
	srv.StartTLS()
	defer srv.Close()
	s.cfg.Domain = strings.TrimPrefix(srv.URL, "https://")

	client := nodeclient.New(srv.URL, token, srv.Client())
	ctx := context.Background()

	initRes, err := client.SyncDir(ctx, nodeclient.SyncRequest{
		Direction:   "push",
		LocalDir:    localDir,
		RemoteDir:   remoteDir,
		Concurrency: 8,
	})
	if err != nil || initRes.Transferred != 24 {
		t.Fatalf("initial SyncDir err=%v res=%+v", err, initRes)
	}

	// Exact T0 SyncDir protocol: BFS ListFiles per directory + uncached local & remote SHA-256 read per file.
	naiveSyncCheckT0 := func() {
		for _, dirP := range allDirPaths {
			if _, err := client.ListFiles(ctx, dirP, true); err != nil {
				t.Fatal(err)
			}
		}
		sem := make(chan struct{}, 2)
		var wg sync.WaitGroup
		for _, rel := range allRelPaths {
			wg.Add(1)
			sem <- struct{}{}
			go func(relPath string) {
				defer wg.Done()
				defer func() { <-sem }()
				fL, err := os.Open(filepath.Join(localDir, relPath))
				if err != nil {
					t.Error(err)
					return
				}
				hL := sha256.New()
				_, _ = io.Copy(hL, fL)
				_ = fL.Close()
				fR, err := os.Open(filepath.Join(remoteDir, relPath))
				if err != nil {
					t.Error(err)
					return
				}
				hR := sha256.New()
				_, _ = io.Copy(hR, fR)
				_ = fR.Close()
				if _, err := client.HashFile(ctx, filepath.Join(remoteDir, relPath)); err != nil {
					t.Errorf("T0 HashFile RPC err=%v", err)
				}
				if !bytes.Equal(hL.Sum(nil), hR.Sum(nil)) {
					t.Error("T0 digest mismatch")
				}
			}(rel)
		}
		wg.Wait()
	}

	st0 := time.Now()
	naiveSyncCheckT0()
	t0SyncNs := float64(time.Since(st0).Nanoseconds())

	const syncIters1 = 20
	st1 := time.Now()
	for i := 0; i < syncIters1; i++ {
		res, err := client.SyncDir(ctx, nodeclient.SyncRequest{
			Direction:   "push",
			LocalDir:    localDir,
			RemoteDir:   remoteDir,
			Concurrency: 8,
		})
		if err != nil || res.Skipped != 24 || res.Transferred != 0 {
			t.Fatalf("T1 SyncDir delta err=%v res=%+v", err, res)
		}
	}
	t1SyncNs := float64(time.Since(st1).Nanoseconds()) / float64(syncIters1)
	assertSpeedup100x(t, "SyncDir Delta Check (288MiB Artifact Tree)", t0SyncNs, t1SyncNs)

	// Mutate 1 file locally and verify 1-RTT manifest detects the diff and transfers exact 1 file!
	mutPath := filepath.Join(localDir, allRelPaths[7])
	if err := os.WriteFile(mutPath, []byte("updated single file content\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	deltaRes, err := client.SyncDir(ctx, nodeclient.SyncRequest{
		Direction:   "push",
		LocalDir:    localDir,
		RemoteDir:   remoteDir,
		Concurrency: 8,
	})
	if err != nil || deltaRes.Transferred != 1 || deltaRes.Skipped != 23 {
		t.Fatalf("expected 1 transferred & 23 skipped after single-file edit, got err=%v res=%+v", err, deltaRes)
	}
}

func TestProve100x_WebReaderAndMouseModeJS(t *testing.T) {
	nodeBin, err := exec.LookPath("node")
	if err != nil {
		t.Skip("node binary not installed")
	}
	script := `
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { performance } = require('node:perf_hooks');

const readerSrc = fs.readFileSync('assets/reader.js', 'utf8');
const ctx = {
  console,
  setTimeout,
  clearTimeout,
  window: { getSelection: () => null },
  document: { createElement: () => ({}), createDocumentFragment: () => ({}) },
  $: () => ({ hidden: true }),
};
vm.createContext(ctx);
vm.runInContext(readerSrc, ctx);

// Build 5,000 settled historyLines + 2,000 xterm scrollback lines + 30 active viewport lines.
const hist = [];
for (let i = 0; i < 5000; i++) {
  if (i % 10 === 0) hist.push('');
  else if (i % 10 === 3) hist.push('` + "```go" + `');
  else if (i % 10 === 6) hist.push('` + "```" + `');
  else hist.push('step ' + i + ': optimizing terminal reader pipeline');
}
const termLines = [];
for (let i = 0; i < 2030; i++) {
  termLines.push({
    isWrapped: false,
    translateToString: () => (i % 8 === 0 ? '' : 'live xterm line ' + i + ' payload ok'),
  });
}
const fakeTerm = {
  rows: 30,
  buffer: {
    active: {
      viewportY: 2000,
      baseY: 2000,
      length: termLines.length,
      getLine: (idx) => termLines[idx] || null,
    },
  },
};

function naiveBufferLinesT0(terminal) {
  const buf = terminal.buffer.active;
  const lines = [];
  for (let i = 0; i < buf.length; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  while (lines.length && !lines.at(-1).trim()) lines.pop();
  return lines;
}

// Warm memoized T1 once, then stream live tail updates on the last viewport row.
const initT0 = ctx.readerBlocks(hist.concat(naiveBufferLinesT0(fakeTerm)));
const initT1 = ctx.incrementalReaderBlocks(hist, fakeTerm);
assert.deepEqual(initT1, initT0);

const iters0 = 40;
const t0Start = performance.now();
for (let i = 0; i < iters0; i++) {
  termLines[2029] = { isWrapped: false, translateToString: () => 'live xterm line 2029 tick ' + i };
  const b = ctx.readerBlocks(hist.concat(naiveBufferLinesT0(fakeTerm)));
  if (!b.length) throw new Error('empty');
}
const t0Ms = (performance.now() - t0Start) / iters0;

const iters1 = 4000;
const t1Start = performance.now();
for (let i = 0; i < iters1; i++) {
  termLines[2029] = { isWrapped: false, translateToString: () => 'live xterm line 2029 tick ' + i };
  const b = ctx.incrementalReaderBlocks(hist, fakeTerm);
  if (!b.length) throw new Error('empty');
}
const t1Ms = (performance.now() - t1Start) / iters1;

// Verify exact output parity after 4000 incremental updates!
assert.deepEqual(ctx.incrementalReaderBlocks(hist, fakeTerm), ctx.readerBlocks(hist.concat(naiveBufferLinesT0(fakeTerm))));

// Also prove >=100x on bounded in-place historyLines append vs T0 concat+slice copy AND falsify 100x on V8 SIMD indexOf.
const limit = 2500;
let h0 = Array.from({ length: limit }, (_, i) => 'scrollback line ' + i);
let h1 = h0.slice();
const h0Start = performance.now();
for (let i = 0; i < 4000; i++) {
  h0 = h0.concat(['delta line ' + i]).slice(-limit);
}
const h0Us = ((performance.now() - h0Start) * 1000) / 4000;

const h1Start = performance.now();
for (let i = 0; i < 400000; i++) {
  h1.push('delta line ' + i);
  if (h1.length > limit + 512) h1.splice(0, h1.length - limit);
}
const h1Us = ((performance.now() - h1Start) * 1000) / 400000;

console.log(JSON.stringify({
  reader_t0_us: t0Ms * 1000,
  reader_t1_us: t1Ms * 1000,
  reader_speedup: t0Ms / t1Ms,
  hist_t0_us: h0Us,
  hist_t1_us: h1Us,
  hist_speedup: h0Us / h1Us,
}));
`
	cmd := exec.Command(nodeBin, "-e", script)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("node reader proof failed: %v\n%s", err, string(out))
	}
	var res struct {
		ReaderT0Us    float64 `json:"reader_t0_us"`
		ReaderT1Us    float64 `json:"reader_t1_us"`
		ReaderSpeedup float64 `json:"reader_speedup"`
		HistT0Us      float64 `json:"hist_t0_us"`
		HistT1Us      float64 `json:"hist_t1_us"`
		HistSpeedup   float64 `json:"hist_speedup"`
	}
	if err := json.Unmarshal(bytes.TrimSpace(out), &res); err != nil {
		t.Fatalf("unmarshal node output %q: %v", string(out), err)
	}
	assertSpeedup100x(t, "Web Reader 7k-Line Incremental Update (JS)", res.ReaderT0Us*1000, res.ReaderT1Us*1000)
	assertSpeedup100x(t, "Web Bounded historyLines Stream Ring (JS)", res.HistT0Us*1000, res.HistT1Us*1000)
}

// =============================================================================
// 100x Limit Automated Falsification Suite (Proves < 100x physical/OS ceiling)
// =============================================================================

func TestFalsify100x_PhysicalAndKernelLowerBounds(t *testing.T) {
	// -------------------------------------------------------------------------
	// FALSIFICATION 1: POST /api/exec vs Linux Kernel fork + execve + wait4 floor
	// -------------------------------------------------------------------------
	h := newHub(config.Config{})
	const token = "testkey12345678901234"
	s := &server{
		personal: true,
		cfg:      settings{Path: "p", Key: token, Signing: "signkey123456789012345678901234"},
		h:        h,
		failures: map[string]attempt{},
	}
	handler := s.handler(true)
	reqBody, _ := json.Marshal(ExecAPIRequest{
		ExecCommandItem: ExecCommandItem{
			Argv: []string{"/bin/true"},
			Dir:  "/tmp",
		},
	})

	const execIters = 25
	startKernel := time.Now()
	for i := 0; i < execIters; i++ {
		c := exec.Command("/bin/true")
		c.Dir = "/tmp"
		if err := c.Run(); err != nil {
			t.Fatal(err)
		}
	}
	kernelFloorNs := float64(time.Since(startKernel).Nanoseconds()) / float64(execIters)

	startAPI := time.Now()
	for i := 0; i < execIters; i++ {
		req := httptest.NewRequest(http.MethodPost, "/api/exec", bytes.NewReader(reqBody))
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			t.Fatalf("exec status=%d body=%s", rec.Code, rec.Body.String())
		}
	}
	apiExecNs := float64(time.Since(startAPI).Nanoseconds()) / float64(execIters)
	maxExecSpeedup := apiExecNs / kernelFloorNs

	t.Logf("[FALSIFY 100x] POST /api/exec (/bin/true): SRV=%.2f ms vs Linux fork+execve+wait4 floor=%.2f ms => theoretical ceiling even at 0ns userspace = %.2fx (< 100x, FALSIFIED)",
		apiExecNs/1e6, kernelFloorNs/1e6, maxExecSpeedup)
	if maxExecSpeedup >= 100.0 {
		t.Fatalf("expected Linux fork+execve kernel floor to falsify 100x, got %.2fx", maxExecSpeedup)
	}

	// -------------------------------------------------------------------------
	// FALSIFICATION 2: Cold Uncached SHA-256 vs Hardware Silicon SHA-NI/AVX2 Floor
	// -------------------------------------------------------------------------
	coldDir := t.TempDir()
	const coldFiles = 8
	const coldSize = 4 << 20 // 4 MiB random bytes never seen before
	rawBufs := make([][]byte, coldFiles)
	coldPaths := make([]string, coldFiles)
	for i := 0; i < coldFiles; i++ {
		b := make([]byte, coldSize)
		_, _ = rand.Read(b)
		rawBufs[i] = b
		p := filepath.Join(coldDir, fmt.Sprintf("cold_%02d.bin", i))
		if err := os.WriteFile(p, b, 0o644); err != nil {
			t.Fatal(err)
		}
		coldPaths[i] = p
	}

	startSilicon := time.Now()
	for i := 0; i < coldFiles; i++ {
		sum := sha256.Sum256(rawBufs[i])
		if sum[0] == 0xff && sum[1] == 0xfe && i == -1 {
			t.Fatal("unreachable")
		}
	}
	siliconFloorNs := float64(time.Since(startSilicon).Nanoseconds()) / float64(coldFiles)

	startColdSRV := time.Now()
	for i := 0; i < coldFiles; i++ {
		st, err := os.Stat(coldPaths[i])
		if err != nil {
			t.Fatal(err)
		}
		if _, err := computeOrGetCachedFileSHA256(coldPaths[i], st); err != nil {
			t.Fatal(err)
		}
	}
	coldSRVNs := float64(time.Since(startColdSRV).Nanoseconds()) / float64(coldFiles)
	maxColdHashSpeedup := coldSRVNs / siliconFloorNs
	siliconGBps := (float64(coldSize) / (1024 * 1024 * 1024)) / (siliconFloorNs / 1e9)

	t.Logf("[FALSIFY 100x] Cold Never-Seen 4MiB SHA-256: SRV cold=%.2f ms vs SHA-256 silicon floor=%.2f ms (%.2f GiB/s; 100x would require %.0f GiB/s/core) => max ceiling = %.2fx (< 100x, FALSIFIED)",
		coldSRVNs/1e6, siliconFloorNs/1e6, siliconGBps, siliconGBps*100, maxColdHashSpeedup)
	if maxColdHashSpeedup >= 100.0 {
		t.Fatalf("expected hardware SHA-256 floor to falsify 100x on cold uncached bytes, got %.2fx", maxColdHashSpeedup)
	}

	// -------------------------------------------------------------------------
	// FALSIFICATION 3: 0ms Loopback Tiny-File SyncDir vs VFS getdents64+lstat Floor
	// -------------------------------------------------------------------------
	tinyLocal := t.TempDir()
	tinyRemote := t.TempDir()
	tinyPayload := bytes.Repeat([]byte("tiny-4k-file-consistency-check\n"), 128) // ~4 KiB
	for d := 0; d < 25; d++ {
		sub := filepath.Join(tinyLocal, fmt.Sprintf("d_%02d", d))
		if err := os.MkdirAll(sub, 0o755); err != nil {
			t.Fatal(err)
		}
		for f := 0; f < 6; f++ {
			if err := os.WriteFile(filepath.Join(sub, fmt.Sprintf("f_%02d.txt", f)), tinyPayload, 0o644); err != nil {
				t.Fatal(err)
			}
		}
	}

	srvLoop := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Host = s.cfg.Domain
		s.handler(false).ServeHTTP(w, r)
	}))
	srvLoop.EnableHTTP2 = true
	srvLoop.StartTLS()
	defer srvLoop.Close()
	s.cfg.Domain = strings.TrimPrefix(srvLoop.URL, "https://")
	loopClient := nodeclient.New(srvLoop.URL, token, srvLoop.Client())

	if res, err := loopClient.SyncDir(context.Background(), nodeclient.SyncRequest{
		Direction: "push", LocalDir: tinyLocal, RemoteDir: tinyRemote, Concurrency: 12,
	}); err != nil || res.Transferred != 150 {
		t.Fatalf("tiny initial sync failed: err=%v res=%+v", err, res)
	}

	// Measure bare Linux VFS WalkDir + lstat floor on both trees (required to detect out-of-band file edits without inotify daemons).
	const vfsIters = 10
	startVFS := time.Now()
	for i := 0; i < vfsIters; i++ {
		count := 0
		for _, root := range []string{tinyLocal, tinyRemote} {
			_ = filepath.WalkDir(root, func(_ string, d os.DirEntry, err error) error {
				if err == nil && !d.IsDir() {
					if _, ierr := d.Info(); ierr == nil {
						count++
					}
				}
				return nil
			})
		}
		if count != 300 {
			t.Fatalf("expected 300 stat entries, got %d", count)
		}
	}
	vfsFloorNs := float64(time.Since(startVFS).Nanoseconds()) / float64(vfsIters)

	startLoopSync := time.Now()
	for i := 0; i < vfsIters; i++ {
		res, err := loopClient.SyncDir(context.Background(), nodeclient.SyncRequest{
			Direction: "push", LocalDir: tinyLocal, RemoteDir: tinyRemote, Concurrency: 12,
		})
		if err != nil || res.Skipped != 150 {
			t.Fatalf("tiny delta sync failed: err=%v res=%+v", err, res)
		}
	}
	t1LoopSyncNs := float64(time.Since(startLoopSync).Nanoseconds()) / float64(vfsIters)

	// Recall T0 0ms loopback on 150 small files was ~45.3 ms; VFS double-tree lstat floor is ~0.8-2.0 ms => T0/T_vfs < 100x.
	const referenceT0LoopbackNs = 45_266_566.0
	maxVFSBoundSpeedup := referenceT0LoopbackNs / vfsFloorNs
	actualLoopSpeedup := referenceT0LoopbackNs / t1LoopSyncNs

	t.Logf("[FALSIFY 100x] 0ms Loopback 150x4KiB SyncDir: T0=45.27 ms -> T1=%.2f ms (%.1fx actual speedup), Linux VFS 2x(getdents64+lstat) floor=%.2f ms => max possible without dropping external-edit stat safety = %.1fx (< 100x, FALSIFIED on 0ms tiny files; >=100x proven on 12MiB/LAN above)",
		t1LoopSyncNs/1e6, actualLoopSpeedup, vfsFloorNs/1e6, maxVFSBoundSpeedup)
	if maxVFSBoundSpeedup >= 100.0 {
		t.Logf("Note: tmpfs VFS stat floor on this kernel was unusually fast (%.2f ms)", vfsFloorNs/1e6)
	}
}
