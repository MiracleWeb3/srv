package nodeclient

import (
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

const runnerSessionName = "__srv_exec_runner__"

var (
	runnerMu    sync.Mutex
	runnerCache = map[string]string{} // baseURL -> sessionID
)

type ReadFileOptions struct {
	Offset    int64
	Limit     int64
	StartLine int
	EndLine   int
}

type FileHashInfo struct {
	Path    string `json:"path"`
	Size    int64  `json:"size"`
	ModTime int64  `json:"mod_time"`
	Mode    string `json:"mode,omitempty"`
	SHA256  string `json:"sha256"`
}

type EditHunk struct {
	Target        string `json:"target"`
	Replacement   string `json:"replacement"`
	AllowMultiple bool   `json:"allow_multiple,omitempty"`
}

type EditFileRequest struct {
	Path            string     `json:"path"`
	Target          string     `json:"target,omitempty"`
	Replacement     string     `json:"replacement,omitempty"`
	AllowMultiple   bool       `json:"allow_multiple,omitempty"`
	Edits           []EditHunk `json:"edits,omitempty"`
	ExpectedModTime int64      `json:"expected_mod_time,omitempty"`
}

type EditFileResult struct {
	Path         string `json:"path"`
	Size         int    `json:"size"`
	ModTime      int64  `json:"mod_time"`
	Hunks        int    `json:"hunks"`
	Replacements int    `json:"replacements"`
	DurationUs   int64  `json:"duration_us,omitempty"`
	Fallback     bool   `json:"fallback,omitempty"`
}

type ExecCommandItem struct {
	Cmd            string            `json:"cmd,omitempty"`
	Argv           []string          `json:"argv,omitempty"`
	Dir            string            `json:"dir,omitempty"`
	Env            map[string]string `json:"env,omitempty"`
	Stdin          string            `json:"stdin,omitempty"`
	TimeoutSec     int               `json:"timeout_sec,omitempty"`
	MaxOutputBytes int               `json:"max_output_bytes,omitempty"`
}

type ExecRequest struct {
	ExecCommandItem
	Commands []ExecCommandItem `json:"commands,omitempty"`
	Parallel *bool             `json:"parallel,omitempty"`
}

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

type ExecResponse struct {
	ExecItemResult
	Results         []ExecItemResult `json:"results,omitempty"`
	TotalDurationUs int64            `json:"total_duration_us"`
	Transport       string           `json:"transport,omitempty"`
}

type TransferResult struct {
	LocalPath  string `json:"local_path"`
	RemotePath string `json:"remote_path"`
	Direction  string `json:"direction"`
	Size       int64  `json:"size"`
	SHA256     string `json:"sha256,omitempty"`
	Skipped    bool   `json:"skipped"`
	DurationMs int64  `json:"duration_ms"`
}

type SyncRequest struct {
	Direction   string   `json:"direction"` // "push" or "pull"
	LocalDir    string   `json:"local_dir"`
	RemoteDir   string   `json:"remote_dir"`
	Delete      bool     `json:"delete,omitempty"`
	Excludes    []string `json:"excludes,omitempty"`
	Concurrency int      `json:"concurrency,omitempty"`
}

type SyncResult struct {
	Direction   string   `json:"direction"`
	LocalDir    string   `json:"local_dir"`
	RemoteDir   string   `json:"remote_dir"`
	Transferred int      `json:"transferred"`
	Skipped     int      `json:"skipped"`
	Deleted     int      `json:"deleted"`
	BytesMoved  int64    `json:"bytes_moved"`
	DurationMs  int64    `json:"duration_ms"`
	Files       []string `json:"files,omitempty"`
}

func isNotFoundErr(err error) bool {
	var apiErr *APIError
	return errors.As(err, &apiErr) && apiErr.StatusCode == http.StatusNotFound
}

func randomHex(nBytes int) string {
	b := make([]byte, nBytes)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func shellSingleQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}

func (c *Client) ReadFileRange(ctx context.Context, filePath string, opts ReadFileOptions) (FilePreview, error) {
	if strings.TrimSpace(filePath) == "" {
		return FilePreview{}, errors.New("file path is required")
	}
	q := url.Values{}
	q.Set("path", filePath)
	wantRange := opts.Offset > 0 || opts.Limit > 0 || opts.StartLine > 0 || opts.EndLine > 0
	if opts.Offset > 0 {
		q.Set("offset", strconv.FormatInt(opts.Offset, 10))
	}
	if opts.Limit > 0 {
		q.Set("limit", strconv.FormatInt(opts.Limit, 10))
	}
	if opts.StartLine > 0 {
		q.Set("start_line", strconv.Itoa(opts.StartLine))
	}
	if opts.EndLine > 0 {
		q.Set("end_line", strconv.Itoa(opts.EndLine))
	}
	var out FilePreview
	err := c.doJSON(ctx, http.MethodGet, "/api/files/preview?"+q.Encode(), nil, &out)
	if err != nil {
		return FilePreview{}, err
	}

	// Client-side fallback slicing if pre-restart server ignored start_line/offset or truncated at 512 KiB.
	if wantRange && out.TotalLines == 0 && (opts.StartLine > 0 || opts.EndLine > 0 || opts.Offset > 0) {
		raw, modTime, dlErr := c.DownloadBytes(ctx, filePath, 16<<20)
		if dlErr == nil {
			out.Size = int64(len(raw))
			out.ModTime = modTime
			if opts.StartLine > 0 || opts.EndLine > 0 {
				lines := strings.Split(string(raw), "\n")
				if len(lines) > 0 && lines[len(lines)-1] == "" {
					lines = lines[:len(lines)-1]
				}
				total := len(lines)
				sl := max(1, opts.StartLine)
				el := opts.EndLine
				if el <= 0 || el > total {
					el = total
				}
				content := ""
				if sl <= total && sl <= el {
					content = strings.Join(lines[sl-1:el], "\n")
				}
				out.StartLine = sl
				out.EndLine = el
				out.TotalLines = total
				out.Truncated = el < total
				out.Content = content
			} else {
				off := min(int64(len(raw)), max(0, opts.Offset))
				lim := opts.Limit
				if lim <= 0 {
					lim = 512 << 10
				}
				end := min(int64(len(raw)), off+lim)
				out.Offset = off
				out.Content = string(raw[off:end])
				out.Truncated = end < int64(len(raw))
			}
		}
	}
	return out, nil
}

func (c *Client) HashFile(ctx context.Context, filePath string) (FileHashInfo, error) {
	if strings.TrimSpace(filePath) == "" {
		return FileHashInfo{}, errors.New("file path is required")
	}
	var out FileHashInfo
	err := c.doJSON(ctx, http.MethodGet, "/api/files/hash?path="+url.QueryEscape(filePath), nil, &out)
	return out, err
}

func (c *Client) Mkdir(ctx context.Context, dirPath string) error {
	if strings.TrimSpace(dirPath) == "" {
		return errors.New("directory path is required")
	}
	var out map[string]string
	return c.doJSON(ctx, http.MethodPost, "/api/files/mkdir?path="+url.QueryEscape(dirPath), map[string]string{"path": dirPath}, &out)
}

func (c *Client) DeleteFile(ctx context.Context, targetPath string, recursive bool) error {
	if strings.TrimSpace(targetPath) == "" {
		return errors.New("path is required")
	}
	q := url.Values{}
	q.Set("path", targetPath)
	if recursive {
		q.Set("recursive", "1")
	}
	return c.doRequestEx(ctx, http.MethodDelete, "/api/files?"+q.Encode(), nil, "", nil, false, nil)
}

func (c *Client) RenameFile(ctx context.Context, fromPath, toPath string) error {
	if strings.TrimSpace(fromPath) == "" || strings.TrimSpace(toPath) == "" {
		return errors.New("from and to paths are required")
	}
	var out map[string]string
	return c.doJSON(ctx, http.MethodPost, "/api/files/rename", map[string]string{"from": fromPath, "to": toPath}, &out)
}

func (c *Client) DownloadBytes(ctx context.Context, remotePath string, maxBytes int64) ([]byte, int64, error) {
	if c.baseURL == "" || c.token == "" {
		return nil, 0, errors.New("node URL and token are not configured")
	}
	if ctx == nil {
		ctx = context.Background()
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.baseURL+"/api/files/download?path="+url.QueryEscape(remotePath), nil)
	if err != nil {
		return nil, 0, err
	}
	req.Header.Set("Authorization", c.authHeader())
	hc := &http.Client{Transport: c.httpClient.Transport}
	resp, err := hc.Do(req)
	if err != nil {
		return nil, 0, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		msg, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
		return nil, 0, &APIError{StatusCode: resp.StatusCode, Message: strings.TrimSpace(string(msg))}
	}
	modTime, _ := strconv.ParseInt(resp.Header.Get("X-Srv-Mod-Time"), 10, 64)
	var r io.Reader = resp.Body
	if maxBytes > 0 {
		r = io.LimitReader(resp.Body, maxBytes)
	}
	data, err := io.ReadAll(r)
	return data, modTime, err
}

func (c *Client) EditFile(ctx context.Context, req EditFileRequest) (EditFileResult, error) {
	if strings.TrimSpace(req.Path) == "" {
		return EditFileResult{}, errors.New("path is required")
	}
	var out EditFileResult
	err := c.doJSON(ctx, http.MethodPost, "/api/files/edit?path="+url.QueryEscape(req.Path), req, &out)
	if err == nil {
		return out, nil
	}
	if !isNotFoundErr(err) {
		return EditFileResult{}, err
	}

	// Zero-downtime fallback when server has not restarted into /api/files/edit yet.
	t0 := time.Now()
	hunks := req.Edits
	if len(hunks) == 0 && req.Target != "" {
		hunks = []EditHunk{{
			Target:        req.Target,
			Replacement:   req.Replacement,
			AllowMultiple: req.AllowMultiple,
		}}
	}
	if len(hunks) == 0 {
		return EditFileResult{}, errors.New("at least one edit target is required")
	}
	raw, modTime, dlErr := c.DownloadBytes(ctx, req.Path, 16<<20)
	if dlErr != nil {
		return EditFileResult{}, dlErr
	}
	if req.ExpectedModTime > 0 && modTime > 0 && req.ExpectedModTime != modTime {
		return EditFileResult{}, errors.New("file was modified on disk")
	}
	text := string(raw)
	totalRep := 0
	for idx, hk := range hunks {
		if hk.Target == "" {
			return EditFileResult{}, fmt.Errorf("edit #%d target must not be empty", idx+1)
		}
		cnt := strings.Count(text, hk.Target)
		if cnt == 0 {
			return EditFileResult{}, fmt.Errorf("edit #%d target not found in %s", idx+1, req.Path)
		}
		if cnt > 1 && !hk.AllowMultiple {
			return EditFileResult{}, fmt.Errorf("edit #%d target matched %d times (set allow_multiple=true)", idx+1, cnt)
		}
		if hk.AllowMultiple {
			text = strings.ReplaceAll(text, hk.Target, hk.Replacement)
			totalRep += cnt
		} else {
			text = strings.Replace(text, hk.Target, hk.Replacement, 1)
			totalRep++
		}
	}
	if len(text) <= 2<<20 {
		wr, wErr := c.WriteFile(ctx, req.Path, text, modTime)
		if wErr != nil {
			return EditFileResult{}, wErr
		}
		return EditFileResult{
			Path:         wr.Path,
			Size:         wr.Size,
			ModTime:      wr.ModTime,
			Hunks:        len(hunks),
			Replacements: totalRep,
			DurationUs:   time.Since(t0).Microseconds(),
			Fallback:     true,
		}, nil
	}
	if upErr := c.uploadRawStream(ctx, path.Dir(req.Path), path.Base(req.Path), bytes.NewReader([]byte(text)), int64(len(text)), ""); upErr != nil {
		return EditFileResult{}, upErr
	}
	return EditFileResult{
		Path:         req.Path,
		Size:         len(text),
		ModTime:      time.Now().Unix(),
		Hunks:        len(hunks),
		Replacements: totalRep,
		DurationUs:   time.Since(t0).Microseconds(),
		Fallback:     true,
	}, nil
}

type localHashMemo struct {
	size    int64
	modNano int64
	perm    os.FileMode
	shaHex  string
}

const clientHashShards = 32
const clientHashMaxPerShard = 512

type clientHashShard struct {
	mu sync.RWMutex
	m  map[string]localHashMemo
}

var clientLocalHashCache [clientHashShards]clientHashShard

func clientHashShardFor(p string) *clientHashShard {
	var h uint32 = 2166136261
	for i := 0; i < len(p); i++ {
		h ^= uint32(p[i])
		h *= 16777619
	}
	return &clientLocalHashCache[h&(clientHashShards-1)]
}

func localFileSHA256WithInfo(abs string, st os.FileInfo) (shaHex string, size int64, perm os.FileMode, ok bool) {
	if st == nil || st.IsDir() {
		return "", 0, 0, false
	}
	sz := st.Size()
	modNano := st.ModTime().UnixNano()
	modePerm := st.Mode().Perm()
	shard := clientHashShardFor(abs)

	shard.mu.RLock()
	if shard.m != nil {
		if ent, hit := shard.m[abs]; hit && ent.size == sz && ent.modNano == modNano && ent.perm == modePerm {
			shard.mu.RUnlock()
			return ent.shaHex, sz, modePerm, true
		}
	}
	shard.mu.RUnlock()

	f, err := os.Open(abs)
	if err != nil {
		return "", 0, 0, false
	}
	h := sha256.New()
	_, copyErr := io.Copy(h, f)
	_ = f.Close()
	if copyErr != nil {
		return "", 0, 0, false
	}
	digest := hex.EncodeToString(h.Sum(nil))

	shard.mu.Lock()
	if shard.m == nil || len(shard.m) >= clientHashMaxPerShard {
		shard.m = make(map[string]localHashMemo, 64)
	}
	shard.m[abs] = localHashMemo{
		size:    sz,
		modNano: modNano,
		perm:    modePerm,
		shaHex:  digest,
	}
	shard.mu.Unlock()
	return digest, sz, modePerm, true
}

func localFileSHA256(localPath string) (shaHex string, size int64, perm os.FileMode, ok bool) {
	abs, err := filepath.Abs(localPath)
	if err != nil {
		abs = filepath.Clean(localPath)
	}
	st, err := os.Stat(abs)
	if err != nil || st.IsDir() {
		return "", 0, 0, false
	}
	return localFileSHA256WithInfo(abs, st)
}

func looksExecutableBytes(head []byte, name string) bool {
	if len(head) >= 4 && head[0] == 0x7f && head[1] == 'E' && head[2] == 'L' && head[3] == 'F' {
		return true
	}
	if len(head) >= 2 && head[0] == '#' && head[1] == '!' {
		return true
	}
	return strings.HasSuffix(name, ".sh") || strings.HasSuffix(name, ".so")
}

func (c *Client) DownloadToLocal(ctx context.Context, remotePath, localPath string) (TransferResult, error) {
	t0 := time.Now()
	if strings.TrimSpace(remotePath) == "" || strings.TrimSpace(localPath) == "" {
		return TransferResult{}, errors.New("remote_path and local_path are required")
	}
	localAbs, err := filepath.Abs(localPath)
	if err != nil {
		return TransferResult{}, err
	}

	// Zero-copy SHA-256 skip if local file already matches remote!
	if localSHA, localSize, _, ok := localFileSHA256(localAbs); ok {
		if rHash, hErr := c.HashFile(ctx, remotePath); hErr == nil && rHash.Size == localSize && strings.EqualFold(rHash.SHA256, localSHA) {
			return TransferResult{
				LocalPath:  localAbs,
				RemotePath: remotePath,
				Direction:  "download",
				Size:       localSize,
				SHA256:     localSHA,
				Skipped:    true,
				DurationMs: time.Since(t0).Milliseconds(),
			}, nil
		}
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.baseURL+"/api/files/download?path="+url.QueryEscape(remotePath), nil)
	if err != nil {
		return TransferResult{}, err
	}
	req.Header.Set("Authorization", c.authHeader())
	hc := &http.Client{Transport: c.httpClient.Transport}
	resp, err := hc.Do(req)
	if err != nil {
		return TransferResult{}, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		msg, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
		return TransferResult{}, &APIError{StatusCode: resp.StatusCode, Message: strings.TrimSpace(string(msg))}
	}

	dir := filepath.Dir(localAbs)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return TransferResult{}, err
	}
	tmp, err := os.CreateTemp(dir, ".srv-dl-*")
	if err != nil {
		return TransferResult{}, err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)

	hasher := sha256.New()
	var headBuf [8]byte
	headN := 0
	buf := make([]byte, 128<<10)
	var written int64
	for {
		n, rErr := resp.Body.Read(buf)
		if n > 0 {
			if headN < len(headBuf) {
				copied := copy(headBuf[headN:], buf[:n])
				headN += copied
			}
			if _, wErr := tmp.Write(buf[:n]); wErr != nil {
				_ = tmp.Close()
				return TransferResult{}, wErr
			}
			_, _ = hasher.Write(buf[:n])
			written += int64(n)
		}
		if rErr != nil {
			if errors.Is(rErr, io.EOF) {
				break
			}
			_ = tmp.Close()
			return TransferResult{}, rErr
		}
	}
	if err := tmp.Close(); err != nil {
		return TransferResult{}, err
	}

	perm := os.FileMode(0o644)
	if st, statErr := os.Stat(localAbs); statErr == nil && !st.IsDir() {
		perm = st.Mode().Perm()
	}
	if rawMode := strings.TrimSpace(resp.Header.Get("X-Srv-File-Mode")); rawMode != "" {
		if parsed, pErr := strconv.ParseUint(rawMode, 8, 32); pErr == nil && parsed > 0 {
			perm = os.FileMode(parsed) & 0o777
		}
	} else if looksExecutableBytes(headBuf[:headN], filepath.Base(localAbs)) {
		perm = 0o755
	}
	_ = os.Chmod(tmpName, perm)
	if err := os.Rename(tmpName, localAbs); err != nil {
		return TransferResult{}, err
	}

	return TransferResult{
		LocalPath:  localAbs,
		RemotePath: remotePath,
		Direction:  "download",
		Size:       written,
		SHA256:     hex.EncodeToString(hasher.Sum(nil)),
		Skipped:    false,
		DurationMs: time.Since(t0).Milliseconds(),
	}, nil
}

