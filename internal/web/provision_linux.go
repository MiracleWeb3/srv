//go:build linux

package web

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const (
	defaultWorkerCgroupBase = `/sys/fs/cgroup/system.slice/system-srv\x2dworker.slice`
	defaultWorkersRunDir    = "/run/srv-workers"
)

type linuxProvisioner struct {
	runFn         func(ctx context.Context, name string, args ...string) ([]byte, error)
	lookupUIDFn   func(ctx context.Context, username string) (int, error)
	waitSocketFn  func(ctx context.Context, sockPath string) error
	removeAllFn   func(path string) error
	cgroupBase    string
	workersRunDir string
}

func newLinuxProvisioner() provisionBackend {
	return &linuxProvisioner{
		cgroupBase:    defaultWorkerCgroupBase,
		workersRunDir: defaultWorkersRunDir,
	}
}

func workerUsername(id string) string   { return "srv-u-" + id }
func workerHome(id string) string       { return "/home/srv-u-" + id }
func workerSocketDir(id string) string  { return "/run/srv-workers/" + id }
func workerSocketPath(id string) string { return "/run/srv-workers/" + id + "/pty.sock" }
func workerUnit(id string) string       { return "srv-worker@" + id + ".service" }

func (p *linuxProvisioner) run(ctx context.Context, name string, args ...string) ([]byte, error) {
	if p.runFn != nil {
		return p.runFn(ctx, name, args...)
	}
	cmd := exec.CommandContext(ctx, name, args...)
	return cmd.CombinedOutput()
}

func (p *linuxProvisioner) lookupUID(ctx context.Context, username string) (int, error) {
	if p.lookupUIDFn != nil {
		return p.lookupUIDFn(ctx, username)
	}
	u, err := user.Lookup(username)
	if err != nil {
		return 0, err
	}
	return strconv.Atoi(u.Uid)
}

func (p *linuxProvisioner) waitSocket(ctx context.Context, sockPath string) error {
	if p.waitSocketFn != nil {
		return p.waitSocketFn(ctx, sockPath)
	}
	deadline := time.Now().Add(3 * time.Second)
	for {
		if st, err := os.Lstat(sockPath); err == nil && st.Mode()&os.ModeSocket != 0 {
			return nil
		}
		if time.Now().After(deadline) {
			return fmt.Errorf("сокет воркера %s не появился вовремя", sockPath)
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(50 * time.Millisecond):
		}
	}
}

func (p *linuxProvisioner) removeSocketDir(sockDir string) error {
	clean := filepath.Clean(sockDir)
	if filepath.Dir(clean) != defaultWorkersRunDir || !strings.HasPrefix(clean, defaultWorkersRunDir+"/") {
		return fmt.Errorf("%w: небезопасный путь каталога сокета %q", errInvalidProvision, sockDir)
	}
	if p.removeAllFn != nil {
		return p.removeAllFn(clean)
	}
	return os.RemoveAll(clean)
}

