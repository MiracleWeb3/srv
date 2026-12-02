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
}
