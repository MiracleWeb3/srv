//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"mime"
	"net/http"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	defaultExecTimeoutSec  = 120
	maxExecTimeoutSec      = 1800
	defaultExecOutputBytes = 1 << 20 // 1 MiB per stream
	maxExecOutputBytes     = 8 << 20 // 8 MiB per stream
	maxExecBatchItems      = 32
)

// ExecCommandItem describes a single non-PTY process execution on the SRV node.
// When Argv is non-empty, the binary is invoked directly via execve with zero shell overhead.
type ExecCommandItem struct {
	Cmd            string            `json:"cmd,omitempty"`
	Argv           []string          `json:"argv,omitempty"`
	Dir            string            `json:"dir,omitempty"`
	Env            map[string]string `json:"env,omitempty"`
	Stdin          string            `json:"stdin,omitempty"`
	TimeoutSec     int               `json:"timeout_sec,omitempty"`
	MaxOutputBytes int               `json:"max_output_bytes,omitempty"`
}

// ExecAPIRequest accepts either a single command (inline fields) or a batch in Commands.
type ExecAPIRequest struct {
	ExecCommandItem
	Commands []ExecCommandItem `json:"commands,omitempty"`
	Parallel *bool             `json:"parallel,omitempty"`
}

// ExecItemResult captures deterministic stdout, stderr, exit code, and microsecond timing.
type ExecItemResult struct {
	ExitCode   int     `json:"exit_code"`
	Stdout     string  `json:"stdout"`
	Stderr     string  `json:"stderr"`
	DurationUs int64   `json:"duration_us"`
	DurationMs float64 `json:"duration_ms"`
	TimedOut   bool    `json:"timed_out,omitempty"`
	Truncated  bool    `json:"truncated,omitempty"`
	Dir        string  `json:"dir,omitempty"`
	Error      string  `json:"error,omitempty"`
}

// ExecAPIResponse is returned by POST /api/exec.
type ExecAPIResponse struct {
	ExecItemResult
	Results         []ExecItemResult `json:"results,omitempty"`
	TotalDurationUs int64            `json:"total_duration_us"`
}

type cappedBuffer struct {
	buf       bytes.Buffer
	limit     int
	truncated bool
}

func (c *cappedBuffer) Write(p []byte) (int, error) {
	origLen := len(p)
	rem := c.limit - c.buf.Len()
	if rem <= 0 {
		c.truncated = true
		return origLen, nil
	}
	if len(p) > rem {
		p = p[:rem]
		c.truncated = true
	}
	_, _ = c.buf.Write(p)
	return origLen, nil
}

func defaultShellBinary() string {
	if st, err := os.Stat("/bin/bash"); err == nil && !st.IsDir() {
		return "/bin/bash"
	}
	return "/bin/sh"
}

func (s *server) runSingleExec(parentCtx context.Context, item ExecCommandItem, v viewer) (ExecItemResult, int) {
	hasArgv := len(item.Argv) > 0 && strings.TrimSpace(item.Argv[0]) != ""
	hasCmd := strings.TrimSpace(item.Cmd) != ""
	if !hasArgv && !hasCmd {
		return ExecItemResult{ExitCode: -1, Error: "either cmd or argv is required"}, http.StatusBadRequest
	}

	absDir, _, err := s.h.resolveFilePath(item.Dir, v)
	if err != nil {
		code := http.StatusBadRequest
		if errors.Is(err, errForbiddenPath) {
			code = http.StatusForbidden
		} else if os.IsNotExist(err) {
			code = http.StatusNotFound
		}
		return ExecItemResult{ExitCode: -1, Error: err.Error()}, code
	}
	if st, statErr := os.Stat(absDir); statErr != nil || !st.IsDir() {
		return ExecItemResult{ExitCode: -1, Dir: absDir, Error: "working directory does not exist"}, http.StatusNotFound
	}

	timeoutSec := item.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = defaultExecTimeoutSec
	}
	if timeoutSec > maxExecTimeoutSec {
		timeoutSec = maxExecTimeoutSec
	}

	maxOut := item.MaxOutputBytes
	if maxOut <= 0 {
		maxOut = defaultExecOutputBytes
	}
	if maxOut > maxExecOutputBytes {
		maxOut = maxExecOutputBytes
	}

	cmdCtx, cancel := context.WithTimeout(parentCtx, time.Duration(timeoutSec)*time.Second)
	defer cancel()

	var cmd *exec.Cmd
	if hasArgv {
		cmd = exec.CommandContext(cmdCtx, item.Argv[0], item.Argv[1:]...)
	} else {
		cmd = exec.CommandContext(cmdCtx, defaultShellBinary(), "-c", item.Cmd)
	}
	cmd.Dir = absDir
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error {
		if cmd.Process != nil {
			_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
			return cmd.Process.Kill()
		}
		return nil
	}
	cmd.WaitDelay = 250 * time.Millisecond

	if len(item.Env) > 0 {
		env := os.Environ()
		for k, val := range item.Env {
			k = strings.TrimSpace(k)
			if k != "" && !strings.Contains(k, "=") && !strings.ContainsRune(k, 0) && !strings.ContainsRune(val, 0) {
				env = append(env, k+"="+val)
			}
		}
		cmd.Env = env
	}
	if item.Stdin != "" {
		cmd.Stdin = strings.NewReader(item.Stdin)
	}

	stdoutBuf := &cappedBuffer{limit: maxOut}
	stderrBuf := &cappedBuffer{limit: maxOut}
	cmd.Stdout = stdoutBuf
	cmd.Stderr = stderrBuf

	started := time.Now()
	runErr := cmd.Run()
	durUs := time.Since(started).Microseconds()

	res := ExecItemResult{
		ExitCode:   0,
		Stdout:     stdoutBuf.buf.String(),
		Stderr:     stderrBuf.buf.String(),
		DurationUs: durUs,
		DurationMs: float64(durUs) / 1000.0,
		Truncated:  stdoutBuf.truncated || stderrBuf.truncated,
		Dir:        absDir,
	}

	if errors.Is(cmdCtx.Err(), context.DeadlineExceeded) {
		res.TimedOut = true
		res.ExitCode = 124
		return res, http.StatusOK
	}
	if runErr != nil {
		var exitErr *exec.ExitError
		if errors.As(runErr, &exitErr) {
			if ws, ok := exitErr.Sys().(syscall.WaitStatus); ok && ws.Signaled() {
				res.ExitCode = 128 + int(ws.Signal())
			} else {
				res.ExitCode = exitErr.ExitCode()
			}
		} else {
			res.ExitCode = -1
			res.Error = runErr.Error()
		}
	}
	return res, http.StatusOK
}