func (p *linuxProvisioner) EnsureWorker(ctx context.Context, req ProvisionRequest) (ProvisionResponse, error) {
	req, err := validateProvisionRequest(req)
	if err != nil {
		return ProvisionResponse{}, err
	}
	usr := workerUsername(req.ID)
	home := workerHome(req.ID)
	sockDir := workerSocketDir(req.ID)
	sockPath := workerSocketPath(req.ID)
	unit := workerUnit(req.ID)

	uid, err := p.lookupUID(ctx, usr)
	if err != nil {
		if out, runErr := p.run(ctx, "useradd",
			"--create-home",
			"--home-dir", home,
			"--shell", "/bin/bash",
			"--user-group",
			usr,
		); runErr != nil {
			return ProvisionResponse{}, fmt.Errorf("useradd %s: %w (%s)", usr, runErr, strings.TrimSpace(string(out)))
		}
		uid, err = p.lookupUID(ctx, usr)
		if err != nil {
			return ProvisionResponse{}, fmt.Errorf("lookup uid %s: %w", usr, err)
		}
	} else {
		// Re-enable shell if the user was previously soft-deleted without purging files.
		_, _ = p.run(ctx, "usermod", "-s", "/bin/bash", usr)
	}
	if uid <= 0 {
		return ProvisionResponse{}, fmt.Errorf("некорректный UID %d для %s", uid, usr)
	}

	if out, err := p.run(ctx, "install", "-d", "-o", usr, "-g", usr, "-m", "0700", home); err != nil {
		return ProvisionResponse{}, fmt.Errorf("install home %s: %w (%s)", home, err, strings.TrimSpace(string(out)))
	}
	if out, err := p.run(ctx, "install", "-d", "-o", "root", "-g", "root", "-m", "0755", defaultWorkersRunDir); err != nil {
		return ProvisionResponse{}, fmt.Errorf("install workers dir: %w (%s)", err, strings.TrimSpace(string(out)))
	}
	if out, err := p.run(ctx, "install", "-d", "-o", usr, "-g", "srv-gate", "-m", "2750", sockDir); err != nil {
		return ProvisionResponse{}, fmt.Errorf("install socket dir %s: %w (%s)", sockDir, err, strings.TrimSpace(string(out)))
	}

	if out, err := p.run(ctx, "nft", "add", "element", "inet", "srv_team_local", "blocked_uids", "{", strconv.Itoa(uid), "}"); err != nil {
		if !strings.Contains(string(out), "File exists") {
			return ProvisionResponse{}, fmt.Errorf("nft add element uid %d: %w (%s)", uid, err, strings.TrimSpace(string(out)))
		}
	}

	for _, dir := range req.AllowedDirs {
		if isWithin(dir, home) {
			continue
		}
		if out, err := p.run(ctx, "setfacl", "-R", "-m", "u:"+usr+":rwX", "-m", "d:u:"+usr+":rwX", "--", dir); err != nil {
			return ProvisionResponse{}, fmt.Errorf("setfacl grant %s: %w (%s)", dir, err, strings.TrimSpace(string(out)))
		}
	}

	if out, err := p.run(ctx, "systemctl", "enable", "--now", unit); err != nil {
		return ProvisionResponse{}, fmt.Errorf("systemctl enable %s: %w (%s)", unit, err, strings.TrimSpace(string(out)))
	}

	if req.MemoryMB > 0 || req.CPUPercent > 0 {
		if err := p.applyLimits(ctx, unit, req.MemoryMB, req.CPUPercent, false); err != nil {
			return ProvisionResponse{}, err
		}
	}

	if err := p.waitSocket(ctx, sockPath); err != nil {
		return ProvisionResponse{}, err
	}

	return ProvisionResponse{
		Socket: sockPath,
		UID:    uid,
		Home:   home,
	}, nil
}

func (p *linuxProvisioner) applyLimits(ctx context.Context, unit string, memoryMB, cpuPercent int, clearUnset bool) error {
	args := []string{"set-property", unit}
	if memoryMB > 0 {
		args = append(args, fmt.Sprintf("MemoryMax=%dM", memoryMB))
	} else if clearUnset {
		args = append(args, "MemoryMax=infinity")
	}
	if cpuPercent > 0 {
		args = append(args, fmt.Sprintf("CPUQuota=%d%%", cpuPercent))
	} else if clearUnset {
		args = append(args, "CPUQuota=")
	}
	if len(args) == 2 {
		return nil
	}
	if out, err := p.run(ctx, "systemctl", args...); err != nil {
		return fmt.Errorf("systemctl set-property %s: %w (%s)", unit, err, strings.TrimSpace(string(out)))
	}
	return nil
}

