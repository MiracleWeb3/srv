package updater

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	// Primary release feed: GitHub Releases "latest" (auto-published on push to main).
	// Fallback release feed: direct VPS mirror.
	DefaultGitHubBase = "https://github.com/MiracleWeb3/srv/releases/latest/download"
	DefaultMirrorBase = "https://get.95.133.236.222.sslip.io"
)

// AssetName returns the release CLI binary filename for the given OS and architecture.
func AssetName(goos, goarch string) (string, bool) {
	switch goos {
	case "linux", "darwin":
		if goarch == "amd64" || goarch == "arm64" {
			return fmt.Sprintf("srv-%s-%s", goos, goarch), true
		}
	case "windows":
		if goarch == "amd64" {
			return "srv-windows-amd64.exe", true
		}
	}
	return "", false
}

// DesktopAssetName returns the release Desktop GUI binary filename for the given OS and architecture.
func DesktopAssetName(goos, goarch string) (string, bool) {
	switch {
	case goos == "linux" && goarch == "amd64":
		return "srv-desktop-linux-amd64", true
	case goos == "windows" && goarch == "amd64":
		return "srv-desktop-windows-amd64.exe", true
	case goos == "darwin" && goarch == "arm64":
		return "srv-desktop-darwin-arm64", true
	default:
		return "", false
	}
}

// InstallerAssetName returns the Pure-Rust interactive installer + Arcade binary filename when available.
func InstallerAssetName(goos, goarch string) (string, bool) {
	switch {
	case goos == "linux" && (goarch == "amd64" || goarch == "arm64"):
		return fmt.Sprintf("srv-installer-%s-%s", goos, goarch), true
	case goos == "windows" && goarch == "amd64":
		return "srv-installer-windows-amd64.exe", true
	default:
		return "", false
	}
}

// ReleaseBases returns the ordered list of release base URLs to check.
func ReleaseBases() []string {
	if custom := strings.TrimSpace(os.Getenv("SRV_RELEASE_URL")); custom != "" {
		return []string{strings.TrimRight(custom, "/")}
	}
	return []string{DefaultGitHubBase, DefaultMirrorBase}
}

type manifestAsset struct {
	SHA256 string `json:"sha256"`
	Size   int64  `json:"size"`
}

type latestJSON struct {
	Version string                   `json:"version"`
	Assets  map[string]manifestAsset `json:"assets"`
}

type hostManifest struct {
	Base    string
	Label   string
	Version string
	Assets  map[string]manifestAsset
	Latency time.Duration
}

func isValidHex64(s string) bool {
	if len(s) != 64 {
		return false
	}
	for _, r := range s {
		if !((r >= '0' && r <= '9') || (r >= 'a' && r <= 'f')) {
			return false
		}
	}
	return true
}

func parseSemver(v string) [3]int {
	v = strings.TrimPrefix(strings.TrimSpace(v), "v")
	var out [3]int
	parts := strings.Split(v, ".")
	for i := 0; i < 3 && i < len(parts); i++ {
		digits := parts[i]
		if idx := strings.IndexFunc(digits, func(r rune) bool { return r < '0' || r > '9' }); idx >= 0 {
			digits = digits[:idx]
		}
		out[i], _ = strconv.Atoi(digits)
	}
	return out
}

func semverGreater(a, b [3]int) bool {
	for i := 0; i < 3; i++ {
		if a[i] != b[i] {
			return a[i] > b[i]
		}
	}
	return false
}