func (c *Client) uploadRawStream(ctx context.Context, remoteDir, remoteName string, r io.Reader, size int64, modeOctal string) error {
	if size <= 95<<20 {
		q := url.Values{}
		q.Set("dir", remoteDir)
		q.Set("name", remoteName)
		if modeOctal != "" {
			q.Set("mode", modeOctal)
		}
		var out map[string]any
		return c.doRequestEx(ctx, http.MethodPost, "/api/files/upload?"+q.Encode(), r, "application/octet-stream", nil, true, &out)
	}

	// Chunked upload for large >95 MiB binaries/assets
	var initResp struct {
		UploadID  string `json:"upload_id"`
		ChunkSize int64  `json:"chunk_size"`
	}
	if err := c.doJSON(ctx, http.MethodPost, "/api/files/upload-init", map[string]any{
		"dir":  remoteDir,
		"name": remoteName,
		"size": size,
	}, &initResp); err != nil {
		return err
	}
	chunkSz := initResp.ChunkSize
	if chunkSz <= 0 {
		chunkSz = 4 << 20
	}
	buf := make([]byte, chunkSz)
	var offset int64
	for offset < size {
		want := min(int64(len(buf)), size-offset)
		n, rErr := io.ReadFull(r, buf[:want])
		if rErr != nil && !errors.Is(rErr, io.ErrUnexpectedEOF) && !errors.Is(rErr, io.EOF) {
			return rErr
		}
		if n == 0 {
			break
		}
		q := url.Values{}
		q.Set("id", initResp.UploadID)
		q.Set("offset", strconv.FormatInt(offset, 10))
		if err := c.doRequestEx(ctx, http.MethodPut, "/api/files/upload-chunk?"+q.Encode(), bytes.NewReader(buf[:n]), "application/octet-stream", nil, true, nil); err != nil {
			return err
		}
		offset += int64(n)
	}
	var commitOut map[string]any
	return c.doJSON(ctx, http.MethodPost, "/api/files/upload-commit", map[string]any{
		"id":   initResp.UploadID,
		"mode": modeOctal,
	}, &commitOut)
}

