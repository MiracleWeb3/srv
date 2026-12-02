package updater

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
)

func TestCheckAndApplyUpdatesAndVerifiesSHA256(t *testing.T) {
	dir := t.TempDir()
	exe := filepath.Join(dir, "srv")
	if err := os.WriteFile(exe, []byte("old-binary"), 0755); err != nil {
		t.Fatal(err)
	}
	newBin := []byte("new-binary-v2")
	sum := sha256.Sum256(newBin)
	hexSum := hex.EncodeToString(sum[:])

	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/SHA256SUMS":
			fmt.Fprintf(w, "%s  srv-linux-amd64\n", hexSum)
		case "/srv-linux-amd64":
			w.Write(newBin)
		default:
			http.NotFound(w, r)
		}
	}))
	defer ts.Close()

	var log bytes.Buffer
	updated, err := CheckAndApply(context.Background(), ts.Client(), []string{ts.URL}, exe, "linux", "amd64", &log)
	if err != nil || !updated {
		t.Fatalf("CheckAndApply = (%v, %v), want (true, nil)", updated, err)
	}
	got, err := os.ReadFile(exe)
	if err != nil || string(got) != string(newBin) {
		t.Fatalf("binary = %q, want %q", got, newBin)
	}

	// Second run must be a no-op (already up to date).
	updated, err = CheckAndApply(context.Background(), ts.Client(), []string{ts.URL}, exe, "linux", "amd64", &log)
	if err != nil || updated {
		t.Fatalf("second CheckAndApply = (%v, %v), want (false, nil)", updated, err)
	}
}

func TestCheckAndApplyRejectsChecksumMismatchAndFallsBack(t *testing.T) {
	dir := t.TempDir()
	exe := filepath.Join(dir, "srv")
	if err := os.WriteFile(exe, []byte("old-binary"), 0755); err != nil {
		t.Fatal(err)
	}
	bad := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.NotFound(w, r)
	}))
	defer bad.Close()

	tampered := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/SHA256SUMS":
			fmt.Fprintf(w, "%s  srv-linux-amd64\n", "0000000000000000000000000000000000000000000000000000000000000000")
		case "/srv-linux-amd64":
			w.Write([]byte("corrupted"))
		}
	}))
	defer tampered.Close()

	updated, err := CheckAndApply(context.Background(), tampered.Client(), []string{bad.URL, tampered.URL}, exe, "linux", "amd64", nil)
	if err == nil || updated {
		t.Fatalf("expected checksum mismatch error, got (%v, %v)", updated, err)
	}
	got, _ := os.ReadFile(exe)
	if string(got) != "old-binary" {
		t.Fatalf("original binary was mutated: %q", got)
	}
}

func sha256Hex(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
}

func makeMockReleaseServer(t *testing.T, ver string, delay time.Duration, files map[string][]byte) *httptest.Server {
	t.Helper()
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if delay > 0 {
			time.Sleep(delay)
		}
		if r.URL.Path == "/latest.json" {
			assets := map[string]manifestAsset{}
			for name, data := range files {
				assets[name] = manifestAsset{SHA256: sha256Hex(data), Size: int64(len(data))}
			}
			_ = json.NewEncoder(w).Encode(latestJSON{Version: ver, Assets: assets})
			return
		}
		name := strings.TrimPrefix(r.URL.Path, "/")
		if data, ok := files[name]; ok {
			_, _ = w.Write(data)
			return
		}
		http.NotFound(w, r)
	}))
}