func fileSHA256(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

func parseChecksum(manifest, asset string) (string, bool) {
	for _, line := range strings.Split(manifest, "\n") {
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		name := strings.TrimPrefix(fields[1], "*")
		sum := strings.ToLower(fields[0])
		if name == asset && isValidHex64(sum) {
			return sum, true
		}
	}
	return "", false
}

func hostLabel(base string) string {
	switch {
	case strings.Contains(base, "github.com"):
		return "GitHub"
	case strings.Contains(base, "95.133.236.222"):
		return "Fast Mirror"
	default:
		return base
	}
}

func fetchOneManifest(ctx context.Context, client *http.Client, base, cliAsset, desktopAsset string) (*hostManifest, error) {
	base = strings.TrimRight(base, "/")
	start := time.Now()
	reqCtx, cancel := context.WithTimeout(ctx, 6*time.Second)
	defer cancel()

	// Fast path: latest.json gives version + SHA-256 + sizes for all assets in one request.
	if req, err := http.NewRequestWithContext(reqCtx, http.MethodGet, base+"/latest.json", nil); err == nil {
		if res, err := client.Do(req); err == nil {
			body, readErr := io.ReadAll(io.LimitReader(res.Body, 256<<10))
			res.Body.Close()
			if readErr == nil && res.StatusCode == http.StatusOK {
				var lj latestJSON
				if json.Unmarshal(body, &lj) == nil && len(lj.Assets) > 0 {
					clean := make(map[string]manifestAsset, len(lj.Assets))
					for name, meta := range lj.Assets {
						sum := strings.ToLower(strings.TrimSpace(meta.SHA256))
						if isValidHex64(sum) {
							clean[name] = manifestAsset{SHA256: sum, Size: meta.Size}
						}
					}
					if _, hasCLI := clean[cliAsset]; hasCLI || (desktopAsset != "" && clean[desktopAsset].SHA256 != "") {
						return &hostManifest{
							Base:    base,
							Label:   hostLabel(base),
							Version: strings.TrimPrefix(strings.TrimSpace(lj.Version), "v"),
							Assets:  clean,
							Latency: time.Since(start),
						}, nil
					}
				}
			}
		}
	}

	// Fallback: SHA256SUMS (+ optional <desktopAsset>.sha256)
	req, err := http.NewRequestWithContext(reqCtx, http.MethodGet, base+"/SHA256SUMS", nil)
	if err != nil {
		return nil, err
	}
	res, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	body, readErr := io.ReadAll(io.LimitReader(res.Body, 64<<10))
	res.Body.Close()
	if readErr != nil || res.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s/SHA256SUMS: HTTP %d", base, res.StatusCode)
	}
	assets := map[string]manifestAsset{}
	if sum, ok := parseChecksum(string(body), cliAsset); ok {
		assets[cliAsset] = manifestAsset{SHA256: sum}
	}
	if desktopAsset != "" {
		if sum, ok := parseChecksum(string(body), desktopAsset); ok {
			assets[desktopAsset] = manifestAsset{SHA256: sum}
		} else if dReq, err := http.NewRequestWithContext(reqCtx, http.MethodGet, base+"/"+desktopAsset+".sha256", nil); err == nil {
			if dRes, err := client.Do(dReq); err == nil {
				dBody, dErr := io.ReadAll(io.LimitReader(dRes.Body, 16<<10))
				dRes.Body.Close()
				if dErr == nil && dRes.StatusCode == http.StatusOK {
					if dSum, ok := parseChecksum(string(dBody), desktopAsset); ok {
						assets[desktopAsset] = manifestAsset{SHA256: dSum}
					}
				}
			}
		}
	}
	if len(assets) == 0 {
		return nil, fmt.Errorf("%s: release checksums missing %s", base, cliAsset)
	}
	return &hostManifest{
		Base:    base,
		Label:   hostLabel(base),
		Assets:  assets,
		Latency: time.Since(start),
	}, nil
}

// raceManifests queries all configured release feeds concurrently and picks the newest / fastest host.
func raceManifests(ctx context.Context, client *http.Client, bases []string, cliAsset, desktopAsset string) (*hostManifest, error) {
	if len(bases) == 0 {
		return nil, errors.New("no release feeds configured")
	}
	if len(bases) == 1 {
		return fetchOneManifest(ctx, client, bases[0], cliAsset, desktopAsset)
	}

	var (
		mu      sync.Mutex
		found   []*hostManifest
		lastErr error
		wg      sync.WaitGroup
	)
	firstCh := make(chan struct{}, len(bases))
	for _, b := range bases {
		wg.Add(1)
		go func(base string) {
			defer wg.Done()
			m, err := fetchOneManifest(ctx, client, base, cliAsset, desktopAsset)
			mu.Lock()
			if err == nil && m != nil {
				found = append(found, m)
				select {
				case firstCh <- struct{}{}:
				default:
				}
			} else if err != nil {
				lastErr = err
			}
			mu.Unlock()
		}(b)
	}

	doneCh := make(chan struct{})
	go func() {
		wg.Wait()
		close(doneCh)
	}()

	select {
	case <-doneCh:
	case <-firstCh:
		// Wait briefly for the sibling host in case it carries a newer semver.
		select {
		case <-doneCh:
		case <-time.After(750 * time.Millisecond):
		}
	case <-ctx.Done():
		return nil, ctx.Err()
	}

	mu.Lock()
	defer mu.Unlock()
	if len(found) == 0 {
		if lastErr != nil {
			return nil, lastErr
		}
		return nil, errors.New("failed to reach any release feed")
	}
	best := found[0]
	for _, cand := range found[1:] {
		bv, cv := parseSemver(best.Version), parseSemver(cand.Version)
		if semverGreater(cv, bv) || (cv == bv && cand.Latency < best.Latency) {
			best = cand
		}
	}
	return best, nil
}

func isTTYWriter(w io.Writer) bool {
	f, ok := w.(*os.File)
	if !ok {
		return false
	}
	fi, err := f.Stat()
	return err == nil && (fi.Mode()&os.ModeCharDevice) != 0
}

func isInteractiveTTY(out io.Writer) bool {
	return isTTYWriter(out) && isTTYWriter(os.Stdin)
}

var (
	installerIdleTimeout = 8 * time.Second
	assetIdleTimeout     = 15 * time.Second
)

func withIdleTimeout(parent context.Context, total, idle time.Duration) (context.Context, func(), context.CancelFunc) {
	ctx, cancel := context.WithTimeout(parent, total)
	if idle <= 0 || idle >= total {
		return ctx, func() {}, cancel
	}
	timer := time.AfterFunc(idle, cancel)
	touch := func() { timer.Reset(idle) }
	stop := func() {
		timer.Stop()
		cancel()
	}
	return ctx, touch, stop
}

func orderDownloadBases(primary string, bases []string) []string {
	var out []string
	add := func(raw string) {
		b := strings.TrimRight(strings.TrimSpace(raw), "/")
		if b == "" {
			return
		}
		for _, prev := range out {
			if prev == b {
				return
			}
		}
		out = append(out, b)
	}
	add(primary)
	for _, b := range bases {
		add(b)
	}
	return out
}