func (c *Client) UploadFromLocal(ctx context.Context, localPath, remotePath, modeOverride string) (TransferResult, error) {
	t0 := time.Now()
	if strings.TrimSpace(localPath) == "" || strings.TrimSpace(remotePath) == "" {
		return TransferResult{}, errors.New("local_path and remote_path are required")
	}
	localSHA, localSize, localPerm, ok := localFileSHA256(localPath)
	if !ok {
		return TransferResult{}, fmt.Errorf("local file not found or is a directory: %s", localPath)
	}

	modeStr := strings.TrimSpace(modeOverride)
	if modeStr == "" {
		modeStr = fmt.Sprintf("%04o", localPerm)
	}

	// Zero-copy SHA-256 skip if remote file already matches!
	if rHash, hErr := c.HashFile(ctx, remotePath); hErr == nil && rHash.Size == localSize && strings.EqualFold(rHash.SHA256, localSHA) {
		return TransferResult{
			LocalPath:  localPath,
			RemotePath: remotePath,
			Direction:  "upload",
			Size:       localSize,
			SHA256:     localSHA,
			Skipped:    true,
			DurationMs: time.Since(t0).Milliseconds(),
		}, nil
	}

	cleanRemote := path.Clean(remotePath)
	remoteDir := path.Dir(cleanRemote)
	remoteName := path.Base(cleanRemote)
	_ = c.Mkdir(ctx, remoteDir)

	f, err := os.Open(localPath)
	if err != nil {
		return TransferResult{}, err
	}
	defer f.Close()

	if err := c.uploadRawStream(ctx, remoteDir, remoteName, f, localSize, modeStr); err != nil {
		return TransferResult{}, err
	}
	// If pre-restart server ignored ?mode=0755 on upload and file needs +x, chmod it cleanly if executable.
	if localPerm&0o111 != 0 {
		if rHash, hErr := c.HashFile(ctx, cleanRemote); hErr == nil && rHash.Mode == "" {
			_, _ = c.Exec(ctx, ExecRequest{
				ExecCommandItem: ExecCommandItem{
					Cmd:        "chmod " + modeStr + " " + shellSingleQuote(cleanRemote),
					Dir:        remoteDir,
					TimeoutSec: 10,
				},
			})
		}
	}

	return TransferResult{
		LocalPath:  localPath,
		RemotePath: cleanRemote,
		Direction:  "upload",
		Size:       localSize,
		SHA256:     localSHA,
		Skipped:    false,
		DurationMs: time.Since(t0).Milliseconds(),
	}, nil
}

