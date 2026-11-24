package updater

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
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

func TestShouldAutoUpdateGatesServerModes(t *testing.T) {
	t.Setenv("SRV_NO_AUTOUPDATE", "")
	t.Setenv("SRV_UPDATED", "")
	if !ShouldAutoUpdate("") || !ShouldAutoUpdate("start") || !ShouldAutoUpdate("access") || !ShouldAutoUpdate("join") {
		t.Fatal("interactive client modes should allow auto-update")
	}
	if ShouldAutoUpdate("web") || ShouldAutoUpdate("session") || ShouldAutoUpdate("doctor") || ShouldAutoUpdate("--help") {
		t.Fatal("server/utility modes must never auto-update")
	}
	t.Setenv("SRV_UPDATED", "1")
	if ShouldAutoUpdate("start") {
		t.Fatal("SRV_UPDATED=1 must prevent re-exec loop")
	}
}