type progressReader struct {
	r          io.Reader
	total      int64
	got        int64
	label      string
	out        io.Writer
	tty        bool
	start      time.Time
	lastLog    time.Time
	onProgress func()
}

func (p *progressReader) Read(buf []byte) (int, error) {
	n, err := p.r.Read(buf)
	if n > 0 {
		p.got += int64(n)
		if p.onProgress != nil {
			p.onProgress()
		}
		if p.tty && p.out != nil && time.Since(p.lastLog) >= 80*time.Millisecond {
			p.render(false)
			p.lastLog = time.Now()
		}
	}
	return n, err
}

func (p *progressReader) render(final bool) {
	if !p.tty || p.out == nil {
		return
	}
	el := time.Since(p.start).Seconds()
	if el < 0.05 {
		el = 0.05
	}
	mbGot := float64(p.got) / (1024 * 1024)
	spd := mbGot / el
	const barW = 22
	if p.total > 0 {
		frac := float64(p.got) / float64(p.total)
		if frac > 1 {
			frac = 1
		}
		fill := int(frac*barW + 0.5)
		if fill > barW {
			fill = barW
		}
		mbTot := float64(p.total) / (1024 * 1024)
		fmt.Fprintf(p.out, "\r  ↓ %-7s [%s%s] %5.1f%%  %.1f/%.1f MB  %.1f MB/s  ",
			p.label, strings.Repeat("█", fill), strings.Repeat("░", barW-fill),
			frac*100, mbGot, mbTot, spd)
	} else {
		fmt.Fprintf(p.out, "\r  ↓ %-7s %.1f MB  %.1f MB/s  ", p.label, mbGot, spd)
	}
	if final {
		fmt.Fprintln(p.out)
	}
}

func userFallbackPath(destPath string) (string, bool) {
	if runtime.GOOS == "windows" {
		if la := strings.TrimSpace(os.Getenv("LOCALAPPDATA")); la != "" {
			return filepath.Join(la, "SRV", filepath.Base(destPath)), true
		}
		return "", false
	}
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		return "", false
	}
	return filepath.Join(home, ".local", "bin", filepath.Base(destPath)), true
}

func isPermissionError(err error) bool {
	return errors.Is(err, os.ErrPermission) || strings.Contains(strings.ToLower(err.Error()), "permission denied")
}

// downloadAndReplace fetches asset from base, verifies SHA-256, and atomically installs at destPath.
// On Unix, if destPath's directory is read-only (e.g. /usr/bin from .deb), transparently falls back to ~/.local/bin.
func downloadAndReplace(
	ctx context.Context,
	client *http.Client,
	base, asset, expectedSum string,
	expectedSize int64,
	destPath, label string,
	out io.Writer,
) (updated bool, finalPath string, err error) {
	finalPath = destPath
	if curSum, rerr := fileSHA256(destPath); rerr == nil && strings.EqualFold(curSum, expectedSum) {
		return false, destPath, nil
	}
	// If destPath is a system path like /usr/bin/srv-desktop, also check user override ~/.local/bin/...
	if fb, ok := userFallbackPath(destPath); ok && fb != destPath {
		if curSum, rerr := fileSHA256(fb); rerr == nil && strings.EqualFold(curSum, expectedSum) {
			return false, fb, nil
		}
	}

	// Ensure target directory is writable before downloading a 33MB desktop binary.
	targetPath := destPath
	dir := filepath.Dir(targetPath)
	if err := os.MkdirAll(dir, 0755); err != nil {
		if isPermissionError(err) {
			if fb, ok := userFallbackPath(destPath); ok && fb != destPath {
				targetPath = fb
				dir = filepath.Dir(targetPath)
				if mkErr := os.MkdirAll(dir, 0755); mkErr != nil {
					return false, targetPath, mkErr
				}
			} else {
				return false, targetPath, err
			}
		} else {
			return false, targetPath, err
		}
	}
	tmp, err := os.CreateTemp(dir, ".srv-update-*")
	if err != nil && isPermissionError(err) {
		if fb, ok := userFallbackPath(destPath); ok && fb != destPath {
			targetPath = fb
			dir = filepath.Dir(targetPath)
			if mkErr := os.MkdirAll(dir, 0755); mkErr == nil {
				tmp, err = os.CreateTemp(dir, ".srv-update-*")
			}
		}
	}
	if err != nil {
		return false, targetPath, err
	}
	tmpPath := tmp.Name()
	cleanup := true
	defer func() {
		if cleanup {
			_ = os.Remove(tmpPath)
		}
	}()

	tty := isTTYWriter(out)
	if out != nil && !tty {
		fmt.Fprintf(out, "◆ Updating %s (%s)…\n", label, asset)
	}

	dlCtx, touch, cancel := withIdleTimeout(ctx, 180*time.Second, assetIdleTimeout)
	defer cancel()
	req, err := http.NewRequestWithContext(dlCtx, http.MethodGet, strings.TrimRight(base, "/")+"/"+asset, nil)
	if err != nil {
		tmp.Close()
		return false, targetPath, err
	}
	res, err := client.Do(req)
	if err != nil {
		tmp.Close()
		return false, targetPath, err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		tmp.Close()
		return false, targetPath, fmt.Errorf("%s/%s: HTTP %d", base, asset, res.StatusCode)
	}
	touch()
	totSize := expectedSize
	if res.ContentLength > 0 {
		totSize = res.ContentLength
	}

	pr := &progressReader{
		r:          io.LimitReader(res.Body, 256<<20),
		total:      totSize,
		label:      label,
		out:        out,
		tty:        tty,
		start:      time.Now(),
		onProgress: touch,
	}
	h := sha256.New()
	if _, err := io.Copy(io.MultiWriter(tmp, h), pr); err != nil {
		tmp.Close()
		return false, targetPath, err
	}
	pr.render(true)
	if err := tmp.Chmod(0755); err != nil {
		tmp.Close()
		return false, targetPath, err
	}
	if err := tmp.Close(); err != nil {
		return false, targetPath, err
	}

	actualSum := hex.EncodeToString(h.Sum(nil))
	if actualSum != expectedSum {
		return false, targetPath, errors.New("update checksum mismatch")
	}

	if err := replaceBinary(targetPath, tmpPath); err != nil {
		return false, targetPath, err
	}
	cleanup = false
	return true, targetPath, nil
}

