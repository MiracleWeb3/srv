//go:build !windows

package web

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime"
	"net/http"
	"path/filepath"
	"strings"

	"srv.local/launcher/internal/config"
)

const (
	maxWorkerMemoryMB   = 524288 // 512 GiB
	maxWorkerCPUPercent = 6400   // 64 cores
	ownerToolsHome      = "/root"
)

var errInvalidProvision = errors.New("некорректные параметры воркера")

var protectedProvisionPrefixes = []string{
	"/root",
	"/etc",
	"/var/lib/srv-gate",
	"/var/lib/srv-owner-gate",
	"/var/lib/srv-personal-settings",
	"/var/lib/srv-web",
	"/opt",
	"/srv/project-archives",
	"/proc",
	"/sys",
	"/dev",
	"/boot",
	"/usr",
	"/bin",
	"/sbin",
	"/lib",
	"/lib64",
	"/run",
}

var protectedProvisionExact = []string{
	"/",
	"/home",
	"/var",
	"/var/lib",
}

type ProvisionRequest struct {
	ID             string   `json:"id"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
}

type ProvisionResponse struct {
	Socket string `json:"socket"`
	UID    int    `json:"uid"`
	Home   string `json:"home"`
}

type UpdateLimitsRequest struct {
	ID             string   `json:"id"`
	MemoryMB       int      `json:"memory_mb,omitempty"`
	CPUPercent     int      `json:"cpu_percent,omitempty"`
	AllowedDirs    []string `json:"allowed_dirs,omitempty"`
	PreviousDirs   []string `json:"previous_dirs,omitempty"`
	IsolatedAgents []string `json:"isolated_agents,omitempty"`
}

type DeleteWorkerRequest struct {
	ID           string   `json:"id"`
	PurgeFiles   bool     `json:"purge_files,omitempty"`
	PreviousDirs []string `json:"previous_dirs,omitempty"`
}

type WorkerStats struct {
	MemoryBytes uint64 `json:"memory_bytes"`
	CPUUsec     uint64 `json:"cpu_usec"`
	Active      bool   `json:"active"`
	UID         int    `json:"uid"`
}

type workerIDRequest struct {
	ID string `json:"id"`
}

type provisionBackend interface {
	EnsureWorker(ctx context.Context, req ProvisionRequest) (ProvisionResponse, error)
	UpdateWorker(ctx context.Context, req UpdateLimitsRequest) error
	FreezeWorker(ctx context.Context, id string) error
	UnfreezeWorker(ctx context.Context, id string) error
	KickWorker(ctx context.Context, id string) error
	DeleteWorker(ctx context.Context, req DeleteWorkerRequest) error
	WorkerStats(ctx context.Context) (map[string]WorkerStats, error)
	PrepareTools(ctx context.Context) error
}

func isProtectedProvisionPath(p string) bool {
	clean := filepath.Clean(p)
	for _, exact := range protectedProvisionExact {
		if clean == exact {
			return true
		}
	}
	for _, prefix := range protectedProvisionPrefixes {
		if isWithin(clean, prefix) {
			return true
		}
	}
	return false
}

func workerHome(id string) string { return "/home/srv-u-" + id }

func expandWorkerPath(workerID, raw string) (string, error) {
	if raw == "" || len(raw) > 4096 || !config.Valid(raw) {
		return "", fmt.Errorf("%w: недопустимый путь %q", errInvalidProvision, raw)
	}
	for _, part := range strings.Split(raw, "/") {
		if part == ".." {
			return "", fmt.Errorf("%w: запрещён переход .. в %q", errInvalidProvision, raw)
		}
	}
	if strings.HasPrefix(raw, "~") {
		if !ValidWorkerID(workerID) {
			return "", fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
		}
		home := workerHome(workerID)
		switch {
		case raw == "~":
			raw = home
		case strings.HasPrefix(raw, "~/"):
			raw = home + raw[1:]
		default:
			return "", fmt.Errorf("%w: недопустимый путь %q", errInvalidProvision, raw)
		}
	}
	if !filepath.IsAbs(raw) {
		return "", fmt.Errorf("%w: требуется абсолютный путь %q", errInvalidProvision, raw)
	}
	return filepath.Clean(raw), nil
}

func expandWorkerDirs(workerID string, dirs []string) ([]string, error) {
	if len(dirs) == 0 {
		return nil, nil
	}
	out := make([]string, 0, len(dirs))
	seen := make(map[string]bool, len(dirs))
	for _, d := range dirs {
		clean, err := expandWorkerPath(workerID, d)
		if err != nil {
			return nil, err
		}
		if !seen[clean] {
			seen[clean] = true
			out = append(out, clean)
		}
	}
	return out, nil
}

func validateProvisionPath(workerID, raw string) (string, error) {
	clean, err := expandWorkerPath(workerID, raw)
	if err != nil {
		return "", err
	}
	if isProtectedProvisionPath(clean) {
		return "", fmt.Errorf("%w: защищённый путь %q", errInvalidProvision, clean)
	}
	resolved, ok := resolveWalk(clean, 0, nil)
	if !ok || isProtectedProvisionPath(resolved) {
		return "", fmt.Errorf("%w: путь ведёт в защищённый каталог %q", errInvalidProvision, raw)
	}
	return clean, nil
}

func validateProvisionDirs(workerID string, dirs []string) ([]string, error) {
	if len(dirs) == 0 {
		return nil, nil
	}
	out := make([]string, 0, len(dirs))
	seen := make(map[string]bool, len(dirs))
	for _, d := range dirs {
		clean, err := validateProvisionPath(workerID, d)
		if err != nil {
			return nil, err
		}
		if !seen[clean] {
			seen[clean] = true
			out = append(out, clean)
		}
	}
	return out, nil
}

func validateWorkerLimits(memoryMB, cpuPercent int) error {
	if memoryMB < 0 || memoryMB > maxWorkerMemoryMB {
		return fmt.Errorf("%w: memory_mb вне допустимого диапазона", errInvalidProvision)
	}
	if cpuPercent < 0 || cpuPercent > maxWorkerCPUPercent {
		return fmt.Errorf("%w: cpu_percent вне допустимого диапазона", errInvalidProvision)
	}
	return nil
}

func validateProvisionRequest(req ProvisionRequest) (ProvisionRequest, error) {
	if !ValidWorkerID(req.ID) {
		return ProvisionRequest{}, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	if err := validateWorkerLimits(req.MemoryMB, req.CPUPercent); err != nil {
		return ProvisionRequest{}, err
	}
	dirs, err := validateProvisionDirs(req.ID, req.AllowedDirs)
	if err != nil {
		return ProvisionRequest{}, err
	}
	req.AllowedDirs = dirs
	return req, nil
}

func validateUpdateRequest(req UpdateLimitsRequest) (UpdateLimitsRequest, error) {
	if !ValidWorkerID(req.ID) {
		return UpdateLimitsRequest{}, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	if err := validateWorkerLimits(req.MemoryMB, req.CPUPercent); err != nil {
		return UpdateLimitsRequest{}, err
	}
	allowed, err := validateProvisionDirs(req.ID, req.AllowedDirs)
	if err != nil {
		return UpdateLimitsRequest{}, err
	}
	prev, err := validateProvisionDirs(req.ID, req.PreviousDirs)
	if err != nil {
		return UpdateLimitsRequest{}, err
	}
	req.AllowedDirs = allowed
	req.PreviousDirs = prev
	return req, nil
}

func validateDeleteRequest(req DeleteWorkerRequest) (DeleteWorkerRequest, error) {
	if !ValidWorkerID(req.ID) {
		return DeleteWorkerRequest{}, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	prev, err := validateProvisionDirs(req.ID, req.PreviousDirs)
	if err != nil {
		return DeleteWorkerRequest{}, err
	}
	req.PreviousDirs = prev
	return req, nil
}

func decodeAdminJSON(w http.ResponseWriter, r *http.Request, dst any) bool {
	if ct := r.Header.Get("Content-Type"); ct != "" {
		typ, _, _ := mime.ParseMediaType(ct)
		if typ != "application/json" {
			http.Error(w, "Ожидается JSON", http.StatusUnsupportedMediaType)
			return false
		}
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 256<<10))
	d.DisallowUnknownFields()
	if err := d.Decode(dst); err != nil || d.Decode(new(any)) != io.EOF {
		http.Error(w, "Некорректный JSON", http.StatusBadRequest)
		return false
	}
	return true
}

func writeAdminError(w http.ResponseWriter, err error) {
	if errors.Is(err, errInvalidProvision) {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	http.Error(w, err.Error(), http.StatusInternalServerError)
}

func adminHandler(b provisionBackend) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		if b == nil {
			http.Error(w, "provisioner unavailable", http.StatusServiceUnavailable)
			return
		}
		switch r.URL.Path {
		case "/admin/workers/ensure":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req ProvisionRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			req, err := validateProvisionRequest(req)
			if err != nil {
				writeAdminError(w, err)
				return
			}
			resp, err := b.EnsureWorker(r.Context(), req)
			if err != nil {
				writeAdminError(w, err)
				return
			}
			jsonOut(w, resp)

		case "/admin/workers/update":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req UpdateLimitsRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			req, err := validateUpdateRequest(req)
			if err != nil {
				writeAdminError(w, err)
				return
			}
			if err := b.UpdateWorker(r.Context(), req); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		case "/admin/workers/freeze":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req workerIDRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			if !ValidWorkerID(req.ID) {
				writeAdminError(w, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision))
				return
			}
			if err := b.FreezeWorker(r.Context(), req.ID); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		case "/admin/workers/unfreeze":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req workerIDRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			if !ValidWorkerID(req.ID) {
				writeAdminError(w, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision))
				return
			}
			if err := b.UnfreezeWorker(r.Context(), req.ID); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		case "/admin/workers/kick":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req workerIDRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			if !ValidWorkerID(req.ID) {
				writeAdminError(w, fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision))
				return
			}
			if err := b.KickWorker(r.Context(), req.ID); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		case "/admin/workers/delete":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			var req DeleteWorkerRequest
			if !decodeAdminJSON(w, r, &req) {
				return
			}
			req, err := validateDeleteRequest(req)
			if err != nil {
				writeAdminError(w, err)
				return
			}
			if err := b.DeleteWorker(r.Context(), req); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		case "/admin/workers/stats":
			if r.Method != http.MethodGet {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			stats, err := b.WorkerStats(r.Context())
			if err != nil {
				writeAdminError(w, err)
				return
			}
			if stats == nil {
				stats = map[string]WorkerStats{}
			}
			jsonOut(w, stats)

		case "/admin/workers/prepare-tools":
			if r.Method != http.MethodPost {
				http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
				return
			}
			if err := b.PrepareTools(r.Context()); err != nil {
				writeAdminError(w, err)
				return
			}
			w.WriteHeader(http.StatusNoContent)

		default:
			missing(w)
		}
	})
}