func TestApplyOptionsRacesSemverUpdatesCLIAndDesktop(t *testing.T) {
	dir := t.TempDir()
	cliExe := filepath.Join(dir, "srv")
	deskExe := filepath.Join(dir, "srv-desktop")
	if err := os.WriteFile(cliExe, []byte("old-cli"), 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(deskExe, []byte("old-desktop"), 0755); err != nil {
		t.Fatal(err)
	}

	oldSrv := makeMockReleaseServer(t, "0.8.11", 0, map[string][]byte{
		"srv-linux-amd64":         []byte("cli-0.8.11"),
		"srv-desktop-linux-amd64": []byte("desk-0.8.11"),
	})
	defer oldSrv.Close()

	newSrv := makeMockReleaseServer(t, "0.8.12", 40*time.Millisecond, map[string][]byte{
		"srv-linux-amd64":         []byte("cli-0.8.12"),
		"srv-desktop-linux-amd64": []byte("desk-0.8.12"),
	})
	defer newSrv.Close()

	// --check must report updates without mutating files.
	var out bytes.Buffer
	opts := Options{
		IncludeCLI:  true,
		AutoDesktop: true,
		CheckOnly:   true,
		GOOS:        "linux",
		GOARCH:      "amd64",
		CLIExe:      cliExe,
		DesktopExe:  deskExe,
		Bases:       []string{oldSrv.URL, newSrv.URL},
		Client:      newSrv.Client(),
	}
	cu, du, ver, err := ApplyOptions(context.Background(), opts, &out)
	if err != nil || cu || du || ver != "0.8.12" {
		t.Fatalf("CheckOnly = (%v, %v, %q, %v), want (false, false, 0.8.12, nil)", cu, du, ver, err)
	}
	if got, _ := os.ReadFile(cliExe); string(got) != "old-cli" {
		t.Fatalf("CheckOnly mutated cli: %q", got)
	}

	// Real update must pick 0.8.12 and update both binaries + .srv-desktop-version.
	opts.CheckOnly = false
	out.Reset()
	cu, du, ver, err = ApplyOptions(context.Background(), opts, &out)
	if err != nil || !cu || !du || ver != "0.8.12" {
		t.Fatalf("ApplyOptions = (%v, %v, %q, %v), want (true, true, 0.8.12, nil)", cu, du, ver, err)
	}
	if got, _ := os.ReadFile(cliExe); string(got) != "cli-0.8.12" {
		t.Fatalf("cli = %q, want cli-0.8.12", got)
	}
	if got, _ := os.ReadFile(deskExe); string(got) != "desk-0.8.12" {
		t.Fatalf("desktop = %q, want desk-0.8.12", got)
	}
	if got, _ := os.ReadFile(filepath.Join(dir, ".srv-desktop-version")); strings.TrimSpace(string(got)) != "0.8.12" {
		t.Fatalf("version stamp = %q, want 0.8.12", got)
	}

	// Re-running must be a no-op.
	cu, du, ver, err = ApplyOptions(context.Background(), opts, &out)
	if err != nil || cu || du || ver != "0.8.12" {
		t.Fatalf("second ApplyOptions = (%v, %v, %q, %v), want (false, false, 0.8.12, nil)", cu, du, ver, err)
	}
}

func TestApplyOptionsCLIOnlySkipsDesktop(t *testing.T) {
	dir := t.TempDir()
	cliExe := filepath.Join(dir, "srv")
	deskExe := filepath.Join(dir, "srv-desktop")
	_ = os.WriteFile(cliExe, []byte("old-cli"), 0755)
	_ = os.WriteFile(deskExe, []byte("old-desktop"), 0755)

	srv := makeMockReleaseServer(t, "0.8.12", 0, map[string][]byte{
		"srv-linux-amd64":         []byte("cli-new"),
		"srv-desktop-linux-amd64": []byte("desk-new"),
	})
	defer srv.Close()

	cu, du, _, err := ApplyOptions(context.Background(), Options{
		IncludeCLI:     true,
		IncludeDesktop: false,
		AutoDesktop:    false,
		GOOS:           "linux",
		GOARCH:         "amd64",
		CLIExe:         cliExe,
		DesktopExe:     deskExe,
		Bases:          []string{srv.URL},
		Client:         srv.Client(),
	}, &bytes.Buffer{})
	if err != nil || !cu || du {
		t.Fatalf("CLI-only = (%v, %v, %v), want (true, false, nil)", cu, du, err)
	}
	if got, _ := os.ReadFile(deskExe); string(got) != "old-desktop" {
		t.Fatalf("CLI-only touched desktop: %q", got)
	}
}

func TestDesktopAssetNamePlatforms(t *testing.T) {
	cases := []struct {
		goos, goarch, want string
		ok                 bool
	}{
		{"linux", "amd64", "srv-desktop-linux-amd64", true},
		{"windows", "amd64", "srv-desktop-windows-amd64.exe", true},
		{"darwin", "arm64", "srv-desktop-darwin-arm64", true},
		{"linux", "arm64", "", false},
	}
	for _, tc := range cases {
		got, ok := DesktopAssetName(tc.goos, tc.goarch)
		if got != tc.want || ok != tc.ok {
			t.Fatalf("DesktopAssetName(%s,%s) = (%q,%v), want (%q,%v)", tc.goos, tc.goarch, got, ok, tc.want, tc.ok)
		}
	}
	if got, ok := InstallerAssetName("windows", "amd64"); !ok || got != "srv-installer-windows-amd64.exe" {
		t.Fatalf("InstallerAssetName(windows,amd64) = (%q,%v)", got, ok)
	}
	if got, ok := InstallerAssetName("linux", "amd64"); !ok || got != "srv-installer-linux-amd64" {
		t.Fatalf("InstallerAssetName(linux,amd64) = (%q,%v)", got, ok)
	}
}

func TestApplyOptionsNativeInstallerOnlyWhenUpdateNeeded(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("unix shell mock")
	}
	dir := t.TempDir()
	cacheDir := t.TempDir()
	cliExe := filepath.Join(dir, "srv")
	deskExe := filepath.Join(dir, "srv-desktop")
	invLog := filepath.Join(dir, "invocations.log")
	_ = os.WriteFile(cliExe, []byte("old-cli"), 0755)
	_ = os.WriteFile(deskExe, []byte("old-desk"), 0755)

	newCLI := []byte("new-cli-0.8.14")
	newDesk := []byte("new-desk-0.8.14")

	// Fake srv-installer script that records its env, writes updated binaries, and writes SRV_STATE_FILE.
	fakeInstaller := []byte(fmt.Sprintf(`#!/bin/sh
set -eu
printf 'mode=%%s bin=%%s desk=%%s\n' "$SRV_INSTALL_MODE" "$SRV_BIN" "$SRV_DESKTOP_ASSET" >> %q
if [ "$SRV_INSTALL_MODE" = "both" ] || [ "$SRV_INSTALL_MODE" = "cli" ]; then
    printf '%%s' %q > "$SRV_BIN/srv"
    chmod 755 "$SRV_BIN/srv"
    cli_ok=true
else
    cli_ok=false
fi
if [ "$SRV_INSTALL_MODE" = "both" ] || [ "$SRV_INSTALL_MODE" = "desktop" ]; then
    printf '%%s' %q > "$SRV_BIN/srv-desktop"
    chmod 755 "$SRV_BIN/srv-desktop"
    desk_ok=true
else
    desk_ok=false
fi
cat > "$SRV_STATE_FILE" <<EOF
release=$SRV_PRIMARY
cli_installed=$cli_ok
desktop_installed=$desk_ok
launch_desktop=false
restart_old_desktop=false
receipt_shown=true
EOF
`, invLog, string(newCLI), string(newDesk)))

	srv := makeMockReleaseServer(t, "0.8.14", 0, map[string][]byte{
		"srv-linux-amd64":           newCLI,
		"srv-desktop-linux-amd64":   newDesk,
		"srv-installer-linux-amd64": fakeInstaller,
	})
	defer srv.Close()

	baseOpts := Options{
		IncludeCLI:  true,
		AutoDesktop: true,
		GOOS:        "linux",
		GOARCH:      "amd64",
		CLIExe:      cliExe,
		DesktopExe:  deskExe,
		CacheDir:    cacheDir,
		ForceNative: true,
		Bases:       []string{srv.URL},
		Client:      srv.Client(),
	}

	// 1) Both outdated -> launches native installer with mode=both.
	var out bytes.Buffer
	cu, du, ver, err := ApplyOptions(context.Background(), baseOpts, &out)
	if err != nil || !cu || !du || ver != "0.8.14" {
		t.Fatalf("first update = (%v,%v,%q,%v), want (true,true,0.8.14,nil)", cu, du, ver, err)
	}
	if got, _ := os.ReadFile(filepath.Join(dir, ".srv-desktop-version")); strings.TrimSpace(string(got)) != "0.8.14" {
		t.Fatalf("version stamp = %q, want 0.8.14", got)
	}
	cachedPath := filepath.Join(cacheDir, "srv-installer-linux-amd64-"+sha256Hex(fakeInstaller)[:12])
	if _, err := os.Stat(cachedPath); err != nil {
		t.Fatalf("expected cached installer at %s: %v", cachedPath, err)
	}

	// 2) Already up to date -> MUST NOT invoke native installer!
	out.Reset()
	cu, du, ver, err = ApplyOptions(context.Background(), baseOpts, &out)
	if err != nil || cu || du || ver != "0.8.14" {
		t.Fatalf("up-to-date = (%v,%v,%q,%v), want (false,false,0.8.14,nil)", cu, du, ver, err)
	}
	logLines := strings.Split(strings.TrimSpace(string(mustReadFile(t, invLog))), "\n")
	if len(logLines) != 1 || !strings.Contains(logLines[0], "mode=both") {
		t.Fatalf("expected exactly 1 invocation (mode=both), got: %v", logLines)
	}

	// 3) Only Desktop outdated -> launches native installer with mode=desktop.
	_ = os.WriteFile(deskExe, []byte("older-desk"), 0755)
	cu, du, _, err = ApplyOptions(context.Background(), baseOpts, &out)
	if err != nil || cu || !du {
		t.Fatalf("desktop-only update = (%v,%v,%v), want (false,true,nil)", cu, du, err)
	}
	logLines = strings.Split(strings.TrimSpace(string(mustReadFile(t, invLog))), "\n")
	if len(logLines) != 2 || !strings.Contains(logLines[1], "mode=desktop") {
		t.Fatalf("expected second invocation mode=desktop, got: %v", logLines)
	}

	// 4) Plain mode skips native installer even when update is needed.
	_ = os.WriteFile(cliExe, []byte("older-cli"), 0755)
	plainOpts := baseOpts
	plainOpts.Plain = true
	cu, du, _, err = ApplyOptions(context.Background(), plainOpts, &out)
	if err != nil || !cu || du {
		t.Fatalf("plain update = (%v,%v,%v), want (true,false,nil)", cu, du, err)
	}
	logLines = strings.Split(strings.TrimSpace(string(mustReadFile(t, invLog))), "\n")
	if len(logLines) != 2 {
		t.Fatalf("plain mode should not invoke native installer, got: %v", logLines)
	}
}

