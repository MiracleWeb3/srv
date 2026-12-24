//go:build !windows

package web

import (
	"compress/flate"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

const (
	maxFileUploadBytes     = 100 << 20 // 100 MiB legacy single-POST upload
	maxChunkedUploadBytes  = 16 << 30  // 16 GiB parallel chunked upload
	maxChunkBytes          = 16 << 20  // 16 MiB per chunk
	defaultUploadChunkSize = 2 << 20   // 2 MiB
	maxFilePreviewBytes    = 512 << 10 // 512 KiB
	maxRangedPreviewBytes  = 2 << 20   // 2 MiB ranged read window
	maxLineSliceFileBytes  = 16 << 20  // 16 MiB line-ranged read / surgical edit ceiling
	maxFileWriteBytes      = 2 << 20   // 2 MiB
)

type chunkedUpload struct {
	id        string
	dir       string
	dst       string
	tmpPath   string
	size      int64
	viewerID  string
	createdAt time.Time
	lastTouch time.Time
}

type fileEntry struct {
	Name    string `json:"name"`
	IsDir   bool   `json:"is_dir"`
	Size    int64  `json:"size"`
	Mode    string `json:"mode"`
	ModTime int64  `json:"mod_time"`
}

type fileListing struct {
	Path    string      `json:"path"`
	Parent  string      `json:"parent"`
	Entries []fileEntry `json:"entries"`
}

func parseOptionalPermMode(raw string, existingDst string, fallback os.FileMode) os.FileMode {
	s := strings.TrimSpace(raw)
	if s != "" {
		s = strings.TrimPrefix(strings.TrimPrefix(s, "0o"), "0O")
		if v, err := strconv.ParseUint(s, 8, 32); err == nil && v > 0 {
			perm := os.FileMode(v) & 0o777
			if perm != 0 {
				return perm
			}
		}
	}
	if existingDst != "" {
		if st, err := os.Stat(existingDst); err == nil && !st.IsDir() {
			return st.Mode().Perm()
		}
	}
	return fallback
}

func (h *hub) resolveFilePath(rawPath string, v viewer) (abs string, home string, err error) {
	home, err = os.UserHomeDir()
	if err != nil {
		return "", "", errors.New("failed to resolve home directory")
	}
	rawPath = strings.TrimSpace(rawPath)
	if rawPath == "" {
		if v.policy != nil && len(v.policy.AllowedDirs) > 0 {
			rawPath = v.policy.AllowedDirs[0]
		} else {
			rawPath = "~"
		}
	}
	if len(rawPath) > 4096 || !config.Valid(rawPath) {
		return "", home, errors.New("invalid path")
	}
	if v.policy != nil {
		resolved, ok := resolveAllowedPath(home, rawPath, v.policy.AllowedDirs)
		if !ok {
			return "", home, errForbiddenPath
		}
		return resolved, home, nil
	}
	return filepath.Clean(absoluteFolder(home, rawPath)), home, nil
}

var errForbiddenPath = errors.New("path forbidden by access policy")

func writePathError(w http.ResponseWriter, err error) {
	if errors.Is(err, errForbiddenPath) {
		http.Error(w, err.Error(), http.StatusForbidden)
		return
	}
	if os.IsNotExist(err) {
		http.Error(w, "file or directory not found", http.StatusNotFound)
		return
	}
	http.Error(w, err.Error(), http.StatusBadRequest)
}

func (h *hub) handleFiles(w http.ResponseWriter, r *http.Request, parts []string, v viewer) {
	sub := ""
	if len(parts) > 1 {
		sub = parts[1]
	}
	switch {
	case sub == "" && r.Method == http.MethodGet:
		h.listFiles(w, r, v)
	case sub == "" && r.Method == http.MethodDelete:
		h.deleteFile(w, r, v)
	case sub == "download" && (r.Method == http.MethodGet || r.Method == http.MethodHead):
		h.downloadFile(w, r, v)
	case sub == "hash" && r.Method == http.MethodGet:
		h.hashFile(w, r, v)
	case sub == "preview" && r.Method == http.MethodGet:
		h.previewFile(w, r, v)
	case sub == "watch" && r.Method == http.MethodGet:
		h.watchFile(w, r, v)
	case sub == "activity" && r.Method == http.MethodGet:
		h.watchDirActivity(w, r, v)
	case sub == "upload" && r.Method == http.MethodPost:
		h.uploadFile(w, r, v)
	case sub == "upload-init" && r.Method == http.MethodPost:
		h.uploadInit(w, r, v)
	case sub == "upload-chunk" && r.Method == http.MethodPut:
		h.uploadChunk(w, r, v)
	case sub == "upload-commit" && r.Method == http.MethodPost:
		h.uploadCommit(w, r, v)
	case sub == "upload-abort" && r.Method == http.MethodDelete:
		h.uploadAbort(w, r, v)
	case sub == "p2p-ticket" && r.Method == http.MethodPost:
		h.issueP2PTicket(w, r, v)
	case sub == "write" && r.Method == http.MethodPost:
		h.writeFile(w, r, v)
	case sub == "edit" && r.Method == http.MethodPost:
		h.editFile(w, r, v)
	case sub == "mkdir" && r.Method == http.MethodPost:
		h.mkdirFile(w, r, v)
	case sub == "manifest" && r.Method == http.MethodPost:
		h.manifestFiles(w, r, v)
	case sub == "rename" && r.Method == http.MethodPost:
		h.renameFile(w, r, v)
	default:
		missing(w)
	}
}

func (h *hub) listFiles(w http.ResponseWriter, r *http.Request, v viewer) {
	abs, home, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	showHidden := r.URL.Query().Get("hidden") == "1"
	items, err := os.ReadDir(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	entries := make([]fileEntry, 0, len(items))
	for _, item := range items {
		name := item.Name()
		if !showHidden && strings.HasPrefix(name, ".") {
			continue
		}
		full := filepath.Join(abs, name)
		if v.policy != nil && !pathAllowed(home, full, v.policy.AllowedDirs) {
			continue
		}
		info, err := item.Info()
		if err != nil {
			continue
		}
		isDir := info.IsDir()
		if !isDir && info.Mode()&os.ModeSymlink != 0 {
			if st, err := os.Stat(full); err == nil && st.IsDir() {
				isDir = true
			}
		}
		entries = append(entries, fileEntry{
			Name:    name,
			IsDir:   isDir,
			Size:    info.Size(),
			Mode:    info.Mode().Perm().String(),
			ModTime: info.ModTime().Unix(),
		})
		if len(entries) >= 500 {
			break
		}
	}
	sort.Slice(entries, func(i, j int) bool {
		if entries[i].IsDir != entries[j].IsDir {
			return entries[i].IsDir
		}
		return strings.ToLower(entries[i].Name) < strings.ToLower(entries[j].Name)
	})
	parent := filepath.Dir(abs)
	if v.policy != nil && !pathAllowed(home, parent, v.policy.AllowedDirs) {
		parent = abs
	}
	jsonOut(w, fileListing{Path: abs, Parent: parent, Entries: entries})
}

func (h *hub) downloadFile(w http.ResponseWriter, r *http.Request, v viewer) {
	abs, _, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	st, err := os.Stat(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	if st.IsDir() {
		http.Error(w, "cannot download a directory", http.StatusBadRequest)
		return
	}
	f, err := os.Open(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	defer f.Close()
	base := strings.NewReplacer(`"`, "_", "\r", "", "\n", "").Replace(filepath.Base(abs))
	w.Header().Set("Content-Type", "application/octet-stream")
	w.Header().Set("Content-Disposition", `attachment; filename="`+base+`"`)
	w.Header().Set("Accept-Ranges", "bytes")
	w.Header().Set("X-Srv-File-Size", strconv.FormatInt(st.Size(), 10))
	w.Header().Set("X-Srv-Mod-Time", strconv.FormatInt(st.ModTime().Unix(), 10))
	w.Header().Set("X-Srv-File-Mode", fmt.Sprintf("%04o", st.Mode().Perm()))
	http.ServeContent(w, r, base, st.ModTime(), f)
}

type statHashEntry struct {
	dev     uint64
	ino     uint64
	size    int64
	modNano int64
	shaHex  string
}

const serverHashShards = 32
const serverHashMaxPerShard = 512 // 16,384 memoized file digests total

type serverHashShard struct {
	mu sync.RWMutex
	m  map[string]statHashEntry
}

var serverFileHashCache [serverHashShards]serverHashShard

func serverHashShardFor(p string) *serverHashShard {
	var h uint32 = 2166136261
	for i := 0; i < len(p); i++ {
		h ^= uint32(p[i])
		h *= 16777619
	}
	return &serverFileHashCache[h&(serverHashShards-1)]
}

func computeOrGetCachedFileSHA256(abs string, st os.FileInfo) (string, error) {
	dev, ino := statIdentity(st)
	sz := st.Size()
	modNano := st.ModTime().UnixNano()
	shard := serverHashShardFor(abs)

	shard.mu.RLock()
	if shard.m != nil {
		if ent, ok := shard.m[abs]; ok && ent.dev == dev && ent.ino == ino && ent.size == sz && ent.modNano == modNano {
			shard.mu.RUnlock()
			return ent.shaHex, nil
		}
	}
	shard.mu.RUnlock()

	f, err := os.Open(abs)
	if err != nil {
		return "", err
	}
	hasher := sha256.New()
	_, copyErr := io.Copy(hasher, f)
	_ = f.Close()
	if copyErr != nil {
		return "", copyErr
	}
	shaHex := hex.EncodeToString(hasher.Sum(nil))

	shard.mu.Lock()
	if shard.m == nil || len(shard.m) >= serverHashMaxPerShard {
		shard.m = make(map[string]statHashEntry, 64)
	}
	shard.m[abs] = statHashEntry{
		dev:     dev,
		ino:     ino,
		size:    sz,
		modNano: modNano,
		shaHex:  shaHex,
	}
	shard.mu.Unlock()
	return shaHex, nil
}

func (h *hub) hashFile(w http.ResponseWriter, r *http.Request, v viewer) {
	abs, _, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	st, err := os.Stat(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	if st.IsDir() {
		http.Error(w, "path is a directory", http.StatusBadRequest)
		return
	}
	shaHex, err := computeOrGetCachedFileSHA256(abs, st)
	if err != nil {
		if os.IsNotExist(err) {
			writePathError(w, err)
			return
		}
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	jsonOut(w, map[string]any{
		"path":     abs,
		"size":     st.Size(),
		"mod_time": st.ModTime().Unix(),
		"mode":     fmt.Sprintf("%04o", st.Mode().Perm()),
		"sha256":   shaHex,
	})
}

type manifestFileEntry struct {
	Rel     string `json:"rel"`
	Size    int64  `json:"size"`
	ModTime int64  `json:"mod_time"`
	Mode    string `json:"mode"`
	SHA256  string `json:"sha256,omitempty"`
}

func matchesManifestExclude(relPath, baseName string, excludes []string) bool {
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

func computeManifestDigest(entries []manifestFileEntry) string {
	var acc [4]uint64
	for _, e := range entries {
		var h uint64 = 14695981039346656037
		for i := 0; i < len(e.Rel); i++ {
			h ^= uint64(e.Rel[i])
			h *= 1099511628211
		}
		h ^= uint64(e.Size)
		h *= 1099511628211
		for i := 0; i < len(e.SHA256); i++ {
			c := e.SHA256[i]
			if c >= 'A' && c <= 'F' {
				c += 'a' - 'A'
			}
			h ^= uint64(c)
			h *= 1099511628211
		}
		// Order-independent commutative 256-bit mix across unique relative paths!
		h ^= h >> 33
		h *= 0xff51afd7ed558ccd
		h ^= h >> 33
		acc[0] += h
		acc[1] ^= h
		acc[2] += h * 0xc4ceb9fe1a85ec53
		acc[3] ^= (h << 19) | (h >> 45)
	}
	return fmt.Sprintf("%016x%016x%016x%016x", acc[0], acc[1], acc[2], acc[3])
}

func (h *hub) manifestFiles(w http.ResponseWriter, r *http.Request, v viewer) {
	var req struct {
		Path        string   `json:"path"`
		Excludes    []string `json:"excludes,omitempty"`
		WithHashes  *bool    `json:"with_hashes,omitempty"`
		KnownDigest string   `json:"known_digest,omitempty"`
		KnownCount  int      `json:"known_count,omitempty"`
	}
	if !decode(w, r, &req) {
		return
	}
	abs, home, err := h.resolveFilePath(req.Path, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	st, err := os.Stat(abs)
	if err != nil {
		if os.IsNotExist(err) {
			jsonOut(w, map[string]any{
				"root":   abs,
				"exists": false,
				"files":  []manifestFileEntry{},
			})
			return
		}
		writePathError(w, err)
		return
	}
	if !st.IsDir() {
		http.Error(w, "path is not a directory", http.StatusBadRequest)
		return
	}

	withHashes := true
	if req.WithHashes != nil {
		withHashes = *req.WithHashes
	}

	const maxManifestFiles = 50000
	type candidate struct {
		abs  string
		rel  string
		info os.FileInfo
	}
	prefixLen := len(abs)
	if abs != "/" {
		prefixLen++
	}
	cands := make([]candidate, 0, max(16, req.KnownCount))
	hasExcludes := len(req.Excludes) > 0
	walkErr := filepath.WalkDir(abs, func(p string, d os.DirEntry, wErr error) error {
		if wErr != nil {
			if p == abs {
				return wErr
			}
			return nil
		}
		if p == abs {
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
		if hasExcludes && matchesManifestExclude(rel, name, req.Excludes) {
			if d.IsDir() {
				return filepath.SkipDir
			}
			return nil
		}
		if v.policy != nil && !pathAllowed(home, p, v.policy.AllowedDirs) {
			if d.IsDir() {
				return filepath.SkipDir
			}
			return nil
		}
		if d.IsDir() {
			return nil
		}
		info, iErr := d.Info()
		if iErr != nil || !info.Mode().IsRegular() {
			return nil
		}
		if len(cands) >= maxManifestFiles {
			return errors.New("directory exceeds 50,000 files manifest limit")
		}
		cands = append(cands, candidate{abs: p, rel: rel, info: info})
		return nil
	})
	if walkErr != nil {
		writePathError(w, walkErr)
		return
	}

	out := make([]manifestFileEntry, len(cands))
	for i, c := range cands {
		var shaHex string
		if withHashes {
			shaHex, _ = computeOrGetCachedFileSHA256(c.abs, c.info)
		}
		out[i] = manifestFileEntry{
			Rel:    c.rel,
			Size:   c.info.Size(),
			SHA256: shaHex,
		}
		if req.KnownDigest == "" {
			out[i].ModTime = c.info.ModTime().Unix()
			out[i].Mode = fmt.Sprintf("%04o", c.info.Mode().Perm())
		}
	}

	if withHashes && req.KnownDigest != "" && len(out) == req.KnownCount {
		digest := computeManifestDigest(out)
		if digest == req.KnownDigest {
			jsonOut(w, map[string]any{
				"root":    abs,
				"exists":  true,
				"matched": true,
				"digest":  digest,
				"count":   len(out),
			})
			return
		}
		for i, c := range cands {
			out[i].ModTime = c.info.ModTime().Unix()
			out[i].Mode = fmt.Sprintf("%04o", c.info.Mode().Perm())
		}
	}

	jsonOut(w, map[string]any{
		"root":   abs,
		"exists": true,
		"files":  out,
	})
}

func (h *hub) gcUploadsLocked(now time.Time) {
	for id, u := range h.uploads {
		if now.Sub(u.lastTouch) > 20*time.Minute {
			_ = os.Remove(u.tmpPath)
			delete(h.uploads, id)
		}
	}
}

func (h *hub) uploadInit(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	var req struct {
		Dir  string `json:"dir"`
		Name string `json:"name"`
		Size int64  `json:"size"`
	}
	if !decode(w, r, &req) {
		return
	}
	if req.Size < 0 || req.Size > maxChunkedUploadBytes {
		http.Error(w, "invalid file size", http.StatusBadRequest)
		return
	}
	dirAbs, home, err := h.resolveFilePath(req.Dir, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	name := strings.TrimSpace(req.Name)
	if name == "" || name == "." || name == ".." || strings.ContainsAny(name, `/\`) || !config.Valid(name) || len(name) > 255 {
		http.Error(w, "invalid file name", http.StatusBadRequest)
		return
	}
	dst := filepath.Join(dirAbs, name)
	if isProtectedFileMutationPath(dst, home, v) || (v.policy != nil && !pathAllowed(home, dst, v.policy.AllowedDirs)) {
		http.Error(w, errForbiddenPath.Error(), http.StatusForbidden)
		return
	}
	var rawID [16]byte
	if _, err := rand.Read(rawID[:]); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	id := hex.EncodeToString(rawID[:])
	tmp, err := os.CreateTemp(dirAbs, ".srv-chunk-"+id[:8]+"-*")
	if err != nil {
		writePathError(w, err)
		return
	}
	tmpPath := tmp.Name()
	if req.Size > 0 {
		if err := tmp.Truncate(req.Size); err != nil {
			_ = tmp.Close()
			_ = os.Remove(tmpPath)
			http.Error(w, "failed to allocate space: "+err.Error(), http.StatusInternalServerError)
			return
		}
	}
	_ = tmp.Close()

	now := time.Now()
	h.mu.Lock()
	if h.uploads == nil {
		h.uploads = map[string]*chunkedUpload{}
	}
	h.gcUploadsLocked(now)
	h.uploads[id] = &chunkedUpload{
		id:        id,
		dir:       dirAbs,
		dst:       dst,
		tmpPath:   tmpPath,
		size:      req.Size,
		viewerID:  v.id,
		createdAt: now,
		lastTouch: now,
	}
	h.mu.Unlock()

	jsonOut(w, map[string]any{
		"upload_id":  id,
		"chunk_size": defaultUploadChunkSize,
	})
}

func (h *hub) writeUploadChunkData(uploadID string, offset int64, data []byte) error {
	h.mu.Lock()
	u := h.uploads[uploadID]
	if u == nil {
		h.mu.Unlock()
		return errors.New("upload session not found")
	}
	tmpPath := u.tmpPath
	size := u.size
	u.lastTouch = time.Now()
	h.mu.Unlock()

	if offset < 0 || offset+int64(len(data)) > size {
		return errors.New("chunk range out of bounds")
	}
	f, err := os.OpenFile(tmpPath, os.O_WRONLY, 0)
	if err != nil {
		return err
	}
	defer f.Close()
	_, err = f.WriteAt(data, offset)
	return err
}

func (h *hub) uploadChunk(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	id := strings.TrimSpace(r.URL.Query().Get("id"))
	offset, err := strconv.ParseInt(r.URL.Query().Get("offset"), 10, 64)
	if id == "" || err != nil || offset < 0 {
		http.Error(w, "invalid chunk parameters", http.StatusBadRequest)
		return
	}
	h.mu.Lock()
	u := h.uploads[id]
	if u == nil || u.viewerID != v.id {
		h.mu.Unlock()
		http.Error(w, "upload session not found", http.StatusNotFound)
		return
	}
	h.mu.Unlock()

	data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, maxChunkBytes))
	if err != nil {
		http.Error(w, "failed to read chunk: "+err.Error(), http.StatusBadRequest)
		return
	}
	if err := h.writeUploadChunkData(id, offset, data); err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (h *hub) uploadCommit(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	var req struct {
		ID     string `json:"id"`
		SHA256 string `json:"sha256,omitempty"`
		Mode   string `json:"mode,omitempty"`
	}
	if !decode(w, r, &req) {
		return
	}
	h.mu.Lock()
	u := h.uploads[req.ID]
	if u == nil || u.viewerID != v.id {
		h.mu.Unlock()
		http.Error(w, "upload session not found", http.StatusNotFound)
		return
	}
	delete(h.uploads, req.ID)
	h.mu.Unlock()

	if req.SHA256 != "" {
		f, err := os.Open(u.tmpPath)
		if err != nil {
			_ = os.Remove(u.tmpPath)
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		hasher := sha256.New()
		_, copyErr := io.Copy(hasher, f)
		_ = f.Close()
		if copyErr != nil || !strings.EqualFold(hex.EncodeToString(hasher.Sum(nil)), strings.TrimSpace(req.SHA256)) {
			_ = os.Remove(u.tmpPath)
			http.Error(w, "SHA-256 checksum mismatch", http.StatusConflict)
			return
		}
	}
	perm := parseOptionalPermMode(req.Mode, u.dst, 0o644)
	if err := os.Chmod(u.tmpPath, perm); err != nil {
		_ = os.Remove(u.tmpPath)
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Rename(u.tmpPath, u.dst); err != nil {
		_ = os.Remove(u.tmpPath)
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	jsonOut(w, map[string]any{
		"path": u.dst,
		"name": filepath.Base(u.dst),
		"size": u.size,
	})
}

func (h *hub) uploadAbort(w http.ResponseWriter, r *http.Request, v viewer) {
	id := strings.TrimSpace(r.URL.Query().Get("id"))
	h.mu.Lock()
	u := h.uploads[id]
	if u != nil && u.viewerID == v.id {
		delete(h.uploads, id)
	} else {
		u = nil
	}
	h.mu.Unlock()
	if u != nil {
		_ = os.Remove(u.tmpPath)
	}
	w.WriteHeader(http.StatusNoContent)
}

func (h *hub) issueP2PTicket(w http.ResponseWriter, r *http.Request, v viewer) {
	var req struct {
		Direction string `json:"direction"`
		Path      string `json:"path"`
		UploadID  string `json:"upload_id,omitempty"`
	}
	if !decode(w, r, &req) {
		return
	}
	if h.p2p == nil {
		h.p2p = newQuicDataPlane(h)
	}
	switch req.Direction {
	case "download":
		abs, _, err := h.resolveFilePath(req.Path, v)
		if err != nil {
			writePathError(w, err)
			return
		}
		st, err := os.Stat(abs)
		if err != nil {
			writePathError(w, err)
			return
		}
		if st.IsDir() {
			http.Error(w, "path is a directory", http.StatusBadRequest)
			return
		}
		tok, port, certHex, err := h.p2p.issueTicket(p2pTicket{
			absPath:   abs,
			direction: "download",
			expiresAt: time.Now().Add(2 * time.Minute),
		})
		if err != nil {
			http.Error(w, "p2p unavailable: "+err.Error(), http.StatusServiceUnavailable)
			return
		}
		jsonOut(w, map[string]any{
			"udp_port":    port,
			"cert_sha256": certHex,
			"ticket":      tok,
			"size":        st.Size(),
			"mod_time":    st.ModTime().Unix(),
			"expires_in":  120,
		})
	case "upload":
		if v.policy != nil && v.policy.ReadOnly {
			http.Error(w, "Read-only access", http.StatusForbidden)
			return
		}
		h.mu.Lock()
		u := h.uploads[req.UploadID]
		if u == nil || u.viewerID != v.id {
			h.mu.Unlock()
			http.Error(w, "upload session not found", http.StatusNotFound)
			return
		}
		size := u.size
		h.mu.Unlock()
		tok, port, certHex, err := h.p2p.issueTicket(p2pTicket{
			direction: "upload",
			uploadID:  req.UploadID,
			readOnly:  v.policy != nil && v.policy.ReadOnly,
			expiresAt: time.Now().Add(2 * time.Minute),
		})
		if err != nil {
			http.Error(w, "p2p unavailable: "+err.Error(), http.StatusServiceUnavailable)
			return
		}
		jsonOut(w, map[string]any{
			"udp_port":    port,
			"cert_sha256": certHex,
			"ticket":      tok,
			"size":        size,
			"expires_in":  120,
		})
	default:
		http.Error(w, "invalid direction", http.StatusBadRequest)
	}
}

func (h *hub) previewFile(w http.ResponseWriter, r *http.Request, v viewer) {
	q := r.URL.Query()
	abs, _, err := h.resolveFilePath(q.Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	st, err := os.Stat(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	if st.IsDir() {
		http.Error(w, "path is a directory", http.StatusBadRequest)
		return
	}

	startLine, _ := strconv.Atoi(strings.TrimSpace(q.Get("start_line")))
	endLine, _ := strconv.Atoi(strings.TrimSpace(q.Get("end_line")))
	hasOffset := strings.TrimSpace(q.Get("offset")) != ""
	hasLimit := strings.TrimSpace(q.Get("limit")) != ""
	offset, _ := strconv.ParseInt(strings.TrimSpace(q.Get("offset")), 10, 64)
	limit, _ := strconv.ParseInt(strings.TrimSpace(q.Get("limit")), 10, 64)

	f, err := os.Open(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	defer f.Close()

	// 1. Line-ranged read (`start_line` / `end_line`, 1-based inclusive).
	if startLine > 0 || endLine > 0 {
		if st.Size() > maxLineSliceFileBytes {
			http.Error(w, "file exceeds 16 MiB line-slice limit; use offset/limit", http.StatusRequestEntityTooLarge)
			return
		}
		buf, err := io.ReadAll(io.LimitReader(f, maxLineSliceFileBytes+1))
		if err != nil {
			writePathError(w, err)
			return
		}
		binary := !utf8.Valid(buf) || strings.IndexByte(string(buf), 0) >= 0
		if binary {
			jsonOut(w, map[string]any{
				"path":      abs,
				"size":      st.Size(),
				"mod_time":  st.ModTime().Unix(),
				"truncated": false,
				"binary":    true,
				"content":   "",
			})
			return
		}
		text := string(buf)
		lines := strings.Split(text, "\n")
		if len(lines) > 0 && lines[len(lines)-1] == "" {
			lines = lines[:len(lines)-1]
		}
		totalLines := len(lines)
		if startLine <= 0 {
			startLine = 1
		}
		if endLine <= 0 || endLine > totalLines {
			endLine = totalLines
		}
		content := ""
		truncated := false
		if startLine <= totalLines && startLine <= endLine {
			slice := lines[startLine-1 : endLine]
			content = strings.Join(slice, "\n")
			if len(content) > maxRangedPreviewBytes {
				content = content[:maxRangedPreviewBytes]
				truncated = true
			}
			if endLine < totalLines || startLine > 1 {
				truncated = truncated || endLine < totalLines
			}
		}
		jsonOut(w, map[string]any{
			"path":        abs,
			"size":        st.Size(),
			"mod_time":    st.ModTime().Unix(),
			"start_line":  startLine,
			"end_line":    endLine,
			"total_lines": totalLines,
			"truncated":   truncated,
			"binary":      false,
			"content":     content,
		})
		return
	}

	// 2. Byte-ranged read (`offset` / `limit`).
	if hasOffset || hasLimit {
		if offset < 0 {
			offset = 0
		}
		if limit <= 0 {
			limit = maxFilePreviewBytes
		}
		if limit > maxRangedPreviewBytes {
			limit = maxRangedPreviewBytes
		}
		if offset > 0 {
			if _, err := f.Seek(offset, io.SeekStart); err != nil {
				writePathError(w, err)
				return
			}
		}
		buf, err := io.ReadAll(io.LimitReader(f, limit+1))
		if err != nil {
			writePathError(w, err)
			return
		}
		truncated := int64(len(buf)) > limit
		if truncated {
			buf = buf[:limit]
		}
		binary := !utf8.Valid(buf) || strings.IndexByte(string(buf), 0) >= 0
		content := ""
		if !binary {
			content = string(buf)
		}
		jsonOut(w, map[string]any{
			"path":      abs,
			"size":      st.Size(),
			"mod_time":  st.ModTime().Unix(),
			"offset":    offset,
			"truncated": truncated,
			"binary":    binary,
			"content":   content,
		})
		return
	}

	// 3. Default preview behavior (100% backward compatible).
	buf, err := io.ReadAll(io.LimitReader(f, maxFilePreviewBytes+1))
	if err != nil {
		writePathError(w, err)
		return
	}
	truncated := len(buf) > maxFilePreviewBytes
	if truncated {
		buf = buf[:maxFilePreviewBytes]
	}
	binary := !utf8.Valid(buf) || strings.IndexByte(string(buf), 0) >= 0
	content := ""
	if !binary {
		content = string(buf)
	}
	jsonOut(w, map[string]any{
		"path":      abs,
		"size":      st.Size(),
		"mod_time":  st.ModTime().Unix(),
		"truncated": truncated,
		"binary":    binary,
		"content":   content,
	})
}

type fileWatchEvent struct {
	Type      string `json:"type"`
	Path      string `json:"path"`
	Size      int64  `json:"size"`
	ModTime   int64  `json:"mod_time"`
	Truncated bool   `json:"truncated"`
	Binary    bool   `json:"binary"`
	Content   string `json:"content"`
}

func readFileSnapshot(abs string) (ev fileWatchEvent, hash [32]byte, exists bool, modNano int64, err error) {
	st, err := os.Stat(abs)
	if err != nil {
		if os.IsNotExist(err) {
			return fileWatchEvent{Type: "deleted", Path: abs}, hash, false, 0, nil
		}
		return fileWatchEvent{}, hash, false, 0, err
	}
	if st.IsDir() {
		return fileWatchEvent{}, hash, true, 0, errors.New("path is a directory")
	}
	f, err := os.Open(abs)
	if err != nil {
		if os.IsNotExist(err) {
			return fileWatchEvent{Type: "deleted", Path: abs}, hash, false, 0, nil
		}
		return fileWatchEvent{}, hash, false, 0, err
	}
	defer f.Close()
	buf, err := io.ReadAll(io.LimitReader(f, maxFilePreviewBytes+1))
	if err != nil {
		return fileWatchEvent{}, hash, false, 0, err
	}
	truncated := len(buf) > maxFilePreviewBytes
	if truncated {
		buf = buf[:maxFilePreviewBytes]
	}
	binary := !utf8.Valid(buf) || strings.IndexByte(string(buf), 0) >= 0
	content := ""
	if !binary {
		content = string(buf)
	}
	hash = sha256.Sum256(buf)
	return fileWatchEvent{
		Type:      "change",
		Path:      abs,
		Size:      st.Size(),
		ModTime:   st.ModTime().Unix(),
		Truncated: truncated,
		Binary:    binary,
		Content:   content,
	}, hash, true, st.ModTime().UnixNano(), nil
}

func (h *hub) watchFile(w http.ResponseWriter, r *http.Request, v viewer) {
	abs, _, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if st, err := os.Stat(abs); err == nil && st.IsDir() {
		http.Error(w, "path is a directory", http.StatusBadRequest)
		return
	}
	upgrader := websocket.Upgrader{
		CheckOrigin:       func(*http.Request) bool { return true },
		HandshakeTimeout:  5 * time.Second,
		EnableCompression: true,
	}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()
	conn.EnableWriteCompression(true)
	_ = conn.SetCompressionLevel(flate.BestSpeed)
	conn.SetReadLimit(4096)
	_ = conn.SetReadDeadline(time.Now().Add(90 * time.Second))
	conn.SetPongHandler(func(string) error { return conn.SetReadDeadline(time.Now().Add(90 * time.Second)) })

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	go func() {
		defer cancel()
		for {
			if _, _, err := conn.ReadMessage(); err != nil {
				return
			}
			_ = conn.SetReadDeadline(time.Now().Add(90 * time.Second))
		}
	}()

	sendEvent := func(ev fileWatchEvent) error {
		payload, err := json.Marshal(ev)
		if err != nil {
			return err
		}
		_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
		return conn.WriteMessage(websocket.TextMessage, payload)
	}

	ev, lastHash, lastExists, lastModNano, err := readFileSnapshot(abs)
	if err != nil {
		return
	}
	lastSize := ev.Size
	if err := sendEvent(ev); err != nil {
		return
	}

	poll := time.NewTicker(120 * time.Millisecond)
	defer poll.Stop()
	ping := time.NewTicker(30 * time.Second)
	defer ping.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-ping.C:
			_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
			if err := conn.WriteMessage(websocket.PingMessage, nil); err != nil {
				return
			}
		case <-poll.C:
			st, statErr := os.Stat(abs)
			if statErr != nil {
				if os.IsNotExist(statErr) && lastExists {
					lastExists = false
					lastModNano = 0
					lastSize = 0
					lastHash = [32]byte{}
					if err := sendEvent(fileWatchEvent{Type: "deleted", Path: abs}); err != nil {
						return
					}
				}
				continue
			}
			if st.IsDir() {
				continue
			}
			if lastExists && st.ModTime().UnixNano() == lastModNano && st.Size() == lastSize {
				continue
			}
			nextEv, nextHash, nextExists, nextModNano, readErr := readFileSnapshot(abs)
			if readErr != nil {
				continue
			}
			changed := nextExists != lastExists || nextHash != lastHash || nextEv.Size != lastSize
			lastExists = nextExists
			lastModNano = nextModNano
			lastSize = nextEv.Size
			lastHash = nextHash
			if changed {
				if err := sendEvent(nextEv); err != nil {
					return
				}
			}
		}
	}
}

type dirFileStamp struct {
	modNano int64
	modUnix int64
	size    int64
}

func skipActivityDir(name string) bool {
	switch name {
	case ".git", "node_modules", "target", "dist", "build", ".next", ".cache", "__pycache__", ".venv", "vendor", ".turbo", ".nuxt":
		return true
	}
	return strings.HasPrefix(name, ".")
}

func skipActivityFile(name string) bool {
	if name == ".DS_Store" || strings.HasPrefix(name, ".srv-edit-") || strings.HasSuffix(name, ".swp") ||
		strings.HasSuffix(name, ".tmp") || strings.HasSuffix(name, "~") || strings.HasPrefix(name, "#") {
		return true
	}
	ext := strings.ToLower(filepath.Ext(name))
	switch ext {
	case ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".bmp", ".pdf",
		".zip", ".tar", ".gz", ".bz2", ".xz", ".zst",
		".o", ".a", ".so", ".dylib", ".dll", ".exe", ".wasm",
		".db", ".sqlite", ".sqlite3", ".wal", ".shm", ".lock", ".log":
		return true
	}
	return false
}

func scanDirActivitySnapshot(root string) map[string]dirFileStamp {
	const maxEntries = 2000
	const maxDepth = 5
	type node struct {
		dir   string
		depth int
	}
	out := make(map[string]dirFileStamp, 64)
	queue := []node{{dir: root, depth: 0}}
	seen := 0
	for len(queue) > 0 && seen < maxEntries {
		cur := queue[0]
		queue = queue[1:]
		entries, err := os.ReadDir(cur.dir)
		if err != nil {
			continue
		}
		for _, ent := range entries {
			if seen >= maxEntries {
				break
			}
			if ent.Type()&os.ModeSymlink != 0 {
				continue
			}
			name := ent.Name()
			if ent.IsDir() {
				if cur.depth < maxDepth && !skipActivityDir(name) {
					queue = append(queue, node{dir: filepath.Join(cur.dir, name), depth: cur.depth + 1})
				}
				continue
			}
			if skipActivityFile(name) {
				continue
			}
			info, err := ent.Info()
			if err != nil || !info.Mode().IsRegular() {
				continue
			}
			seen++
			full := filepath.Join(cur.dir, name)
			mt := info.ModTime()
			out[full] = dirFileStamp{
				modNano: mt.UnixNano(),
				modUnix: mt.Unix(),
				size:    info.Size(),
			}
		}
	}
	return out
}

func (h *hub) watchDirActivity(w http.ResponseWriter, r *http.Request, v viewer) {
	rawDir := r.URL.Query().Get("dir")
	if strings.TrimSpace(rawDir) == "" {
		rawDir = r.URL.Query().Get("path")
	}
	abs, _, err := h.resolveFilePath(rawDir, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	st, err := os.Stat(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	if !st.IsDir() {
		abs = filepath.Dir(abs)
	}
	upgrader := websocket.Upgrader{
		CheckOrigin:       func(*http.Request) bool { return true },
		HandshakeTimeout:  5 * time.Second,
		EnableCompression: true,
	}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()
	conn.EnableWriteCompression(true)
	_ = conn.SetCompressionLevel(flate.BestSpeed)
	conn.SetReadLimit(4096)
	_ = conn.SetReadDeadline(time.Now().Add(90 * time.Second))
	conn.SetPongHandler(func(string) error { return conn.SetReadDeadline(time.Now().Add(90 * time.Second)) })

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	go func() {
		defer cancel()
		for {
			if _, _, err := conn.ReadMessage(); err != nil {
				return
			}
			_ = conn.SetReadDeadline(time.Now().Add(90 * time.Second))
		}
	}()

	type dirActivityEvent struct {
		Type    string `json:"type"`
		Path    string `json:"path"`
		ModTime int64  `json:"mod_time,omitempty"`
		Size    int64  `json:"size,omitempty"`
	}
	sendEvent := func(ev dirActivityEvent) error {
		payload, err := json.Marshal(ev)
		if err != nil {
			return err
		}
		_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
		return conn.WriteMessage(websocket.TextMessage, payload)
	}

	prev := scanDirActivitySnapshot(abs)
	if err := sendEvent(dirActivityEvent{Type: "ready", Path: abs}); err != nil {
		return
	}

	poll := time.NewTicker(250 * time.Millisecond)
	defer poll.Stop()
	ping := time.NewTicker(30 * time.Second)
	defer ping.Stop()

	type touchedFile struct {
		path  string
		stamp dirFileStamp
	}

	for {
		select {
		case <-ctx.Done():
			return
		case <-ping.C:
			_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
			if err := conn.WriteMessage(websocket.PingMessage, nil); err != nil {
				return
			}
		case <-poll.C:
			next := scanDirActivitySnapshot(abs)
			var changed []touchedFile
			for p, st := range next {
				old, ok := prev[p]
				if !ok || old.modNano != st.modNano || old.size != st.size {
					changed = append(changed, touchedFile{path: p, stamp: st})
				}
			}
			prev = next
			if len(changed) == 0 {
				continue
			}
			sort.Slice(changed, func(i, j int) bool {
				if changed[i].stamp.modNano == changed[j].stamp.modNano {
					return changed[i].path < changed[j].path
				}
				return changed[i].stamp.modNano < changed[j].stamp.modNano
			})
			if len(changed) > 5 {
				changed = changed[len(changed)-5:]
			}
			for _, item := range changed {
				if err := sendEvent(dirActivityEvent{
					Type:    "touch",
					Path:    item.path,
					ModTime: item.stamp.modUnix,
					Size:    item.stamp.size,
				}); err != nil {
					return
				}
			}
		}
	}
}

// isProtectedFileMutationPath guards destructive/write file API operations.
func isProtectedFileMutationPath(abs, home string, v viewer) bool {
	clean := filepath.Clean(abs)
	if clean == "/" || (home != "" && clean == filepath.Clean(home)) {
		return true
	}
	if v.policy != nil {
		return isProtectedProvisionPath(clean)
	}
	if clean == "/root" || clean == "/opt" {
		return true
	}
	if isWithin(clean, "/root") || isWithin(clean, "/opt") {
		return false
	}
	return isProtectedProvisionPath(clean)
}

func (h *hub) writeFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	abs, home, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedFileMutationPath(abs, home, v) {
		http.Error(w, "system path is protected", http.StatusForbidden)
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, maxFileWriteBytes+4096)
	var req struct {
		Content         string `json:"content"`
		ExpectedModTime int64  `json:"expected_mod_time,omitempty"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		http.Error(w, "invalid request body: "+err.Error(), http.StatusBadRequest)
		return
	}
	if len(req.Content) > maxFileWriteBytes {
		http.Error(w, "file exceeds 2 MB limit", http.StatusRequestEntityTooLarge)
		return
	}
	perm := os.FileMode(0o644)
	if st, statErr := os.Stat(abs); statErr == nil {
		if st.IsDir() {
			http.Error(w, "path is a directory", http.StatusBadRequest)
			return
		}
		if req.ExpectedModTime > 0 && st.ModTime().Unix() != req.ExpectedModTime {
			http.Error(w, "file was modified on disk", http.StatusConflict)
			return
		}
		perm = st.Mode().Perm()
	} else if !os.IsNotExist(statErr) {
		writePathError(w, statErr)
		return
	}
	dir := filepath.Dir(abs)
	tmp, err := os.CreateTemp(dir, ".srv-edit-*")
	if err != nil {
		writePathError(w, err)
		return
	}
	tmpPath := tmp.Name()
	defer os.Remove(tmpPath)
	_, writeErr := io.WriteString(tmp, req.Content)
	closeErr := tmp.Close()
	if writeErr != nil {
		http.Error(w, writeErr.Error(), http.StatusInternalServerError)
		return
	}
	if closeErr != nil {
		http.Error(w, closeErr.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Chmod(tmpPath, perm); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Rename(tmpPath, abs); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	modTime := time.Now().Unix()
	if st, err := os.Stat(abs); err == nil {
		modTime = st.ModTime().Unix()
	}
	jsonOut(w, map[string]any{
		"path":     abs,
		"size":     len(req.Content),
		"mod_time": modTime,
	})
}

type fileEditHunk struct {
	Target        string `json:"target"`
	Replacement   string `json:"replacement"`
	AllowMultiple bool   `json:"allow_multiple,omitempty"`
}

func (h *hub) editFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	t0 := time.Now()
	r.Body = http.MaxBytesReader(w, r.Body, maxLineSliceFileBytes)
	var req struct {
		Path            string         `json:"path,omitempty"`
		Target          string         `json:"target,omitempty"`
		Replacement     string         `json:"replacement,omitempty"`
		AllowMultiple   bool           `json:"allow_multiple,omitempty"`
		Edits           []fileEditHunk `json:"edits,omitempty"`
		ExpectedModTime int64          `json:"expected_mod_time,omitempty"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		http.Error(w, "invalid request body: "+err.Error(), http.StatusBadRequest)
		return
	}
	rawPath := strings.TrimSpace(r.URL.Query().Get("path"))
	if rawPath == "" {
		rawPath = strings.TrimSpace(req.Path)
	}
	if rawPath == "" {
		http.Error(w, "path is required", http.StatusBadRequest)
		return
	}
	abs, home, err := h.resolveFilePath(rawPath, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedFileMutationPath(abs, home, v) {
		http.Error(w, "system path is protected", http.StatusForbidden)
		return
	}

	hunks := req.Edits
	if len(hunks) == 0 && req.Target != "" {
		hunks = []fileEditHunk{{
			Target:        req.Target,
			Replacement:   req.Replacement,
			AllowMultiple: req.AllowMultiple,
		}}
	}
	if len(hunks) == 0 {
		http.Error(w, "at least one edit target is required", http.StatusBadRequest)
		return
	}

	st, err := os.Stat(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	if st.IsDir() {
		http.Error(w, "path is a directory", http.StatusBadRequest)
		return
	}
	if st.Size() > maxLineSliceFileBytes {
		http.Error(w, "file exceeds 16 MiB surgical edit limit", http.StatusRequestEntityTooLarge)
		return
	}
	if req.ExpectedModTime > 0 && st.ModTime().Unix() != req.ExpectedModTime {
		http.Error(w, "file was modified on disk", http.StatusConflict)
		return
	}

	rawBytes, err := os.ReadFile(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	text := string(rawBytes)
	totalReplacements := 0
	for idx, hk := range hunks {
		if hk.Target == "" {
			http.Error(w, fmt.Sprintf("edit #%d target must not be empty", idx+1), http.StatusBadRequest)
			return
		}
		count := strings.Count(text, hk.Target)
		if count == 0 {
			http.Error(w, fmt.Sprintf("edit #%d target not found in %s", idx+1, abs), http.StatusConflict)
			return
		}
		if count > 1 && !hk.AllowMultiple {
			http.Error(w, fmt.Sprintf("edit #%d target matched %d occurrences (set allow_multiple=true to replace all)", idx+1, count), http.StatusConflict)
			return
		}
		if hk.AllowMultiple {
			text = strings.ReplaceAll(text, hk.Target, hk.Replacement)
			totalReplacements += count
		} else {
			text = strings.Replace(text, hk.Target, hk.Replacement, 1)
			totalReplacements++
		}
	}

	dir := filepath.Dir(abs)
	tmp, err := os.CreateTemp(dir, ".srv-edit-*")
	if err != nil {
		writePathError(w, err)
		return
	}
	tmpPath := tmp.Name()
	defer os.Remove(tmpPath)
	_, writeErr := io.WriteString(tmp, text)
	closeErr := tmp.Close()
	if writeErr != nil || closeErr != nil {
		if writeErr != nil {
			http.Error(w, writeErr.Error(), http.StatusInternalServerError)
		} else {
			http.Error(w, closeErr.Error(), http.StatusInternalServerError)
		}
		return
	}
	if err := os.Chmod(tmpPath, st.Mode().Perm()); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Rename(tmpPath, abs); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	modTime := time.Now().Unix()
	if nst, err := os.Stat(abs); err == nil {
		modTime = nst.ModTime().Unix()
	}
	jsonOut(w, map[string]any{
		"path":         abs,
		"size":         len(text),
		"mod_time":     modTime,
		"hunks":        len(hunks),
		"replacements": totalReplacements,
		"duration_us":  time.Since(t0).Microseconds(),
	})
}

func (h *hub) uploadFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	dirAbs, home, err := h.resolveFilePath(r.URL.Query().Get("dir"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	name := strings.TrimSpace(r.URL.Query().Get("name"))
	if name == "" || name == "." || name == ".." || strings.ContainsAny(name, `/\`) || !config.Valid(name) || len(name) > 255 {
		http.Error(w, "invalid file name", http.StatusBadRequest)
		return
	}
	dst := filepath.Join(dirAbs, name)
	if isProtectedFileMutationPath(dst, home, v) || (v.policy != nil && !pathAllowed(home, dst, v.policy.AllowedDirs)) {
		http.Error(w, errForbiddenPath.Error(), http.StatusForbidden)
		return
	}
	perm := parseOptionalPermMode(r.URL.Query().Get("mode"), dst, 0o644)
	tmp, err := os.CreateTemp(dirAbs, ".srv-upload-*")
	if err != nil {
		http.Error(w, "failed to create file: "+err.Error(), http.StatusBadRequest)
		return
	}
	tmpPath := tmp.Name()
	defer os.Remove(tmpPath)
	n, err := io.Copy(tmp, http.MaxBytesReader(w, r.Body, maxFileUploadBytes))
	closeErr := tmp.Close()
	if err != nil {
		http.Error(w, "upload failed (100 MB limit): "+err.Error(), http.StatusBadRequest)
		return
	}
	if closeErr != nil {
		http.Error(w, closeErr.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Chmod(tmpPath, perm); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Rename(tmpPath, dst); err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	jsonOut(w, map[string]any{"path": dst, "name": name, "size": n})
}

func (h *hub) renameFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	var req struct {
		From string `json:"from"`
		To   string `json:"to"`
	}
	if !decode(w, r, &req) {
		return
	}
	fromAbs, home, err := h.resolveFilePath(req.From, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	toAbs, _, err := h.resolveFilePath(req.To, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedFileMutationPath(fromAbs, home, v) || isProtectedFileMutationPath(toAbs, home, v) {
		http.Error(w, "system path is protected", http.StatusForbidden)
		return
	}
	if err := os.Rename(fromAbs, toAbs); err != nil {
		writePathError(w, err)
		return
	}
	jsonOut(w, map[string]string{"from": fromAbs, "to": toAbs})
}

func (h *hub) mkdirFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	rawPath := strings.TrimSpace(r.URL.Query().Get("path"))
	if rawPath == "" {
		var req struct {
			Path string `json:"path"`
		}
		if !decode(w, r, &req) {
			return
		}
		rawPath = strings.TrimSpace(req.Path)
	}
	if rawPath == "" {
		http.Error(w, "invalid path", http.StatusBadRequest)
		return
	}
	abs, home, err := h.resolveFilePath(rawPath, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedFileMutationPath(abs, home, v) {
		http.Error(w, "system path is protected", http.StatusForbidden)
		return
	}
	if v.policy != nil && !pathAllowed(home, abs, v.policy.AllowedDirs) {
		http.Error(w, errForbiddenPath.Error(), http.StatusForbidden)
		return
	}
	if err := os.MkdirAll(abs, 0o755); err != nil {
		writePathError(w, err)
		return
	}
	jsonOut(w, map[string]string{"path": abs})
}

func (h *hub) deleteFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	abs, home, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedFileMutationPath(abs, home, v) {
		http.Error(w, "cannot delete root or system directory", http.StatusForbidden)
		return
	}
	recursive := r.URL.Query().Get("recursive") == "1" || r.URL.Query().Get("recursive") == "true"
	if recursive {
		if _, err := os.Lstat(abs); err != nil {
			writePathError(w, err)
			return
		}
		if err := os.RemoveAll(abs); err != nil {
			writePathError(w, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
		return
	}
	if err := os.Remove(abs); err != nil {
		writePathError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}