func downloadAndReplaceWithFallback(
	ctx context.Context,
	client *http.Client,
	primaryBase string,
	bases []string,
	asset, expectedSum string,
	expectedSize int64,
	destPath, label string,
	out io.Writer,
) (updated bool, finalPath string, err error) {
	ordered := orderDownloadBases(primaryBase, bases)
	var lastErr error
	tty := isTTYWriter(out)
	for i, base := range ordered {
		if i > 0 && out != nil && tty {
			fmt.Fprintf(out, "\r  ↻ %-7s switching to %s…\n", label, hostLabel(base))
		}
		upd, fp, dlErr := downloadAndReplace(ctx, client, base, asset, expectedSum, expectedSize, destPath, label, out)
		if dlErr == nil {
			return upd, fp, nil
		}
		lastErr = dlErr
		if ctx.Err() != nil {
			return false, fp, lastErr
		}
	}
	return false, destPath, lastErr
}

// CheckAndApply checks configured release feeds for a newer CLI binary matching the
// current OS/arch, verifies SHA-256, and atomically replaces exePath.
// Returns (true, nil) if the binary was replaced, (false, nil) if already up to date.
func CheckAndApply(ctx context.Context, client *http.Client, bases []string, exePath, goos, goarch string, out io.Writer) (bool, error) {
	asset, ok := AssetName(goos, goarch)
	if !ok {
		return false, nil
	}
	if _, err := os.Stat(exePath); err != nil {
		return false, err
	}
	if client == nil {
		client = &http.Client{Timeout: 0}
	}
	m, err := raceManifests(ctx, client, bases, asset, "")
	if err != nil {
		return false, err
	}
	meta, ok := m.Assets[asset]
	if !ok || meta.SHA256 == "" {
		return false, fmt.Errorf("manifest missing checksum for %s", asset)
	}
	updated, _, err := downloadAndReplaceWithFallback(ctx, client, m.Base, bases, asset, meta.SHA256, meta.Size, exePath, "srv", out)
	return updated, err
}

// FindInstalledDesktop locates an existing srv-desktop binary across standard Linux, macOS, and Windows paths.
func FindInstalledDesktop(cliExe, goos string) string {
	binName := "srv-desktop"
	if goos == "windows" {
		binName = "srv-desktop.exe"
	}
	candidates := []string{}
	if goos == "windows" {
		if cliExe != "" {
			candidates = append(candidates, filepath.Join(filepath.Dir(cliExe), binName))
		}
		if la := strings.TrimSpace(os.Getenv("LOCALAPPDATA")); la != "" {
			candidates = append(candidates,
				filepath.Join(la, "SRV", binName),
				filepath.Join(la, "Programs", "SRV", binName),
			)
		}
	} else {
		// On Unix, prefer user-local ~/.local/bin overlay over read-only /usr/bin (.deb).
		if cliExe != "" {
			dir := filepath.Dir(cliExe)
			if dir != "/usr/bin" && dir != "/usr/local/bin" {
				candidates = append(candidates, filepath.Join(dir, binName))
			}
		}
		if home, err := os.UserHomeDir(); err == nil && home != "" {
			candidates = append(candidates, filepath.Join(home, ".local", "bin", binName))
		}
		candidates = append(candidates, "/usr/bin/"+binName, "/usr/local/bin/"+binName)
	}
	for _, p := range candidates {
		if fi, err := os.Stat(p); err == nil && !fi.IsDir() {
			return p
		}
	}
	return ""
}

func matchesInstalledSHA(path, expectedSum string) (string, bool) {
	if cur, err := fileSHA256(path); err == nil && strings.EqualFold(cur, expectedSum) {
		return path, true
	}
	if fb, ok := userFallbackPath(path); ok && fb != path {
		if cur, err := fileSHA256(fb); err == nil && strings.EqualFold(cur, expectedSum) {
			return fb, true
		}
	}
	return path, false
}

// DefaultDesktopInstallPath returns the preferred user-writable path when installing srv-desktop via `--desktop`.
func DefaultDesktopInstallPath(cliExe, goos string) string {
	binName := "srv-desktop"
	if goos == "windows" {
		binName = "srv-desktop.exe"
		if la := strings.TrimSpace(os.Getenv("LOCALAPPDATA")); la != "" {
			return filepath.Join(la, "SRV", binName)
		}
	} else if home, err := os.UserHomeDir(); err == nil && home != "" {
		return filepath.Join(home, ".local", "bin", binName)
	}
	if cliExe != "" {
		return filepath.Join(filepath.Dir(cliExe), binName)
	}
	return binName
}