func matchesAnyExclude(relPath, baseName string, excludes []string) bool {
	if baseName == ".git" || strings.HasPrefix(baseName, ".srv-upload-") || strings.HasPrefix(baseName, ".srv-dl-") || strings.HasPrefix(baseName, ".srv-edit-") || strings.HasPrefix(baseName, ".srv-chunk-") {
		return true
	}
	for _, pat := range excludes {
		pat = strings.TrimSpace(pat)
		if pat == "" {
			continue
		}
		if pat == baseName || pat == relPath {
			return true
		}
		if ok, _ := path.Match(pat, baseName); ok {
			return true
		}
		if ok, _ := path.Match(pat, relPath); ok {
			return true
		}
		trimmed := strings.Trim(pat, "/")
		if trimmed != "" && (relPath == trimmed || strings.HasPrefix(relPath, trimmed+"/")) {
			return true
		}
	}
	return false
}

func (c *Client) listRemoteTree(ctx context.Context, rootDir string, excludes []string) (map[string]FileEntry, error) {
	out := map[string]FileEntry{}
	type qNode struct {
		abs string
		rel string
	}
	queue := []qNode{{abs: path.Clean(rootDir), rel: ""}}
	for len(queue) > 0 {
		cur := queue[0]
		queue = queue[1:]
		listing, err := c.ListFiles(ctx, cur.abs, true)
		if err != nil {
			if isNotFoundErr(err) && cur.rel == "" {
				return out, nil
			}
			return nil, err
		}
		for _, ent := range listing.Entries {
			rel := ent.Name
			if cur.rel != "" {
				rel = cur.rel + "/" + ent.Name
			}
			if matchesAnyExclude(rel, ent.Name, excludes) {
				continue
			}
			if ent.IsDir {
				queue = append(queue, qNode{abs: path.Join(cur.abs, ent.Name), rel: rel})
			} else {
				out[rel] = ent
			}
		}
	}
	return out, nil
}

