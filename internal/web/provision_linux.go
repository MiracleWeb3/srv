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
	"sync"
	"syscall"
	"time"
)

const (
	defaultWorkerCgroupBase = `/sys/fs/cgroup/system.slice/system-srv\x2dworker.slice`
	defaultWorkersRunDir    = "/run/srv-workers"
	sharedToolsGroup        = "srv-tools"
)

type linuxProvisioner struct {
	runFn            func(ctx context.Context, name string, args ...string) ([]byte, error)
	lookupUIDFn      func(ctx context.Context, username string) (int, error)
	waitSocketFn     func(ctx context.Context, sockPath string) error
	removeAllFn      func(path string) error
	syncToolsFn      func(ctx context.Context, full bool) error
	reconcileLinksFn func(home string, uid int, isolated []string) error
	cgroupBase       string
	workersRunDir    string
}

func newLinuxProvisioner() provisionBackend {
	return &linuxProvisioner{
		cgroupBase:    defaultWorkerCgroupBase,
		workersRunDir: defaultWorkersRunDir,
	}
}

func workerUsername(id string) string   { return "srv-u-" + id }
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
	if err := p.syncTools(ctx, true); err != nil {
		return ProvisionResponse{}, fmt.Errorf("sync shared tools: %w", err)
	}
	if err := p.reconcileLinks(home, uid, req.IsolatedAgents); err != nil {
		return ProvisionResponse{}, fmt.Errorf("link shared tools %s: %w", home, err)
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
	if uid, err := p.lookupUID(ctx, usr); err == nil && uid > 0 {
		if err := p.reconcileLinks(home, uid, req.IsolatedAgents); err != nil {
			return fmt.Errorf("link shared tools %s: %w", home, err)
		}
	}
	return nil
}

func (p *linuxProvisioner) PrepareTools(ctx context.Context) error {
	return p.syncTools(ctx, false)
}

func (p *linuxProvisioner) syncTools(ctx context.Context, full bool) error {
	if p.syncToolsFn != nil {
		return p.syncToolsFn(ctx, full)
	}
	if p.runFn != nil {
		return nil
	}
	return syncSharedTools(ctx, full)
}