// Options configures `srv update` execution.
type Options struct {
	IncludeCLI     bool
	IncludeDesktop bool // explicit --desktop / --all (install even if absent)
	AutoDesktop    bool // update desktop automatically if already installed
	CheckOnly      bool
	Plain          bool   // disable interactive srv-installer Arcade UI (--plain / SRV_PLAIN=1)
	GOOS           string
	GOARCH         string
	CLIExe         string
	DesktopExe     string // optional override for tests
	CacheDir       string // optional override for srv-installer cache directory (tests)
	ForceNative    bool   // test hook: treat out as an interactive TTY
	Bases          []string
	Client         *http.Client
}

func dirWritable(dir string) bool {
	if dir == "" {
		return false
	}
	if err := os.MkdirAll(dir, 0755); err != nil {
		return false
	}
	f, err := os.CreateTemp(dir, ".srv-wprobe-*")
	if err != nil {
		return false
	}
	name := f.Name()
	_ = f.Close()
	_ = os.Remove(name)
	return true
}

func resolveInstallBinDir(cliExe, desktopPath string, needCLI bool) string {
	target := cliExe
	if (!needCLI || target == "") && desktopPath != "" {
		target = desktopPath
	}
	if target != "" {
		dir := filepath.Dir(target)
		if dirWritable(dir) {
			return dir
		}
		if fb, ok := userFallbackPath(target); ok {
			fbDir := filepath.Dir(fb)
			if dirWritable(fbDir) {
				return fbDir
			}
		}
	}
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		fbDir := filepath.Join(home, ".local", "bin")
		_ = os.MkdirAll(fbDir, 0755)
		return fbDir
	}
	return "."
}

func installerCacheDir(override string) string {
	if override != "" {
		_ = os.MkdirAll(override, 0755)
		return override
	}
	if runtime.GOOS == "windows" {
		if la := strings.TrimSpace(os.Getenv("LOCALAPPDATA")); la != "" {
			d := filepath.Join(la, "SRV", "cache")
			if os.MkdirAll(d, 0755) == nil {
				return d
			}
		}
	}
	if xdg := strings.TrimSpace(os.Getenv("XDG_CACHE_HOME")); xdg != "" {
		d := filepath.Join(xdg, "srv")
		if os.MkdirAll(d, 0755) == nil {
			return d
		}
	}
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		d := filepath.Join(home, ".cache", "srv")
		if os.MkdirAll(d, 0755) == nil {
			return d
		}
	}
	return os.TempDir()
}