func (p *linuxProvisioner) UpdateWorker(ctx context.Context, req UpdateLimitsRequest) error {
	req, err := validateUpdateRequest(req)
	if err != nil {
		return err
	}
	usr := workerUsername(req.ID)
	home := workerHome(req.ID)
	unit := workerUnit(req.ID)

	if err := p.applyLimits(ctx, unit, req.MemoryMB, req.CPUPercent, true); err != nil {
		return err
	}

	keep := make(map[string]bool, len(req.AllowedDirs))
	for _, dir := range req.AllowedDirs {
		keep[dir] = true
	}
	for _, prev := range req.PreviousDirs {
		if keep[prev] || isWithin(prev, home) {
			continue
		}
		if out, err := p.run(ctx, "setfacl", "-R", "-x", "u:"+usr, "-x", "d:u:"+usr, "--", prev); err != nil {
			if !strings.Contains(string(out), "No such file or directory") {
				return fmt.Errorf("setfacl revoke %s: %w (%s)", prev, err, strings.TrimSpace(string(out)))
			}
		}
	}
	for _, dir := range req.AllowedDirs {
		if isWithin(dir, home) {
			continue
		}
		if out, err := p.run(ctx, "setfacl", "-R", "-m", "u:"+usr+":rwX", "-m", "d:u:"+usr+":rwX", "--", dir); err != nil {
			return fmt.Errorf("setfacl grant %s: %w (%s)", dir, err, strings.TrimSpace(string(out)))
		}
	}
	return nil
}