func (p *linuxProvisioner) reconcileLinks(home string, uid int, isolated []string) error {
	if p.reconcileLinksFn != nil {
		return p.reconcileLinksFn(home, uid, isolated)
	}
	if p.runFn != nil {
		return nil
	}
	return reconcileWorkerToolLinks(home, ownerToolsHome, uid, uid, isolated)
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
	return p.waitSocket(ctx, workerSocketPath(id))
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

type workerToolLink struct {
	agents []string // empty = always shared across workers
	rel    string
	target string
	isDir  bool
}

func workerToolLinks(ownerHome string) []workerToolLink {
	return []workerToolLink{
		{agents: []string{"jcode"}, rel: ".jcode", target: filepath.Join(ownerHome, ".jcode"), isDir: true},
		{agents: []string{"jcode"}, rel: ".config/jcode", target: filepath.Join(ownerHome, ".config/jcode"), isDir: true},
		{agents: []string{"claude"}, rel: ".claude", target: filepath.Join(ownerHome, ".claude"), isDir: true},
		{agents: []string{"claude"}, rel: ".claude.json", target: filepath.Join(ownerHome, ".claude.json"), isDir: false},
		{agents: []string{"codex"}, rel: ".codex", target: filepath.Join(ownerHome, ".codex"), isDir: true},
		{agents: []string{"codex"}, rel: ".config/codex", target: filepath.Join(ownerHome, ".config/codex"), isDir: true},
		{agents: []string{"agy", "gemini"}, rel: ".gemini", target: filepath.Join(ownerHome, ".gemini"), isDir: true},
		{agents: []string{"agy", "gemini"}, rel: ".config/antigravity", target: filepath.Join(ownerHome, ".config/antigravity"), isDir: true},
		{agents: []string{"pi"}, rel: ".pi", target: filepath.Join(ownerHome, ".pi"), isDir: true},
		{rel: ".omc", target: filepath.Join(ownerHome, ".omc"), isDir: true},
		{rel: ".config/omc", target: filepath.Join(ownerHome, ".config/omc"), isDir: true},
		{rel: ".omx", target: filepath.Join(ownerHome, ".omx"), isDir: true},
		{rel: ".agents", target: filepath.Join(ownerHome, ".agents"), isDir: true},
		{rel: ".agent", target: filepath.Join(ownerHome, ".agent"), isDir: true},
		{rel: ".config/ponytail", target: filepath.Join(ownerHome, ".config/ponytail"), isDir: true},
	}
}

func isToolLinkIsolated(agents, isolated []string) bool {
	if len(agents) == 0 || len(isolated) == 0 {
		return false
	}
	for _, a := range agents {
		for _, iso := range isolated {
			if strings.EqualFold(a, iso) {
				return true
			}
		}
	}
	return false
}

func ensureWorkerDir(dir string, uid, gid int) error {
	if err := os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	_ = os.Chown(dir, uid, gid)
	return os.Chmod(dir, 0700)
}

func reconcileWorkerToolLinks(home, ownerHome string, uid, gid int, isolated []string) error {
	for _, link := range workerToolLinks(ownerHome) {
		dst := filepath.Join(home, link.rel)
		if isToolLinkIsolated(link.agents, isolated) {
			fi, err := os.Lstat(dst)
			if err == nil && fi.Mode()&os.ModeSymlink != 0 {
				if cur, rerr := os.Readlink(dst); rerr == nil && isWithin(cur, ownerHome) {
					if err := os.Remove(dst); err != nil {
						return err
					}
				}
			}
			if link.isDir {
				if _, err := os.Lstat(dst); os.IsNotExist(err) {
					if err := ensureWorkerDir(dst, uid, gid); err != nil {
						return err
					}
				}
			}
			continue
		}
		if _, err := os.Lstat(link.target); err != nil {
			continue
		}
		if parent := filepath.Dir(dst); parent != home {
			if err := ensureWorkerDir(parent, uid, gid); err != nil {
				return err
			}
		}
		if fi, err := os.Lstat(dst); err == nil {
			if fi.Mode()&os.ModeSymlink != 0 {
				if cur, rerr := os.Readlink(dst); rerr == nil && cur == link.target {
					continue
				}
			}
			if err := os.RemoveAll(dst); err != nil {
				return err
			}
		}
		if err := os.Symlink(link.target, dst); err != nil {
			return err
		}
		_ = os.Lchown(dst, uid, gid)
	}
	return nil
}

var (
	sharedToolsMu       sync.Mutex
	sharedToolsLastSync time.Time
)

func ensureSharedToolsGroup(ctx context.Context) (int, error) {
	if g, err := user.LookupGroup(sharedToolsGroup); err == nil {
		return strconv.Atoi(g.Gid)
	}
	if out, err := exec.CommandContext(ctx, "groupadd", "--system", sharedToolsGroup).CombinedOutput(); err != nil {
		if g, lerr := user.LookupGroup(sharedToolsGroup); lerr == nil {
			return strconv.Atoi(g.Gid)
		}
		return 0, fmt.Errorf("groupadd %s: %w (%s)", sharedToolsGroup, err, strings.TrimSpace(string(out)))
	}
	g, err := user.LookupGroup(sharedToolsGroup)
	if err != nil {
		return 0, err
	}
	return strconv.Atoi(g.Gid)
}

func applySharedEntryPerms(path string, info os.FileInfo, gid int, rw bool) {
	mode := info.Mode()
	if mode&os.ModeSymlink != 0 {
		return
	}
	isDir := mode.IsDir()
	if !isDir && !mode.IsRegular() {
		return
	}
	if st, ok := info.Sys().(*syscall.Stat_t); ok && int(st.Gid) != gid {
		_ = os.Chown(path, -1, gid)
	}
	perm := mode & os.ModePerm
	var want os.FileMode
	if isDir {
		if rw {
			want = perm | 0770
			if mode&os.ModeSetgid == 0 {
				_ = os.Chmod(path, want|os.ModeSetgid)
				return
			}
		} else {
			want = perm | 0750
		}
	} else {
		if rw {
			want = perm | 0660
			if perm&0100 != 0 {
				want |= 0110
			}
		} else {
			want = perm | 0640
			if perm&0100 != 0 {
				want |= 0150
			}
		}
	}
	if want != perm {
		_ = os.Chmod(path, want|(mode&(os.ModeSetuid|os.ModeSetgid|os.ModeSticky)))
	}
}

func syncSharedTools(ctx context.Context, full bool) error {
	gid, err := ensureSharedToolsGroup(ctx)
	if err != nil {
		return err
	}
	if err := syncSharedToolsWithGID(ownerToolsHome, gid, full); err != nil {
		return err
	}
	if full {
		reconcileExistingWorkers(ownerToolsHome)
	}
	return nil
}

func syncSharedToolsWithGID(ownerHome string, gid int, full bool) error {
	roPaths := []string{
		filepath.Join(ownerHome, ".local/bin"),
		filepath.Join(ownerHome, ".local/lib"),
		filepath.Join(ownerHome, ".local/share/uv"),
		filepath.Join(ownerHome, ".local/share/pi-node"),
		filepath.Join(ownerHome, ".local/share/pi-tools"),
		filepath.Join(ownerHome, ".agents"),
		filepath.Join(ownerHome, ".agent"),
		filepath.Join(ownerHome, ".secrets/claude_code.oauth_token"),
	}
	rwPaths := []string{
		filepath.Join(ownerHome, ".jcode"),
		filepath.Join(ownerHome, ".config/jcode"),
		filepath.Join(ownerHome, ".claude"),
		filepath.Join(ownerHome, ".claude.json"),
		filepath.Join(ownerHome, ".codex"),
		filepath.Join(ownerHome, ".config/codex"),
		filepath.Join(ownerHome, ".gemini"),
		filepath.Join(ownerHome, ".config/antigravity"),
		filepath.Join(ownerHome, ".omc"),
		filepath.Join(ownerHome, ".config/omc"),
		filepath.Join(ownerHome, ".omx"),
		filepath.Join(ownerHome, ".pi"),
		filepath.Join(ownerHome, ".config/ponytail"),
	}

	// Fast hot path: always fix top-level dirs & auth/config files that tools rewrite with 0600.
	hotFiles := []string{
		filepath.Join(ownerHome, ".jcode"),
		filepath.Join(ownerHome, ".jcode/openai-auth.json"),
		filepath.Join(ownerHome, ".jcode/auth-refresh-state.json"),
		filepath.Join(ownerHome, ".jcode/auth-validation.json"),
		filepath.Join(ownerHome, ".jcode/config.toml"),
		filepath.Join(ownerHome, ".jcode/mcp.json"),
		filepath.Join(ownerHome, ".config/jcode"),
		filepath.Join(ownerHome, ".claude"),
		filepath.Join(ownerHome, ".claude.json"),
		filepath.Join(ownerHome, ".claude/settings.json"),
		filepath.Join(ownerHome, ".codex"),
		filepath.Join(ownerHome, ".codex/auth.json"),
		filepath.Join(ownerHome, ".codex/config.toml"),
		filepath.Join(ownerHome, ".gemini"),
		filepath.Join(ownerHome, ".gemini/antigravity-cli"),
		filepath.Join(ownerHome, ".gemini/antigravity-cli/antigravity-oauth-token"),
		filepath.Join(ownerHome, ".gemini/antigravity-cli/settings.json"),
		filepath.Join(ownerHome, ".config/antigravity"),
		filepath.Join(ownerHome, ".omx"),
		filepath.Join(ownerHome, ".omc"),
		filepath.Join(ownerHome, ".secrets/claude_code.oauth_token"),
	}
	for _, p := range hotFiles {
		if info, err := os.Lstat(p); err == nil {
			rw := !strings.HasPrefix(p, filepath.Join(ownerHome, ".secrets"))
			applySharedEntryPerms(p, info, gid, rw)
		}
	}
	if matches, err := filepath.Glob(filepath.Join(ownerHome, ".config/jcode/*")); err == nil {
		for _, p := range matches {
			if info, err := os.Lstat(p); err == nil {
				applySharedEntryPerms(p, info, gid, true)
			}
		}
	}

	sharedToolsMu.Lock()
	doWalk := full || time.Since(sharedToolsLastSync) >= 5*time.Second
	if doWalk {
		sharedToolsLastSync = time.Now()
	}
	sharedToolsMu.Unlock()

	if !doWalk {
		return nil
	}

	walkTree := func(root string, rw, skipHeavy bool) {
		if _, err := os.Lstat(root); err != nil {
			return
		}
		_ = filepath.WalkDir(root, func(p string, d os.DirEntry, err error) error {
			if err != nil {
				return nil
			}
			if skipHeavy && d.IsDir() {
				name := d.Name()
				if name == "node_modules" || name == ".venv" || strings.HasPrefix(p, filepath.Join(ownerHome, ".pi/agent/install")) {
					info, ierr := d.Info()
					if ierr == nil {
						applySharedEntryPerms(p, info, gid, rw)
					}
					return filepath.SkipDir
				}
			}
			info, ierr := d.Info()
			if ierr == nil {
				applySharedEntryPerms(p, info, gid, rw)
			}
			return nil
		})
	}
	for _, p := range roPaths {
		walkTree(p, false, !full)
	}
	for _, p := range rwPaths {
		walkTree(p, true, !full)
	}
	return nil
}

func reconcileExistingWorkers(ownerHome string) {
	store, err := NewGrantStore("/var/lib/srv-gate/.config/srv/grants.json")
	if err != nil {
		return
	}
	for _, gr := range store.List() {
		usr := workerUsername(gr.ID)
		u, err := user.Lookup(usr)
		if err != nil {
			continue
		}
		uid, uerr := strconv.Atoi(u.Uid)
		gid, gerr := strconv.Atoi(u.Gid)
		if uerr != nil || gerr != nil || uid <= 0 {
			continue
		}
		_ = reconcileWorkerToolLinks(workerHome(gr.ID), ownerHome, uid, gid, gr.IsolatedAgents)
	}
}
