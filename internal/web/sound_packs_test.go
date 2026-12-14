//go:build !windows

package web

import (
	"os"
	"path/filepath"
	"testing"
)

func TestSoundPackPathSafetyAndLocalFolderDiscovery(t *testing.T) {
	if !isSafeSoundPackID("peon_ru") || !isSafeSoundPackID("gta-san-andreas") {
		t.Fatal("expected valid pack ids to pass")
	}
	for _, bad := range []string{"", "../etc", ".hidden", "a/b", "foo\\bar", "bad space"} {
		if isSafeSoundPackID(bad) {
			t.Fatalf("expected unsafe pack id %q to be rejected", bad)
		}
	}

	tmp := t.TempDir()
	packDir := filepath.Join(tmp, "custom_memes")
	if err := os.MkdirAll(filepath.Join(packDir, "sounds"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(packDir, "sounds", "job_done.wav"), []byte("RIFF0000WAVE"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(packDir, "sounds", "what_need.mp3"), []byte("ID3"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(packDir, "sounds", "you_died.ogg"), []byte("OggS"), 0o644); err != nil {
		t.Fatal(err)
	}

	if _, _, err := resolveSafePackClipPath(packDir, "../secret.wav"); err == nil {
		t.Fatal("path traversal must fail")
	}
	if _, _, err := resolveSafePackClipPath(packDir, "sounds/evil.sh"); err == nil {
		t.Fatal("non-audio extension must fail")
	}
	full, ctype, err := resolveSafePackClipPath(packDir, "sounds/job_done.wav")
	if err != nil || ctype != "audio/wav" || filepath.Base(full) != "job_done.wav" {
		t.Fatalf("unexpected resolved clip: full=%q ctype=%q err=%v", full, ctype, err)
	}

	m, err := loadManifestFromDir(tmp, "custom_memes")
	if err != nil {
		t.Fatalf("loadManifestFromDir failed: %v", err)
	}
	if len(m.Categories["task.complete"].Sounds) != 1 ||
		len(m.Categories["input.required"].Sounds) != 1 ||
		len(m.Categories["task.error"].Sounds) != 1 {
		t.Fatalf("unexpected auto-classified categories: %+v", m.Categories)
	}
	if !packHasClipsOnDisk(tmp, "custom_memes") {
		t.Fatal("expected packHasClipsOnDisk=true")
	}
	if !looksLikeAudioPayload([]byte("RIFF\x24\x00\x00\x00WAVEfmt ")) ||
		!looksLikeAudioPayload([]byte("ID3\x03\x00\x00\x00\x00\x00\x00\x00\x00")) ||
		looksLikeAudioPayload([]byte("<!DOCTYPE html><html>404</html>")) ||
		looksLikeAudioPayload([]byte(`{"error":"not found"}`)) {
		t.Fatal("looksLikeAudioPayload mismatch")
	}
}