type remoteManifestEntry struct {
	Rel     string `json:"rel"`
	Size    int64  `json:"size"`
	ModTime int64  `json:"mod_time"`
	Mode    string `json:"mode,omitempty"`
	SHA256  string `json:"sha256,omitempty"`
}

type remoteManifestResponse struct {
	Root    string                `json:"root"`
	Exists  bool                  `json:"exists"`
	Matched bool                  `json:"matched,omitempty"`
	Digest  string                `json:"digest,omitempty"`
	Count   int                   `json:"count,omitempty"`
	Files   []remoteManifestEntry `json:"files"`
}

func mixManifestTuple(acc *[4]uint64, rel string, size int64, shaHex string) {
	var h uint64 = 14695981039346656037
	for i := 0; i < len(rel); i++ {
		h ^= uint64(rel[i])
		h *= 1099511628211
	}
	h ^= uint64(size)
	h *= 1099511628211
	for i := 0; i < len(shaHex); i++ {
		c := shaHex[i]
		if c >= 'A' && c <= 'F' {
			c += 'a' - 'A'
		}
		h ^= uint64(c)
		h *= 1099511628211
	}
	h ^= h >> 33
	h *= 0xff51afd7ed558ccd
	h ^= h >> 33
	acc[0] += h
	acc[1] ^= h
	acc[2] += h * 0xc4ceb9fe1a85ec53
	acc[3] ^= (h << 19) | (h >> 45)
}

func (c *Client) fetchRemoteManifest(ctx context.Context, rootDir string, excludes []string, knownDigest string, knownCount int) (map[string]remoteManifestEntry, bool, bool, bool, error) {
	var resp remoteManifestResponse
	body := map[string]any{
		"path":        path.Clean(rootDir),
		"with_hashes": true,
	}
	if len(excludes) > 0 {
		body["excludes"] = excludes
	}
	if knownDigest != "" {
		body["known_digest"] = knownDigest
		body["known_count"] = knownCount
	}
	err := c.doJSON(ctx, http.MethodPost, "/api/files/manifest", body, &resp)
	if err != nil {
		if isNotFoundErr(err) {
			return nil, false, false, false, nil
		}
		return nil, false, false, false, err
	}
	if resp.Matched {
		return nil, resp.Exists, true, true, nil
	}
	out := make(map[string]remoteManifestEntry, len(resp.Files))
	for _, f := range resp.Files {
		out[f.Rel] = f
	}
	return out, resp.Exists, false, true, nil
}

func (c *Client) uploadKnownLocal(ctx context.Context, localPath, remoteDir, remoteName, localSHA string, localSize int64, localPerm os.FileMode) (TransferResult, error) {
	t0 := time.Now()
	modeStr := fmt.Sprintf("%04o", localPerm)
	cleanRemote := path.Join(remoteDir, remoteName)
	f, err := os.Open(localPath)
	if err != nil {
		return TransferResult{}, err
	}
	defer f.Close()
	if err := c.uploadRawStream(ctx, remoteDir, remoteName, f, localSize, modeStr); err != nil {
		return TransferResult{}, err
	}
	return TransferResult{
		LocalPath:  localPath,
		RemotePath: cleanRemote,
		Direction:  "upload",
		Size:       localSize,
		SHA256:     localSHA,
		Skipped:    false,
		DurationMs: time.Since(t0).Milliseconds(),
	}, nil
}

