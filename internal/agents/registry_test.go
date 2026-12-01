package agents

import (
	"os"
	"path/filepath"
	"testing"
)

func TestBinaryInstalledChecksPathAndHomeLocalBin(t *testing.T) {
	home := t.TempDir()
	binDir := filepath.Join(home, ".local", "bin")
	if err := os.MkdirAll(binDir, 0o755); err != nil {
		t.Fatal(err)
	}
	tool := filepath.Join(binDir, "srv-fake-agent-bin")
	if err := os.WriteFile(tool, []byte("#!/bin/sh\nexit 0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	nonExec := filepath.Join(binDir, "srv-non-exec")
	if err := os.WriteFile(nonExec, []byte("hello"), 0o644); err != nil {
		t.Fatal(err)
	}

	t.Setenv("HOME", home)
	t.Setenv("PATH", "/nonexistent")

	if !BinaryInstalled("srv-fake-agent-bin") {
		t.Fatal("expected ~/.local/bin executable to be detected as installed")
	}
	if BinaryInstalled("srv-non-exec") {
		t.Fatal("expected non-executable file not to be detected as installed")
	}
	if BinaryInstalled("srv-definitely-missing-agent-xyz") {
		t.Fatal("expected missing binary to return false")
	}
}
