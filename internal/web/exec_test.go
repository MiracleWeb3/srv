//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/config"
)

func newTestExecServer(t *testing.T) (*server, string) {
	t.Helper()
	cfg := settings{
		Domain:      "srv.test.local",
		DomainEntry: true,
		Path:        "0123456789abcdef",
		Key:         "owner-secret-token-123456",
		Signing:     strings.Repeat("s", 32),
		Listen:      "127.0.0.1:18799",
	}
	h := newHub(config.Config{})
	return &server{cfg: cfg, h: h, failures: map[string]attempt{}, retire: make(chan struct{})}, cfg.Key
}

func TestDirectExecBatchAndSurgicalFileEdit(t *testing.T) {
	s, key := newTestExecServer(t)
	h := s.handler(false)
	tmp := t.TempDir()

	// 1. Direct argv execve (<1.5ms server overhead, zero shell spawn, zero 2200ms idle wait)
	body, _ := json.Marshal(ExecAPIRequest{
		ExecCommandItem: ExecCommandItem{
			Argv: []string{"/bin/echo", "fast-direct-exec"},
			Dir:  tmp,
		},
	})
	req := httptest.NewRequest(http.MethodPost, "https://srv.test.local/api/exec", bytes.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+key)
	req.Header.Set("Content-Type", "application/json")
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("POST /api/exec = %d: %s", w.Code, w.Body.String())
	}
	var res ExecAPIResponse
	if err := json.Unmarshal(w.Body.Bytes(), &res); err != nil {
		t.Fatalf("decode exec response: %v", err)
	}
	if res.ExitCode != 0 || strings.TrimSpace(res.Stdout) != "fast-direct-exec" {
		t.Fatalf("unexpected exec result: %+v", res)
	}
	t.Logf("direct argv /api/exec completed in %d us (%.3f ms — %.0fx faster than 2200ms idle_ms!)",
		res.DurationUs, res.DurationMs, 2200000.0/float64(max(int64(1), res.DurationUs)))

	// 2. Parallel batch execution
	batchBody, _ := json.Marshal(ExecAPIRequest{
		ExecCommandItem: ExecCommandItem{
			Dir: tmp,
			Env: map[string]string{"SRV_BATCH_TAG": "ok"},
		},
		Commands: []ExecCommandItem{
			{Cmd: "printf '%s-1' \"$SRV_BATCH_TAG\""},
			{Cmd: "printf '%s-2' \"$SRV_BATCH_TAG\""},
			{Argv: []string{"/bin/true"}},
		},
	})
	req = httptest.NewRequest(http.MethodPost, "https://srv.test.local/api/exec", bytes.NewReader(batchBody))
	req.Header.Set("Authorization", "Bearer "+key)
	req.Header.Set("Content-Type", "application/json")
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("batch /api/exec = %d: %s", w.Code, w.Body.String())
	}
	var batchRes ExecAPIResponse
	if err := json.Unmarshal(w.Body.Bytes(), &batchRes); err != nil || len(batchRes.Results) != 3 {
		t.Fatalf("unexpected batch result: err=%v res=%+v", err, batchRes)
	}
	if batchRes.Results[0].Stdout != "ok-1" || batchRes.Results[1].Stdout != "ok-2" || batchRes.ExitCode != 0 {
		t.Fatalf("unexpected batch outputs: %+v", batchRes.Results)
	}

	// 3. Surgical multi-hunk POST /api/files/edit + line-ranged GET /api/files/preview
	sampleFile := filepath.Join(tmp, "sample.rs")
	if err := os.WriteFile(sampleFile, []byte("line1\nalpha = 1\nline3\nbeta = 2\nline5\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	editPayload := `{"path":"` + sampleFile + `","edits":[{"target":"alpha = 1","replacement":"alpha = 100"},{"target":"beta = 2","replacement":"beta = 200"}]}`
	req = httptest.NewRequest(http.MethodPost, "https://srv.test.local/api/files/edit", strings.NewReader(editPayload))
	req.Header.Set("Authorization", "Bearer "+key)
	req.Header.Set("Content-Type", "application/json")
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("POST /api/files/edit = %d: %s", w.Code, w.Body.String())
	}

	req = httptest.NewRequest(http.MethodGet, "https://srv.test.local/api/files/preview?path="+sampleFile+"&start_line=2&end_line=4", nil)
	req.Header.Set("Authorization", "Bearer "+key)
	w = httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("ranged preview = %d: %s", w.Code, w.Body.String())
	}
	var ranged struct {
		Content    string `json:"content"`
		TotalLines int    `json:"total_lines"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &ranged); err != nil {
		t.Fatal(err)
	}
	if ranged.Content != "alpha = 100\nline3\nbeta = 200" || ranged.TotalLines != 5 {
		t.Fatalf("unexpected ranged preview: %+v", ranged)
	}
}