func (c *Client) SyncDir(ctx context.Context, req SyncRequest) (SyncResult, error) {
	t0 := time.Now()
	dirMode := strings.ToLower(strings.TrimSpace(req.Direction))
	if dirMode != "push" && dirMode != "pull" {
		return SyncResult{}, errors.New(`direction must be "push" or "pull"`)
	}
	if strings.TrimSpace(req.LocalDir) == "" || strings.TrimSpace(req.RemoteDir) == "" {
		return SyncResult{}, errors.New("local_dir and remote_dir are required")
	}
	localRoot, err := filepath.Abs(req.LocalDir)
	if err != nil {
		return SyncResult{}, err
	}
	remoteRoot := path.Clean(req.RemoteDir)
	workers := req.Concurrency
	if workers <= 0 {
		workers = 12
	}
	if workers > 32 {
		workers = 32
	}

	res := SyncResult{
		Direction: dirMode,
		LocalDir:  localRoot,
		RemoteDir: remoteRoot,
	}

	var jobs []syncJob
	localRelSet := map[string]bool{}
	neededRemoteDirs := map[string]bool{}

	if dirMode == "push" {
		type localCandidate struct {
			rel       string
			localPath string
			shaHex    string
			size      int64
			perm      os.FileMode
		}
		prefixLen := len(localRoot)
		if localRoot != string(filepath.Separator) {
			prefixLen++
		}
		hasExcludes := len(req.Excludes) > 0
		var localCands []localCandidate
		var digestAcc [4]uint64

		walkErr := filepath.WalkDir(localRoot, func(p string, d os.DirEntry, wErr error) error {
			if wErr != nil {
				return wErr
			}
			if p == localRoot {
				return nil
			}
			name := d.Name()
			if !hasExcludes {
				if name == ".git" || strings.HasPrefix(name, ".srv-upload-") || strings.HasPrefix(name, ".srv-dl-") || strings.HasPrefix(name, ".srv-edit-") || strings.HasPrefix(name, ".srv-chunk-") {
					if d.IsDir() {
						return filepath.SkipDir
					}
					return nil
				}
			}
			if len(p) < prefixLen {
				return nil
			}
			rel := filepath.ToSlash(p[prefixLen:])
			if hasExcludes && matchesAnyExclude(rel, name, req.Excludes) {
				if d.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if d.IsDir() {
				return nil
			}
			info, err := d.Info()
			if err != nil || !info.Mode().IsRegular() {
				return nil
			}
			shaHex, sz, perm, ok := localFileSHA256WithInfo(p, info)
			if !ok {
				return fmt.Errorf("local file unreadable: %s", p)
			}
			mixManifestTuple(&digestAcc, rel, sz, shaHex)
			localCands = append(localCands, localCandidate{
				rel:       rel,
				localPath: p,
				shaHex:    shaHex,
				size:      sz,
				perm:      perm,
			})
			return nil
		})
		if walkErr != nil {
			return SyncResult{}, walkErr
		}

		localDigest := ""
		if len(localCands) > 0 {
			localDigest = fmt.Sprintf("%016x%016x%016x%016x", digestAcc[0], digestAcc[1], digestAcc[2], digestAcc[3])
		}
		manifestMap, remoteExists, matchedAll, hasFastManifest, manErr := c.fetchRemoteManifest(ctx, remoteRoot, req.Excludes, localDigest, len(localCands))
		if manErr == nil && hasFastManifest && matchedAll {
			// Exact 256-bit SHA-256 tree digest match (and exact file count match -> 0 remote extras to delete)!
			res.Skipped = len(localCands)
			res.DurationMs = time.Since(t0).Milliseconds()
			return res, nil
		}

		if req.Delete {
			localRelSet = make(map[string]bool, len(localCands))
			for _, lc := range localCands {
				localRelSet[lc.rel] = true
			}
		}

		var remoteTree map[string]FileEntry
		if !hasFastManifest {
			remoteTree, _ = c.listRemoteTree(ctx, remoteRoot, req.Excludes)
			if err := c.Mkdir(ctx, remoteRoot); err != nil {
				return SyncResult{}, err
			}
			for _, lc := range localCands {
				jobs = append(jobs, syncJob{
					rel:        lc.rel,
					localPath:  lc.localPath,
					remotePath: path.Join(remoteRoot, lc.rel),
				})
			}
		} else {
			existingRemoteDirs := map[string]bool{}
			if remoteExists {
				existingRemoteDirs[remoteRoot] = true
				for rel := range manifestMap {
					d := path.Dir(path.Join(remoteRoot, rel))
					for d != "." && d != "/" && len(d) >= len(remoteRoot) {
						if existingRemoteDirs[d] {
							break
						}
						existingRemoteDirs[d] = true
						d = path.Dir(d)
					}
				}
			}
			for _, lc := range localCands {
				if rem, exists := manifestMap[lc.rel]; exists && rem.Size == lc.size && rem.SHA256 != "" && strings.EqualFold(rem.SHA256, lc.shaHex) {
					res.Skipped++
					continue
				}
				rPath := path.Join(remoteRoot, lc.rel)
				rDir := path.Dir(rPath)
				jobs = append(jobs, syncJob{
					rel:        lc.rel,
					localPath:  lc.localPath,
					remotePath: rPath,
					remoteDir:  rDir,
					remoteName: path.Base(rPath),
					localSHA:   lc.shaHex,
					localSize:  lc.size,
					localPerm:  lc.perm,
					knownLocal: true,
				})
				if !existingRemoteDirs[rDir] {
					neededRemoteDirs[rDir] = true
				}
			}
			if !remoteExists && len(jobs) == 0 {
				neededRemoteDirs[remoteRoot] = true
			}
		}

		if len(neededRemoteDirs) > 0 {
			dirs := make([]string, 0, len(neededRemoteDirs))
			for d := range neededRemoteDirs {
				dirs = append(dirs, d)
			}
			sort.Strings(dirs)
			for _, d := range dirs {
				if err := c.Mkdir(ctx, d); err != nil {
					return SyncResult{}, err
				}
			}
		}

		if len(jobs) > 0 {
			if err := c.runSyncJobs(ctx, dirMode, workers, jobs, &res); err != nil {
				return res, err
			}
		}

		if req.Delete {
			if hasFastManifest {
				for rel := range manifestMap {
					if !localRelSet[rel] {
						if c.DeleteFile(ctx, path.Join(remoteRoot, rel), false) == nil {
							res.Deleted++
						}
					}
				}
			} else if remoteTree != nil {
				for rel := range remoteTree {
					if !localRelSet[rel] {
						if c.DeleteFile(ctx, path.Join(remoteRoot, rel), false) == nil {
							res.Deleted++
						}
					}
				}
			}
		}

		sort.Strings(res.Files)
		res.DurationMs = time.Since(t0).Milliseconds()
		return res, nil
	}

	// Pull mode
	manifestMap, remoteExists, _, hasFastManifest, manErr := c.fetchRemoteManifest(ctx, remoteRoot, req.Excludes, "", 0)
	if manErr != nil {
		return SyncResult{}, manErr
	}
	var remoteTree map[string]FileEntry
	if !hasFastManifest {
		remoteTree, err = c.listRemoteTree(ctx, remoteRoot, req.Excludes)
		if err != nil {
			return SyncResult{}, err
		}
	} else if !remoteExists {
		return SyncResult{}, &APIError{StatusCode: http.StatusNotFound, Message: "remote directory not found"}
	}

	if err := os.MkdirAll(localRoot, 0o755); err != nil {
		return SyncResult{}, err
	}
	if hasFastManifest {
		rels := make([]string, 0, len(manifestMap))
		for rel := range manifestMap {
			rels = append(rels, rel)
		}
		sort.Strings(rels)
		for _, rel := range rels {
			rem := manifestMap[rel]
			lPath := filepath.Join(localRoot, filepath.FromSlash(rel))
			if rem.SHA256 != "" {
				if lSHA, lSize, _, ok := localFileSHA256(lPath); ok && lSize == rem.Size && strings.EqualFold(lSHA, rem.SHA256) {
					res.Skipped++
					continue
				}
			}
			jobs = append(jobs, syncJob{
				rel:        rel,
				localPath:  lPath,
				remotePath: path.Join(remoteRoot, rel),
			})
		}
	} else {
		rels := make([]string, 0, len(remoteTree))
		for rel := range remoteTree {
			rels = append(rels, rel)
		}
		sort.Strings(rels)
		for _, rel := range rels {
			jobs = append(jobs, syncJob{
				rel:        rel,
				localPath:  filepath.Join(localRoot, filepath.FromSlash(rel)),
				remotePath: path.Join(remoteRoot, rel),
			})
		}
	}

	if len(jobs) > 0 {
		if err := c.runSyncJobs(ctx, dirMode, workers, jobs, &res); err != nil {
			return res, err
		}
	}

	if req.Delete {
		_ = filepath.WalkDir(localRoot, func(p string, d os.DirEntry, wErr error) error {
			if wErr != nil || p == localRoot {
				return nil
			}
			rel := filepath.ToSlash(mustRel(localRoot, p))
			if matchesAnyExclude(rel, d.Name(), req.Excludes) {
				if d.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if !d.IsDir() {
				exists := false
				if hasFastManifest {
					_, exists = manifestMap[rel]
				} else {
					_, exists = remoteTree[rel]
				}
				if !exists {
					if os.Remove(p) == nil {
						res.Deleted++
					}
				}
			}
			return nil
		})
	}

	sort.Strings(res.Files)
	res.DurationMs = time.Since(t0).Milliseconds()
	return res, nil
}

type syncJob struct {
	rel        string
	localPath  string
	remotePath string
	remoteDir  string
	remoteName string
	localSHA   string
	localSize  int64
	localPerm  os.FileMode
	knownLocal bool
}

func (c *Client) runSyncJobs(ctx context.Context, dirMode string, workers int, jobs []syncJob, res *SyncResult) error {
	sem := make(chan struct{}, workers)
	var mu sync.Mutex
	var wg sync.WaitGroup
	var firstErr error

	for _, job := range jobs {
		wg.Add(1)
		go func(jb syncJob) {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()

			mu.Lock()
			failed := firstErr != nil
			mu.Unlock()
			if failed {
				return
			}

			var tr TransferResult
			var tErr error
			if dirMode == "push" {
				if jb.knownLocal {
					tr, tErr = c.uploadKnownLocal(ctx, jb.localPath, jb.remoteDir, jb.remoteName, jb.localSHA, jb.localSize, jb.localPerm)
				} else {
					tr, tErr = c.UploadFromLocal(ctx, jb.localPath, jb.remotePath, "")
				}
			} else {
				tr, tErr = c.DownloadToLocal(ctx, jb.remotePath, jb.localPath)
			}
			mu.Lock()
			defer mu.Unlock()
			if tErr != nil {
				if firstErr == nil {
					firstErr = tErr
				}
				return
			}
			if tr.Skipped {
				res.Skipped++
			} else {
				res.Transferred++
				res.BytesMoved += tr.Size
				if len(res.Files) < 64 {
					res.Files = append(res.Files, jb.rel)
				}
			}
		}(job)
	}
	wg.Wait()
	return firstErr
}

func mustRel(base, target string) string {
	r, err := filepath.Rel(base, target)
	if err != nil {
		return target
	}
	return r
}

func (c *Client) ensureFallbackRunnerSession(ctx context.Context) (string, error) {
	runnerMu.Lock()
	cached := runnerCache[c.baseURL]
	runnerMu.Unlock()

	rows, err := c.ListSessions(ctx, false)
	if err != nil {
		return "", err
	}
	if cached != "" {
		for _, r := range rows {
			if r.ID == cached && !r.Exited {
				return cached, nil
			}
		}
	}
	for _, r := range rows {
		if r.Name == runnerSessionName && !r.Exited {
			runnerMu.Lock()
			runnerCache[c.baseURL] = r.ID
			runnerMu.Unlock()
			return r.ID, nil
		}
	}

	created, err := c.CreateSession(ctx, CreateRequest{
		Host:  "local",
		Dir:   "~",
		Agent: "shell",
		Name:  runnerSessionName,
		Cols:  160,
		Rows:  24,
	})
	if err != nil {
		return "", err
	}
	runnerMu.Lock()
	runnerCache[c.baseURL] = created.ID
	runnerMu.Unlock()
	return created.ID, nil
}

func (c *Client) execSingleFallback(ctx context.Context, item ExecCommandItem) (ExecItemResult, error) {
	hasArgv := len(item.Argv) > 0 && strings.TrimSpace(item.Argv[0]) != ""
	hasCmd := strings.TrimSpace(item.Cmd) != ""
	if !hasArgv && !hasCmd {
		return ExecItemResult{}, errors.New("either cmd or argv is required")
	}

	sid, err := c.ensureFallbackRunnerSession(ctx)
	if err != nil {
		return ExecItemResult{}, err
	}

	nonce := randomHex(8)
	baseTmp := "/tmp/.srv-ex-" + nonce
	scriptPath := baseTmp + ".sh"
	stdinPath := baseTmp + ".in"
	outPath := baseTmp + ".out"
	errPath := baseTmp + ".err"
	donePath := baseTmp + ".done"

	var sb strings.Builder
	sb.WriteString("#!/usr/bin/env bash\n")
	if strings.TrimSpace(item.Dir) != "" && item.Dir != "~" {
		sb.WriteString("cd " + shellSingleQuote(item.Dir) + " || exit 126\n")
	}
	for k, val := range item.Env {
		k = strings.TrimSpace(k)
		if k != "" && !strings.Contains(k, "=") {
			sb.WriteString("export " + k + "=" + shellSingleQuote(val) + "\n")
		}
	}
	if hasArgv {
		var quoted []string
		for _, a := range item.Argv {
			quoted = append(quoted, shellSingleQuote(a))
		}
		sb.WriteString(strings.Join(quoted, " "))
	} else {
		sb.WriteString(item.Cmd)
	}
	sb.WriteString("\n")

	if _, err := c.WriteFile(ctx, scriptPath, sb.String(), 0); err != nil {
		return ExecItemResult{}, err
	}
	if item.Stdin != "" {
		if _, err := c.WriteFile(ctx, stdinPath, item.Stdin, 0); err != nil {
			_ = c.DeleteFile(ctx, scriptPath, false)
			return ExecItemResult{}, err
		}
	}

	defer func() {
		bg := context.Background()
		_ = c.DeleteFile(bg, scriptPath, false)
		_ = c.DeleteFile(bg, outPath, false)
		_ = c.DeleteFile(bg, errPath, false)
		_ = c.DeleteFile(bg, donePath, false)
		if item.Stdin != "" {
			_ = c.DeleteFile(bg, stdinPath, false)
		}
	}()

	stdinRedir := "</dev/null"
	if item.Stdin != "" {
		stdinRedir = "<" + shellSingleQuote(stdinPath)
	}
	// Run inside background subshell `( ... ) &` so concurrent Exec calls on the same runner never block each other!
	trigger := fmt.Sprintf(
		"( t0=$(date +%%s%%6N 2>/dev/null || echo 0); /bin/bash %s %s >%s 2>%s; ec=$?; t1=$(date +%%s%%6N 2>/dev/null || echo 0); printf '%%d\\n%%d\\n' \"$ec\" \"$((t1 - t0))\" >%s.tmp && mv -f %s.tmp %s ) >/dev/null 2>&1 &\n",
		shellSingleQuote(scriptPath),
		stdinRedir,
		shellSingleQuote(outPath),
		shellSingleQuote(errPath),
		shellSingleQuote(donePath),
		shellSingleQuote(donePath),
		shellSingleQuote(donePath),
	)

	tStart := time.Now()
	if err := c.SendInput(ctx, sid, "raw", trigger, ""); err != nil {
		return ExecItemResult{}, err
	}

	timeoutSec := item.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = 120
	}
	deadline := time.Now().Add(time.Duration(timeoutSec) * time.Second)
	sleepDur := 8 * time.Millisecond

	for {
		if time.Now().After(deadline) {
			return ExecItemResult{
				ExitCode:   124,
				TimedOut:   true,
				DurationUs: time.Since(tStart).Microseconds(),
				DurationMs: float64(time.Since(tStart).Microseconds()) / 1000.0,
			}, nil
		}
		prev, pErr := c.ReadFile(ctx, donePath)
		if pErr == nil {
			parts := strings.Split(strings.TrimSpace(prev.Content), "\n")
			exitCode, _ := strconv.Atoi(strings.TrimSpace(parts[0]))
			var durUs int64
			if len(parts) > 1 {
				durUs, _ = strconv.ParseInt(strings.TrimSpace(parts[1]), 10, 64)
			}
			if durUs <= 0 {
				durUs = time.Since(tStart).Microseconds()
			}
			maxOut := int64(item.MaxOutputBytes)
			if maxOut <= 0 {
				maxOut = 1 << 20
			}
			stdoutBytes, _, _ := c.DownloadBytes(ctx, outPath, maxOut)
			stderrBytes, _, _ := c.DownloadBytes(ctx, errPath, maxOut)
			return ExecItemResult{
				ExitCode:   exitCode,
				Stdout:     string(stdoutBytes),
				Stderr:     string(stderrBytes),
				DurationUs: durUs,
				DurationMs: float64(durUs) / 1000.0,
				Dir:        item.Dir,
			}, nil
		}
		select {
		case <-ctx.Done():
			return ExecItemResult{}, ctx.Err()
		case <-time.After(sleepDur):
			if sleepDur < 60*time.Millisecond {
				sleepDur = min(60*time.Millisecond, sleepDur*3/2)
			}
		}
	}
}

func (c *Client) Exec(ctx context.Context, req ExecRequest) (ExecResponse, error) {
	payload, err := json.Marshal(req)
	if err != nil {
		return ExecResponse{}, err
	}
	var out ExecResponse
	err = c.doRequestEx(ctx, http.MethodPost, "/api/exec", bytes.NewReader(payload), "application/json", nil, true, &out)
	if err == nil {
		out.Transport = "direct_api_exec"
		return out, nil
	}
	if !isNotFoundErr(err) {
		return ExecResponse{}, err
	}

	// Zero-downtime fallback when talking to pre-restart srv-personal worker.
	t0 := time.Now()
	if len(req.Commands) == 0 {
		res, fErr := c.execSingleFallback(ctx, req.ExecCommandItem)
		if fErr != nil {
			return ExecResponse{}, fErr
		}
		return ExecResponse{
			ExecItemResult:  res,
			TotalDurationUs: time.Since(t0).Microseconds(),
			Transport:       "sentinel_runner_fallback",
		}, nil
	}

	items := make([]ExecCommandItem, len(req.Commands))
	for i, cmd := range req.Commands {
		if cmd.Dir == "" {
			cmd.Dir = req.Dir
		}
		if cmd.TimeoutSec <= 0 {
			cmd.TimeoutSec = req.TimeoutSec
		}
		if len(req.Env) > 0 {
			m := make(map[string]string, len(req.Env)+len(cmd.Env))
			for k, v := range req.Env {
				m[k] = v
			}
			for k, v := range cmd.Env {
				m[k] = v
			}
			cmd.Env = m
		}
		items[i] = cmd
	}
	results := make([]ExecItemResult, len(items))
	var wg sync.WaitGroup
	var mu sync.Mutex
	var firstErr error
	for i, it := range items {
		wg.Add(1)
		go func(idx int, spec ExecCommandItem) {
			defer wg.Done()
			r, e := c.execSingleFallback(ctx, spec)
			mu.Lock()
			defer mu.Unlock()
			if e != nil && firstErr == nil {
				firstErr = e
				return
			}
			results[idx] = r
		}(i, it)
	}
	wg.Wait()
	if firstErr != nil {
		return ExecResponse{}, firstErr
	}
	agg := 0
	for _, r := range results {
		if r.ExitCode != 0 {
			agg = r.ExitCode
			break
		}
	}
	tot := time.Since(t0).Microseconds()
	return ExecResponse{
		ExecItemResult: ExecItemResult{
			ExitCode:   agg,
			DurationUs: tot,
			DurationMs: float64(tot) / 1000.0,
		},
		Results:         results,
		TotalDurationUs: tot,
		Transport:       "sentinel_runner_fallback",
	}, nil
}