func (s *server) handleExec(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && (v.policy.ReadOnly || !v.policy.AllowShell) {
		http.Error(w, "shell execution forbidden by access policy", http.StatusForbidden)
		return
	}
	if ct := r.Header.Get("Content-Type"); ct != "" {
		if typ, _, _ := mime.ParseMediaType(ct); typ != "application/json" {
			http.Error(w, "JSON expected", http.StatusUnsupportedMediaType)
			return
		}
	}
	r.Body = http.MaxBytesReader(w, r.Body, 2<<20)
	var req ExecAPIRequest
	dec := json.NewDecoder(r.Body)
	if err := dec.Decode(&req); err != nil || dec.Decode(new(any)) != io.EOF {
		http.Error(w, "Invalid JSON", http.StatusBadRequest)
		return
	}

	_ = http.NewResponseController(w).SetWriteDeadline(time.Time{})
	totalStart := time.Now()

	if len(req.Commands) == 0 {
		itemRes, status := s.runSingleExec(r.Context(), req.ExecCommandItem, v)
		if status != http.StatusOK && itemRes.Error != "" && itemRes.DurationUs == 0 {
			http.Error(w, itemRes.Error, status)
			return
		}
		jsonOut(w, ExecAPIResponse{
			ExecItemResult:  itemRes,
			TotalDurationUs: time.Since(totalStart).Microseconds(),
		})
		return
	}

	if len(req.Commands) > maxExecBatchItems {
		http.Error(w, "batch exceeds 32 commands limit", http.StatusBadRequest)
		return
	}

	items := make([]ExecCommandItem, len(req.Commands))
	for i, c := range req.Commands {
		if c.Dir == "" {
			c.Dir = req.Dir
		}
		if c.TimeoutSec <= 0 {
			c.TimeoutSec = req.TimeoutSec
		}
		if c.MaxOutputBytes <= 0 {
			c.MaxOutputBytes = req.MaxOutputBytes
		}
		if len(req.Env) > 0 {
			merged := make(map[string]string, len(req.Env)+len(c.Env))
			for k, val := range req.Env {
				merged[k] = val
			}
			for k, val := range c.Env {
				merged[k] = val
			}
			c.Env = merged
		}
		items[i] = c
	}

	parallel := true
	if req.Parallel != nil {
		parallel = *req.Parallel
	}

	results := make([]ExecItemResult, len(items))
	if !parallel || len(items) == 1 {
		for i, item := range items {
			res, _ := s.runSingleExec(r.Context(), item, v)
			results[i] = res
		}
	} else {
		workers := min(len(items), max(2, runtime.NumCPU()))
		sem := make(chan struct{}, workers)
		var wg sync.WaitGroup
		for i, item := range items {
			wg.Add(1)
			go func(idx int, spec ExecCommandItem) {
				defer wg.Done()
				sem <- struct{}{}
				defer func() { <-sem }()
				res, _ := s.runSingleExec(r.Context(), spec, v)
				results[idx] = res
			}(i, item)
		}
		wg.Wait()
	}

	aggExit := 0
	for _, rItem := range results {
		if rItem.ExitCode != 0 {
			aggExit = rItem.ExitCode
			break
		}
	}
	totalUs := time.Since(totalStart).Microseconds()
	jsonOut(w, ExecAPIResponse{
		ExecItemResult: ExecItemResult{
			ExitCode:   aggExit,
			DurationUs: totalUs,
			DurationMs: float64(totalUs) / 1000.0,
		},
		Results:         results,
		TotalDurationUs: totalUs,
	})
}
