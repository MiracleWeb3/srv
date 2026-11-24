package updater

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

const (
	// Primary release feed: GitHub Releases "latest" (auto-published on push to main).
	// Fallback release feed: direct VPS mirror.
	DefaultGitHubBase = "https://github.com/MiracleWeb3/srv/releases/latest/download"
	DefaultMirrorBase = "https://get.95.133.236.222.sslip.io"
)

// AssetName returns the release binary filename for the given OS and architecture.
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

// ReleaseBases returns the ordered list of release base URLs to check.
func ReleaseBases() []string {
	if custom := strings.TrimSpace(os.Getenv("SRV_RELEASE_URL")); custom != "" {
		return []string{strings.TrimRight(custom, "/")}
	}
	return []string{DefaultGitHubBase, DefaultMirrorBase}
}

// ShouldAutoUpdate reports whether interactive self-update should run for this CLI mode.
func ShouldAutoUpdate(mode string) bool {
	if os.Getenv("SRV_NO_AUTOUPDATE") == "1" || os.Getenv("SRV_UPDATED") == "1" {
		return false
	}
	switch mode {
	case "", "start", "access", "join", "wizard", "run":
		return true
	default:
		return false
	}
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
		if name == asset && len(fields[0]) == 64 {
			sum := strings.ToLower(fields[0])
			valid := true
			for _, r := range sum {
				if !((r >= '0' && r <= '9') || (r >= 'a' && r <= 'f')) {
					valid = false
					break
				}
			}
			if valid {
				return sum, true
			}
		}
	}
	return "", false
}

// CheckAndApply checks configured release feeds for a newer binary matching the
// current OS/arch, verifies SHA-256, and atomically replaces exePath.
// Returns (true, nil) if the binary was replaced, (false, nil) if already up to date.
func CheckAndApply(ctx context.Context, client *http.Client, bases []string, exePath, goos, goarch string, out io.Writer) (bool, error) {
	asset, ok := AssetName(goos, goarch)
	if !ok {
		return false, nil
	}
	currentSum, err := fileSHA256(exePath)
	if err != nil {
		return false, err
	}
	if client == nil {
		client = &http.Client{Timeout: 20 * time.Second}
	}

	var matchedBase, expectedSum string
	var lastErr error
	for _, base := range bases {
		base = strings.TrimRight(base, "/")
		checkCtx, cancel := context.WithTimeout(ctx, 2*time.Second)
		req, err := http.NewRequestWithContext(checkCtx, http.MethodGet, base+"/SHA256SUMS", nil)
		if err != nil {
			cancel()
			lastErr = err
			continue
		}
		res, err := client.Do(req)
		if err != nil {
			cancel()
			lastErr = err
			continue
		}
		body, readErr := io.ReadAll(io.LimitReader(res.Body, 64<<10))
		res.Body.Close()
		cancel()
		if readErr != nil || res.StatusCode != http.StatusOK {
			lastErr = fmt.Errorf("%s/SHA256SUMS: HTTP %d", base, res.StatusCode)
			continue
		}
		if sum, found := parseChecksum(string(body), asset); found {
			matchedBase, expectedSum = base, sum
			break
		}
	}
	if expectedSum == "" {
		return false, lastErr
	}
	if strings.EqualFold(currentSum, expectedSum) {
		return false, nil
	}

	if out != nil {
		fmt.Fprintf(out, "◆ Обновляю srv (%s)…\n", asset)
	}
	dlCtx, cancel := context.WithTimeout(ctx, 45*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(dlCtx, http.MethodGet, matchedBase+"/"+asset, nil)
	if err != nil {
		return false, err
	}
	res, err := client.Do(req)
	if err != nil {
		return false, err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return false, fmt.Errorf("%s/%s: HTTP %d", matchedBase, asset, res.StatusCode)
	}

	dir := filepath.Dir(exePath)
	tmp, err := os.CreateTemp(dir, ".srv-update-*")
	if err != nil {
		return false, err
	}
	tmpPath := tmp.Name()
	cleanup := true
	defer func() {
		if cleanup {
			_ = os.Remove(tmpPath)
		}
	}()

	h := sha256.New()
	if _, err := io.Copy(io.MultiWriter(tmp, h), io.LimitReader(res.Body, 128<<20)); err != nil {
		tmp.Close()
		return false, err
	}
	if err := tmp.Chmod(0755); err != nil {
		tmp.Close()
		return false, err
	}
	if err := tmp.Close(); err != nil {
		return false, err
	}
	actualSum := hex.EncodeToString(h.Sum(nil))
	if actualSum != expectedSum {
		return false, errors.New("контрольная сумма обновления не совпала")
	}

	if err := replaceBinary(exePath, tmpPath); err != nil {
		return false, err
	}
	cleanup = false
	return true, nil
}

// MaybeSelfUpdate runs a fast non-blocking auto-update check at startup.
// If updated, it re-executes the new binary with SRV_UPDATED=1 and does not return.
func MaybeSelfUpdate(args []string) {
	mode := ""
	if len(args) > 0 {
		mode = args[0]
	}
	if !ShouldAutoUpdate(mode) {
		return
	}
	exe, err := os.Executable()
	if err != nil {
		return
	}
	if resolved, err := filepath.EvalSymlinks(exe); err == nil {
		exe = resolved
	}
	updated, err := CheckAndApply(context.Background(), nil, ReleaseBases(), exe, runtime.GOOS, runtime.GOARCH, os.Stderr)
	if err != nil || !updated {
		return
	}
	_ = reexecSelf(exe, os.Args)
}

// RunManual executes `srv update`, printing status and returning any error.
func RunManual(out io.Writer) error {
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	if resolved, err := filepath.EvalSymlinks(exe); err == nil {
		exe = resolved
	}
	updated, err := CheckAndApply(context.Background(), nil, ReleaseBases(), exe, runtime.GOOS, runtime.GOARCH, out)
	if err != nil {
		return err
	}
	if updated {
		fmt.Fprintln(out, "◆ srv обновлён.")
	} else {
		fmt.Fprintln(out, "◆ srv уже актуален.")
	}
	return nil
}