func TestApplyOptionsNativeInstallerCancelAndTamperFallback(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("unix shell mock")
	}
	dir := t.TempDir()
	cacheDir := t.TempDir()
	cliExe := filepath.Join(dir, "srv")
	_ = os.WriteFile(cliExe, []byte("old-cli"), 0755)
	newCLI := []byte("new-cli-v2")

	// Cancel exit code 130 must NOT fall back to plain download.
	cancelScript := []byte("#!/bin/sh\nexit 130\n")
	cancelSrv := makeMockReleaseServer(t, "0.8.14", 0, map[string][]byte{
		"srv-linux-amd64":           newCLI,
		"srv-installer-linux-amd64": cancelScript,
	})
	defer cancelSrv.Close()

	cu, du, _, err := ApplyOptions(context.Background(), Options{
		IncludeCLI:  true,
		GOOS:        "linux",
		GOARCH:      "amd64",
		CLIExe:      cliExe,
		CacheDir:    cacheDir,
		ForceNative: true,
		Bases:       []string{cancelSrv.URL},
		Client:      cancelSrv.Client(),
	}, &bytes.Buffer{})
	if err != nil || cu || du {
		t.Fatalf("cancelled native update = (%v,%v,%v), want (false,false,nil)", cu, du, err)
	}
	if got := string(mustReadFile(t, cliExe)); got != "old-cli" {
		t.Fatalf("cancelled update mutated cli: %q", got)
	}

	// Tampered installer binary must be rejected and fall back cleanly to plain Go download.
	tamperSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/latest.json":
			_ = json.NewEncoder(w).Encode(latestJSON{
				Version: "0.8.14",
				Assets: map[string]manifestAsset{
					"srv-linux-amd64":           {SHA256: sha256Hex(newCLI), Size: int64(len(newCLI))},
					"srv-installer-linux-amd64": {SHA256: strings.Repeat("a", 64), Size: 10},
				},
			})
		case "/srv-linux-amd64":
			_, _ = w.Write(newCLI)
		case "/srv-installer-linux-amd64":
			_, _ = w.Write([]byte("corrupted!"))
		default:
			http.NotFound(w, r)
		}
	}))
	defer tamperSrv.Close()

	cu, _, _, err = ApplyOptions(context.Background(), Options{
		IncludeCLI:  true,
		GOOS:        "linux",
		GOARCH:      "amd64",
		CLIExe:      cliExe,
		CacheDir:    t.TempDir(),
		ForceNative: true,
		Bases:       []string{tamperSrv.URL},
		Client:      tamperSrv.Client(),
	}, &bytes.Buffer{})
	if err != nil || !cu {
		t.Fatalf("tampered installer fallback = (%v,%v), want (true,nil)", cu, err)
	}
	if got := string(mustReadFile(t, cliExe)); got != string(newCLI) {
		t.Fatalf("fallback cli = %q, want %q", got, newCLI)
	}
}

