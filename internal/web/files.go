//go:build !windows

package web

import (
	"compress/flate"
	"context"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

const (
	maxFileUploadBytes  = 100 << 20 // 100 MiB
	maxFilePreviewBytes = 512 << 10 // 512 KiB
	maxFileWriteBytes   = 2 << 20   // 2 MiB
)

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

func (h *hub) resolveFilePath(rawPath string, v viewer) (abs string, home string, err error) {
	home, err = os.UserHomeDir()
	if err != nil {
		return "", "", errors.New("не удалось определить домашнюю папку")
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
		return "", home, errors.New("недопустимый путь")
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

var errForbiddenPath = errors.New("путь запрещён политикой доступа")

func writePathError(w http.ResponseWriter, err error) {
	if errors.Is(err, errForbiddenPath) {
		http.Error(w, err.Error(), http.StatusForbidden)
		return
	}
	if os.IsNotExist(err) {
		http.Error(w, "файл или папка не найдены", http.StatusNotFound)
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
	case sub == "download" && r.Method == http.MethodGet:
		h.downloadFile(w, r, v)
	case sub == "preview" && r.Method == http.MethodGet:
		h.previewFile(w, r, v)
	case sub == "watch" && r.Method == http.MethodGet:
		h.watchFile(w, r, v)
	case sub == "upload" && r.Method == http.MethodPost:
		h.uploadFile(w, r, v)
	case sub == "write" && r.Method == http.MethodPost:
		h.writeFile(w, r, v)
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
		http.Error(w, "нельзя скачать каталог", http.StatusBadRequest)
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
	http.ServeContent(w, r, base, st.ModTime(), f)
}

func (h *hub) previewFile(w http.ResponseWriter, r *http.Request, v viewer) {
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
		http.Error(w, "это каталог", http.StatusBadRequest)
		return
	}
	f, err := os.Open(abs)
	if err != nil {
		writePathError(w, err)
		return
	}
	defer f.Close()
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
		return fileWatchEvent{}, hash, true, 0, errors.New("это каталог")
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
		http.Error(w, "это каталог", http.StatusBadRequest)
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

	poll := time.NewTicker(250 * time.Millisecond)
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

func (h *hub) writeFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Доступ только для чтения", http.StatusForbidden)
		return
	}
	abs, home, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if abs == "/" || abs == home || isProtectedProvisionPath(abs) {
		http.Error(w, "системный путь защищён", http.StatusForbidden)
		return
	}
	r.Body = http.MaxBytesReader(w, r.Body, maxFileWriteBytes+4096)
	var req struct {
		Content         string `json:"content"`
		ExpectedModTime int64  `json:"expected_mod_time,omitempty"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		http.Error(w, "некорректное тело запроса: "+err.Error(), http.StatusBadRequest)
		return
	}
	if len(req.Content) > maxFileWriteBytes {
		http.Error(w, "файл превышает лимит 2 МБ", http.StatusRequestEntityTooLarge)
		return
	}
	perm := os.FileMode(0o644)
	if st, statErr := os.Stat(abs); statErr == nil {
		if st.IsDir() {
			http.Error(w, "это каталог", http.StatusBadRequest)
			return
		}
		if req.ExpectedModTime > 0 && st.ModTime().Unix() != req.ExpectedModTime {
			http.Error(w, "файл был изменён на диске", http.StatusConflict)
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

func (h *hub) uploadFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Доступ только для чтения", http.StatusForbidden)
		return
	}
	dirAbs, home, err := h.resolveFilePath(r.URL.Query().Get("dir"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	name := strings.TrimSpace(r.URL.Query().Get("name"))
	if name == "" || name == "." || name == ".." || strings.ContainsAny(name, `/\`) || !config.Valid(name) || len(name) > 255 {
		http.Error(w, "недопустимое имя файла", http.StatusBadRequest)
		return
	}
	dst := filepath.Join(dirAbs, name)
	if v.policy != nil && !pathAllowed(home, dst, v.policy.AllowedDirs) {
		http.Error(w, errForbiddenPath.Error(), http.StatusForbidden)
		return
	}
	tmp, err := os.CreateTemp(dirAbs, ".srv-upload-*")
	if err != nil {
		http.Error(w, "не удалось создать файл: "+err.Error(), http.StatusBadRequest)
		return
	}
	tmpPath := tmp.Name()
	defer os.Remove(tmpPath)
	n, err := io.Copy(tmp, http.MaxBytesReader(w, r.Body, maxFileUploadBytes))
	closeErr := tmp.Close()
	if err != nil {
		http.Error(w, "ошибка загрузки (лимит 100 МБ): "+err.Error(), http.StatusBadRequest)
		return
	}
	if closeErr != nil {
		http.Error(w, closeErr.Error(), http.StatusInternalServerError)
		return
	}
	if err := os.Chmod(tmpPath, 0o644); err != nil {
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
		http.Error(w, "Доступ только для чтения", http.StatusForbidden)
		return
	}
	var req struct {
		From string `json:"from"`
		To   string `json:"to"`
	}
	if !decode(w, r, &req) {
		return
	}
	fromAbs, _, err := h.resolveFilePath(req.From, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	toAbs, _, err := h.resolveFilePath(req.To, v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if isProtectedProvisionPath(fromAbs) || isProtectedProvisionPath(toAbs) {
		http.Error(w, "системный путь защищён", http.StatusForbidden)
		return
	}
	if err := os.Rename(fromAbs, toAbs); err != nil {
		writePathError(w, err)
		return
	}
	jsonOut(w, map[string]string{"from": fromAbs, "to": toAbs})
}

func (h *hub) deleteFile(w http.ResponseWriter, r *http.Request, v viewer) {
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Доступ только для чтения", http.StatusForbidden)
		return
	}
	abs, home, err := h.resolveFilePath(r.URL.Query().Get("path"), v)
	if err != nil {
		writePathError(w, err)
		return
	}
	if abs == "/" || abs == home || isProtectedProvisionPath(abs) {
		http.Error(w, "нельзя удалить корневую или системную папку", http.StatusForbidden)
		return
	}
	if err := os.Remove(abs); err != nil {
		writePathError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}