func (p *linuxProvisioner) FreezeWorker(ctx context.Context, id string) error {
	if !ValidWorkerID(id) {
		return fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	unit := workerUnit(id)
	if out, err := p.run(ctx, "systemctl", "freeze", unit); err != nil {
		return fmt.Errorf("systemctl freeze %s: %w (%s)", unit, err, strings.TrimSpace(string(out)))
	}
	return nil
}

func (p *linuxProvisioner) UnfreezeWorker(ctx context.Context, id string) error {
	if !ValidWorkerID(id) {
		return fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	unit := workerUnit(id)
	if out, err := p.run(ctx, "systemctl", "thaw", unit); err != nil {
		return fmt.Errorf("systemctl thaw %s: %w (%s)", unit, err, strings.TrimSpace(string(out)))
	}
	return nil
}

func (p *linuxProvisioner) KickWorker(ctx context.Context, id string) error {
	if !ValidWorkerID(id) {
		return fmt.Errorf("%w: недопустимый id воркера", errInvalidProvision)
	}
	unit := workerUnit(id)
	if out, err := p.run(ctx, "systemctl", "restart", unit); err != nil {
		return fmt.Errorf("systemctl restart %s: %w (%s)", unit, err, strings.TrimSpace(string(out)))
	}
	return nil
}

func (p *linuxProvisioner) DeleteWorker(ctx context.Context, req DeleteWorkerRequest) error {
	req, err := validateDeleteRequest(req)
	if err != nil {
		return err
	}
	usr := workerUsername(req.ID)
	home := workerHome(req.ID)
	sockDir := workerSocketDir(req.ID)
	unit := workerUnit(req.ID)

	uid, uidErr := p.lookupUID(ctx, usr)

	if out, err := p.run(ctx, "systemctl", "stop", unit); err != nil {
		msg := string(out)
		if !strings.Contains(msg, "not loaded") && !strings.Contains(msg, "not found") {
			return fmt.Errorf("systemctl stop %s: %w (%s)", unit, err, strings.TrimSpace(msg))
		}
	}
	if out, err := p.run(ctx, "systemctl", "disable", unit); err != nil {
		msg := string(out)
		if !strings.Contains(msg, "not loaded") && !strings.Contains(msg, "No such file") {
			return fmt.Errorf("systemctl disable %s: %w (%s)", unit, err, strings.TrimSpace(msg))
		}
	}

	for _, prev := range req.PreviousDirs {
		if isWithin(prev, home) {
			continue
		}
		if out, err := p.run(ctx, "setfacl", "-R", "-x", "u:"+usr, "-x", "d:u:"+usr, "--", prev); err != nil {
			if !strings.Contains(string(out), "No such file or directory") {
				return fmt.Errorf("setfacl revoke %s: %w (%s)", prev, err, strings.TrimSpace(string(out)))
			}
		}
	}

	if uidErr == nil && uid > 0 {
		if out, err := p.run(ctx, "nft", "delete", "element", "inet", "srv_team_local", "blocked_uids", "{", strconv.Itoa(uid), "}"); err != nil {
			msg := string(out)
			if !strings.Contains(msg, "No such file or directory") && !strings.Contains(msg, "does not exist") {
				return fmt.Errorf("nft delete element uid %d: %w (%s)", uid, err, strings.TrimSpace(msg))
			}
		}
	}

	if err := p.removeSocketDir(sockDir); err != nil && !errors.Is(err, os.ErrNotExist) {
		return fmt.Errorf("remove socket dir %s: %w", sockDir, err)
	}

	if uidErr == nil && uid > 0 {
		if req.PurgeFiles {
			if out, err := p.run(ctx, "userdel", "-r", usr); err != nil {
				return fmt.Errorf("userdel -r %s: %w (%s)", usr, err, strings.TrimSpace(string(out)))
			}
		} else {
			if out, err := p.run(ctx, "usermod", "-L", "-s", "/usr/sbin/nologin", usr); err != nil {
				return fmt.Errorf("usermod %s: %w (%s)", usr, err, strings.TrimSpace(string(out)))
			}
		}
	}
	return nil
}

func (p *linuxProvisioner) WorkerStats(ctx context.Context) (map[string]WorkerStats, error) {
	cgBase := p.cgroupBase
	if cgBase == "" {
		cgBase = defaultWorkerCgroupBase
	}
	runDir := p.workersRunDir
	if runDir == "" {
		runDir = defaultWorkersRunDir
	}

	ids := map[string]struct{}{}
	if entries, err := os.ReadDir(cgBase); err == nil {
		for _, e := range entries {
			if !e.IsDir() {
				continue
			}
			name := e.Name()
			if strings.HasPrefix(name, "srv-worker@") && strings.HasSuffix(name, ".service") {
				id := strings.TrimSuffix(strings.TrimPrefix(name, "srv-worker@"), ".service")
				if ValidWorkerID(id) {
					ids[id] = struct{}{}
				}
			}
		}
	}
	if entries, err := os.ReadDir(runDir); err == nil {
		for _, e := range entries {
			if e.IsDir() && ValidWorkerID(e.Name()) {
				ids[e.Name()] = struct{}{}
			}
		}
	}

	out := make(map[string]WorkerStats, len(ids))
	for id := range ids {
		var st WorkerStats
		unitDir := filepath.Join(cgBase, workerUnit(id))
		if b, err := os.ReadFile(filepath.Join(unitDir, "memory.current")); err == nil {
			if v, err := strconv.ParseUint(strings.TrimSpace(string(b)), 10, 64); err == nil {
				st.MemoryBytes = v
			}
		}
		if b, err := os.ReadFile(filepath.Join(unitDir, "cpu.stat")); err == nil {
			for _, line := range strings.Split(string(b), "\n") {
				fields := strings.Fields(line)
				if len(fields) == 2 && fields[0] == "usage_usec" {
					if v, err := strconv.ParseUint(fields[1], 10, 64); err == nil {
						st.CPUUsec = v
					}
					break
				}
			}
		}
		procs, procsErr := os.ReadFile(filepath.Join(unitDir, "cgroup.procs"))
		freeze, _ := os.ReadFile(filepath.Join(unitDir, "cgroup.freeze"))
		if procsErr == nil && len(bytes.TrimSpace(procs)) > 0 && strings.TrimSpace(string(freeze)) != "1" {
			st.Active = true
		}
		if uid, err := p.lookupUID(ctx, workerUsername(id)); err == nil && uid > 0 {
			st.UID = uid
		}
		out[id] = st
	}
	return out, nil
}