func TestEnsureNativeInstallerFailsOverOnStalledMirror(t *testing.T) {
	prevIdle := installerIdleTimeout
	installerIdleTimeout = 150 * time.Millisecond
	t.Cleanup(func() { installerIdleTimeout = prevIdle })

	payload := []byte("#!/bin/sh\necho ok\n")
	meta := manifestAsset{SHA256: sha256Hex(payload), Size: int64(len(payload))}

	// Primary mirror sends a partial chunk then stalls indefinitely (0.0 MB/s).
	stalledSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Length", fmt.Sprintf("%d", len(payload)))
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(payload[:4])
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
		<-r.Context().Done()
	}))
	defer stalledSrv.Close()

	healthySrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write(payload)
	}))
	defer healthySrv.Close()

	gotPath, err := ensureNativeInstaller(
		context.Background(),
		&http.Client{},
		stalledSrv.URL,
		[]string{stalledSrv.URL, healthySrv.URL},
		"srv-installer-linux-amd64",
		meta,
		t.TempDir(),
		&bytes.Buffer{},
	)
	if err != nil {
		t.Fatalf("ensureNativeInstaller failed to fail over: %v", err)
	}
	if got := string(mustReadFile(t, gotPath)); got != string(payload) {
		t.Fatalf("downloaded payload = %q, want %q", got, payload)
	}
}

func mustReadFile(t *testing.T, p string) []byte {
	t.Helper()
	b, err := os.ReadFile(p)
	if err != nil {
		t.Fatal(err)
	}
	return b
}