func fetchAssetSHA256(ctx context.Context, client *http.Client, base, asset string) (string, bool) {
	reqCtx, cancel := context.WithTimeout(ctx, 6*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(reqCtx, http.MethodGet, strings.TrimRight(base, "/")+"/"+asset+".sha256", nil)
	if err != nil {
		return "", false
	}
	res, err := client.Do(req)
	if err != nil {
		return "", false
	}
	body, readErr := io.ReadAll(io.LimitReader(res.Body, 16<<10))
	res.Body.Close()
	if readErr != nil || res.StatusCode != http.StatusOK {
		return "", false
	}
	return parseChecksum(string(body), asset)
}

func ensureNativeInstaller(
	ctx context.Context,
	client *http.Client,
	primaryBase string,
	bases []string,
	instAsset string,
	meta manifestAsset,
	cacheDirOverride string,
	out io.Writer,
) (string, error) {
	if override := strings.TrimSpace(os.Getenv("SRV_INSTALLER_BIN")); override != "" {
		if fi, err := os.Stat(override); err == nil && !fi.IsDir() {
			return override, nil
		}
	}
	if !isValidHex64(meta.SHA256) {
		return "", errors.New("missing valid checksum for native installer")
	}
	cacheDir := installerCacheDir(cacheDirOverride)
	cacheName := fmt.Sprintf("%s-%s", instAsset, meta.SHA256[:12])
	if strings.HasSuffix(instAsset, ".exe") {
		cacheName = fmt.Sprintf("%s-%s.exe", strings.TrimSuffix(instAsset, ".exe"), meta.SHA256[:12])
	}
	cached := filepath.Join(cacheDir, cacheName)
	if cur, err := fileSHA256(cached); err == nil && strings.EqualFold(cur, meta.SHA256) {
		_ = os.Chmod(cached, 0755)
		return cached, nil
	}

	ordered := orderDownloadBases(primaryBase, bases)
	tty := isTTYWriter(out)
	var lastErr error
	for i, base := range ordered {
		if i > 0 && out != nil && tty {
			fmt.Fprintf(out, "\r  ↻ Arcade  switching to %s…                              \n", hostLabel(base))
		}
		if err := downloadNativeInstallerFromBase(ctx, client, base, instAsset, meta, cacheDir, cached, out); err == nil {
			return cached, nil
		} else {
			lastErr = err
			if ctx.Err() != nil {
				return "", lastErr
			}
		}
	}
	if lastErr == nil {
		lastErr = errors.New("no release bases available for native installer")
	}
	return "", lastErr
}

func downloadNativeInstallerFromBase(
	ctx context.Context,
	client *http.Client,
	base, instAsset string,
	meta manifestAsset,
	cacheDir, cached string,
	out io.Writer,
) error {
	tmp, err := os.CreateTemp(cacheDir, ".srv-inst-*")
	if err != nil {
		return err
	}
	tmpPath := tmp.Name()
	cleanup := true
	defer func() {
		if cleanup {
			_ = os.Remove(tmpPath)
		}
	}()

	dlCtx, touch, cancel := withIdleTimeout(ctx, 45*time.Second, installerIdleTimeout)
	defer cancel()
	req, err := http.NewRequestWithContext(dlCtx, http.MethodGet, strings.TrimRight(base, "/")+"/"+instAsset, nil)
	if err != nil {
		tmp.Close()
		return err
	}
	res, err := client.Do(req)
	if err != nil {
		tmp.Close()
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		tmp.Close()
		return fmt.Errorf("%s/%s: HTTP %d", base, instAsset, res.StatusCode)
	}
	touch()
	totSize := meta.Size
	if res.ContentLength > 0 {
		totSize = res.ContentLength
	}
	pr := &progressReader{
		r:          io.LimitReader(res.Body, 32<<20),
		total:      totSize,
		label:      "Arcade",
		out:        out,
		tty:        isTTYWriter(out),
		start:      time.Now(),
		onProgress: touch,
	}
	h := sha256.New()
	if _, err := io.Copy(io.MultiWriter(tmp, h), pr); err != nil {
		tmp.Close()
		return err
	}
	pr.render(true)
	if err := tmp.Chmod(0755); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if !strings.EqualFold(hex.EncodeToString(h.Sum(nil)), meta.SHA256) {
		return errors.New("native installer checksum mismatch")
	}
	if err := replaceBinary(cached, tmpPath); err != nil {
		return err
	}
	cleanup = false
	return nil
}

func parseInstallerState(path string) map[string]string {
	res := map[string]string{}
	data, err := os.ReadFile(path)
	if err != nil {
		return res
	}
	for _, line := range strings.Split(string(data), "\n") {
		if k, v, ok := strings.Cut(line, "="); ok {
			res[strings.TrimSpace(k)] = strings.TrimSpace(v)
		}
	}
	return res
}

func tryRunNativeInstaller(
	ctx context.Context,
	client *http.Client,
	opts Options,
	m *hostManifest,
	bases []string,
	goos, goarch, cliAsset, desktopAsset string,
	needCLI, needDesktop bool,
	desktopPath string,
	out io.Writer,
) (handled, cliUpdated, desktopUpdated bool, err error) {
	instAsset, ok := InstallerAssetName(goos, goarch)
	if !ok {
		return false, false, false, nil
	}
	// Real srv-installer downloads via curl; skip cleanly if curl is absent on minimal images.
	if strings.TrimSpace(os.Getenv("SRV_INSTALLER_BIN")) == "" {
		if _, lookErr := exec.LookPath("curl"); lookErr != nil {
			return false, false, false, nil
		}
	}
	meta, hasMeta := m.Assets[instAsset]
	if !hasMeta || !isValidHex64(meta.SHA256) {
		if sum, ok := fetchAssetSHA256(ctx, client, m.Base, instAsset); ok {
			meta = manifestAsset{SHA256: sum}
			hasMeta = true
		}
	}
	if !hasMeta {
		return false, false, false, nil
	}

	instBin, err := ensureNativeInstaller(ctx, client, m.Base, bases, instAsset, meta, opts.CacheDir, out)
	if err != nil {
		return false, false, false, nil
	}

	installMode := "cli"
	if needCLI && needDesktop {
		installMode = "both"
	} else if needDesktop {
		installMode = "desktop"
	}

	binDir := resolveInstallBinDir(opts.CLIExe, desktopPath, needCLI)
	fallback := DefaultMirrorBase
	if strings.EqualFold(m.Base, DefaultMirrorBase) {
		fallback = DefaultGitHubBase
	}
	for _, b := range bases {
		b = strings.TrimRight(b, "/")
		if b != "" && b != m.Base {
			fallback = b
			break
		}
	}

	stateF, err := os.CreateTemp("", ".srv-update-state-*")
	if err != nil {
		return false, false, false, nil
	}
	statePath := stateF.Name()
	_ = stateF.Close()
	defer os.Remove(statePath)

	home, _ := os.UserHomeDir()
	deskAssetEnv := ""
	if needDesktop {
		deskAssetEnv = desktopAsset
	}
	explicitEnv := ""
	if strings.TrimSpace(os.Getenv("SRV_RELEASE_URL")) != "" {
		explicitEnv = "1"
	}

	cmd := exec.CommandContext(ctx, instBin)
	cmd.Stdin = os.Stdin
	cmd.Stdout = out
	cmd.Stderr = os.Stderr
	cmd.Env = append(os.Environ(),
		"SRV_PRIMARY="+m.Base,
		"SRV_FALLBACK="+fallback,
		"SRV_EXPLICIT="+explicitEnv,
		"SRV_INSTALL_MODE="+installMode,
		"SRV_BIN="+binDir,
		"SRV_CLI_ASSET="+cliAsset,
		"SRV_DESKTOP_ASSET="+deskAssetEnv,
		"SRV_OS="+goos,
		"SRV_ICON_PNG="+filepath.Join(home, ".local", "share", "icons", "hicolor", "512x512", "apps", "srv-desktop.png"),
		"SRV_ICON_SVG="+filepath.Join(home, ".local", "share", "icons", "hicolor", "scalable", "apps", "srv-desktop.svg"),
		"SRV_STATE_FILE="+statePath,
	)

	if runErr := cmd.Run(); runErr != nil {
		var exitErr *exec.ExitError
		if errors.As(runErr, &exitErr) {
			if exitErr.ExitCode() == 130 {
				return true, false, false, nil
			}
			return true, false, false, runErr
		}
		// Failed to start installer binary -> fall back to plain Go downloader.
		return false, false, false, nil
	}

	st := parseInstallerState(statePath)
	cliUpdated = st["cli_installed"] == "true"
	desktopUpdated = st["desktop_installed"] == "true"

	if desktopUpdated && m.Version != "" && goos != "windows" {
		_ = os.WriteFile(filepath.Join(binDir, ".srv-desktop-version"), []byte(m.Version+"\n"), 0644)
	}
	if cliUpdated && opts.CLIExe != "" && filepath.Dir(opts.CLIExe) != binDir && out != nil {
		fmt.Fprintf(out, "  ℹ %s доступен только для чтения; добавь %s в начало PATH\n", opts.CLIExe, binDir)
	}
	if st["launch_desktop"] == "true" && desktopUpdated {
		var pids []int
		for _, f := range strings.Fields(st["running_pids"]) {
			if p, perr := strconv.Atoi(f); perr == nil && p > 1 {
				pids = append(pids, p)
			}
		}
		deskBin := "srv-desktop"
		if goos == "windows" {
			deskBin = "srv-desktop.exe"
		}
		relaunchDesktopDetached(filepath.Join(binDir, deskBin), st["restart_old_desktop"] == "true", pids)
	}
	return true, cliUpdated, desktopUpdated, nil
}

// ApplyOptions executes a full CLI + Desktop update with parallel mirror racing and SHA-256 verification.
// On interactive Linux TTYs, launches the Pure-Rust srv-installer Arcade UI whenever an update is needed.
func ApplyOptions(ctx context.Context, opts Options, out io.Writer) (cliUpdated, desktopUpdated bool, version string, err error) {
	goos := opts.GOOS
	if goos == "" {
		goos = runtime.GOOS
	}
	goarch := opts.GOARCH
	if goarch == "" {
		goarch = runtime.GOARCH
	}
	cliAsset, hasCLI := AssetName(goos, goarch)
	if opts.IncludeCLI && !hasCLI {
		return false, false, "", fmt.Errorf("unsupported platform %s/%s", goos, goarch)
	}
	desktopAsset, hasDesktop := DesktopAssetName(goos, goarch)

	desktopPath := opts.DesktopExe
	if desktopPath == "" {
		desktopPath = FindInstalledDesktop(opts.CLIExe, goos)
	}
	wantDesktop := hasDesktop && (opts.IncludeDesktop || (opts.AutoDesktop && desktopPath != ""))
	if wantDesktop && desktopPath == "" {
		desktopPath = DefaultDesktopInstallPath(opts.CLIExe, goos)
	}

	client := opts.Client
	if client == nil {
		client = &http.Client{Timeout: 0}
	}
	bases := opts.Bases
	if len(bases) == 0 {
		bases = ReleaseBases()
	}

	manifestDesktop := ""
	if wantDesktop {
		manifestDesktop = desktopAsset
	}
	m, err := raceManifests(ctx, client, bases, cliAsset, manifestDesktop)
	if err != nil {
		return false, false, "", err
	}
	version = m.Version
	verTag := "latest"
	if version != "" {
		verTag = "v" + version
	}
	if out != nil {
		fmt.Fprintf(out, "◈ SRV %s · %s (%dms)\n", verTag, m.Label, m.Latency.Milliseconds())
	}

	if opts.CheckOnly {
		if out != nil {
			if opts.IncludeCLI {
				if meta, ok := m.Assets[cliAsset]; ok {
					if matched, ok := matchesInstalledSHA(opts.CLIExe, meta.SHA256); ok {
						fmt.Fprintf(out, "  ✓ CLI      %s (актуально)\n", matched)
					} else {
						fmt.Fprintf(out, "  ↑ CLI      доступно обновление %s (%.1f MB)\n", verTag, float64(meta.Size)/(1024*1024))
					}
				}
			}
			if wantDesktop {
				if meta, ok := m.Assets[desktopAsset]; ok {
					if matched, ok := matchesInstalledSHA(desktopPath, meta.SHA256); ok {
						fmt.Fprintf(out, "  ✓ Desktop  %s (актуально)\n", matched)
					} else {
						fmt.Fprintf(out, "  ↑ Desktop  доступно обновление %s (%.1f MB)\n", verTag, float64(meta.Size)/(1024*1024))
					}
				}
			}
		}
		return false, false, version, nil
	}

	// Pre-check installed SHA-256 hashes so we only launch the Arcade installer when an install is actually needed.
	var needCLI, needDesktop bool
	var cliMatchedPath, deskMatchedPath string
	if opts.IncludeCLI {
		meta, ok := m.Assets[cliAsset]
		if !ok {
			return false, false, version, fmt.Errorf("release missing %s", cliAsset)
		}
		if matched, ok := matchesInstalledSHA(opts.CLIExe, meta.SHA256); ok {
			cliMatchedPath = matched
		} else {
			needCLI = true
		}
	}
	if wantDesktop {
		meta, ok := m.Assets[desktopAsset]
		if !ok {
			if opts.IncludeDesktop {
				return false, false, version, fmt.Errorf("release missing %s", desktopAsset)
			}
		} else if matched, ok := matchesInstalledSHA(desktopPath, meta.SHA256); ok {
			deskMatchedPath = matched
		} else {
			needDesktop = true
		}
	}

	if !needCLI && !needDesktop {
		if out != nil {
			if opts.IncludeCLI {
				fmt.Fprintf(out, "  ✓ CLI      уже актуален (%s)\n", cliMatchedPath)
			}
			if wantDesktop && deskMatchedPath != "" {
				fmt.Fprintf(out, "  ✓ Desktop  уже актуален (%s)\n", deskMatchedPath)
			}
			fmt.Fprintf(out, "◆ SRV %s — всё уже актуально.\n", verTag)
		}
		return false, false, version, nil
	}

	useNative := !opts.Plain && os.Getenv("SRV_PLAIN") != "1" && (opts.ForceNative || isInteractiveTTY(out))
	if useNative {
		handled, cu, du, nerr := tryRunNativeInstaller(
			ctx, client, opts, m, bases, goos, goarch, cliAsset, desktopAsset,
			needCLI, needDesktop, desktopPath, out,
		)
		if handled {
			return cu, du, version, nerr
		}
	}

	if opts.IncludeCLI {
		meta := m.Assets[cliAsset]
		upd, path, uerr := downloadAndReplaceWithFallback(ctx, client, m.Base, bases, cliAsset, meta.SHA256, meta.Size, opts.CLIExe, "CLI", out)
		if uerr != nil {
			return false, false, version, uerr
		}
		cliUpdated = upd
		if out != nil {
			if upd {
				fmt.Fprintf(out, "  ✓ CLI      обновлён -> %s (SHA-256 OK)\n", path)
				if path != opts.CLIExe {
					fmt.Fprintf(out, "  ℹ %s доступен только для чтения; добавь %s в начало PATH\n", opts.CLIExe, filepath.Dir(path))
				}
			} else {
				fmt.Fprintf(out, "  ✓ CLI      уже актуален (%s)\n", path)
			}
		}
	}

	if wantDesktop {
		if meta, ok := m.Assets[desktopAsset]; ok {
			upd, path, uerr := downloadAndReplaceWithFallback(ctx, client, m.Base, bases, desktopAsset, meta.SHA256, meta.Size, desktopPath, "Desktop", out)
			if uerr != nil {
				return cliUpdated, false, version, uerr
			}
			desktopUpdated = upd
			if upd && version != "" && goos != "windows" {
				_ = os.WriteFile(filepath.Join(filepath.Dir(path), ".srv-desktop-version"), []byte(version+"\n"), 0644)
			}
			if out != nil {
				if upd {
					fmt.Fprintf(out, "  ✓ Desktop  обновлён -> %s (SHA-256 OK)\n", path)
				} else {
					fmt.Fprintf(out, "  ✓ Desktop  уже актуален (%s)\n", path)
				}
			}
		}
	}

	if out != nil {
		if cliUpdated || desktopUpdated {
			if desktopUpdated {
				fmt.Fprintf(out, "◆ SRV %s обновлён! Если SRV Desktop открыт — перезапусти его.\n", verTag)
			} else {
				fmt.Fprintf(out, "◆ SRV %s обновлён!\n", verTag)
			}
		} else {
			fmt.Fprintf(out, "◆ SRV %s — всё уже актуально.\n", verTag)
		}
	}
	return cliUpdated, desktopUpdated, version, nil
}

// RunCLI executes `srv update [--cli|--desktop|--desktop-only|--check|--plain]` across Linux, macOS, and Windows.
func RunCLI(args []string, out io.Writer) error {
	opts := Options{
		IncludeCLI:  true,
		AutoDesktop: true,
	}
	for _, a := range args {
		switch a {
		case "--cli", "--cli-only", "--no-desktop":
			opts.IncludeCLI = true
			opts.IncludeDesktop = false
			opts.AutoDesktop = false
		case "--desktop", "--all":
			opts.IncludeCLI = true
			opts.IncludeDesktop = true
			opts.AutoDesktop = true
		case "--desktop-only":
			opts.IncludeCLI = false
			opts.IncludeDesktop = true
			opts.AutoDesktop = true
		case "--check":
			opts.CheckOnly = true
		case "--plain":
			opts.Plain = true
		case "-h", "--help":
			fmt.Fprintln(out, "usage: srv update [--all|--desktop|--desktop-only|--cli|--check|--plain]")
			fmt.Fprintln(out, "  Updates srv CLI (and srv-desktop automatically if installed) with SHA-256 verification and interactive Arcade UI on Linux & Windows TTY.")
			return nil
		default:
			return fmt.Errorf("unknown flag %q (usage: srv update [--all|--desktop|--desktop-only|--cli|--check|--plain])", a)
		}
	}

	exe, err := os.Executable()
	if err != nil {
		return err
	}
	if resolved, err := filepath.EvalSymlinks(exe); err == nil {
		exe = resolved
	}
	opts.CLIExe = exe
	_, _, _, err = ApplyOptions(context.Background(), opts, out)
	return err
}

// RunManual executes `srv update` with default options.
func RunManual(out io.Writer) error {
	return RunCLI(nil, out)
}
