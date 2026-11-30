package clipboard

import (
	"bytes"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"testing"
)

func fakeXclip(t *testing.T, program string) {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("DISPLAY", ":test")
	t.Setenv("WAYLAND_DISPLAY", "")
	t.Setenv("WSL_DISTRO_NAME", "")
	t.Setenv("WSL_INTEROP", "")
	t.Setenv("PATH", dir)
	t.Setenv("SRV_TEST_CLIPBOARD", filepath.Join(dir, "clipboard"))
	if err := os.WriteFile(filepath.Join(dir, "xclip"), []byte("#!/bin/sh\n"+program), 0700); err != nil {
		t.Fatal(err)
	}
}
func TestCopyVerifiesNativeClipboard(t *testing.T) {
	fakeXclip(t, `case "$5" in
  -i) /bin/cat > "$SRV_TEST_CLIPBOARD";;
  -o) /bin/cat "$SRV_TEST_CLIPBOARD";;
esac`)
	text := "Selected café text\nSecond line 界"
	if err := Copy(text); err != nil {
		t.Fatal(err)
	}
	got, err := Text()
	if err != nil || got != text {
		t.Fatalf("clipboard contained %q, %v", got, err)
	}
}
func TestCopyRejectsAHelperThatNeverWrites(t *testing.T) {
	fakeXclip(t, `if [ "$5" = "-o" ]; then printf 'old clipboard'; fi`)
	if err := Copy("my selection"); err == nil {
		t.Fatal("helper exit status alone falsely confirmed the copy")
	}
}
func TestPasteFallsBackToPrimaryWhenClipboardIsEmpty(t *testing.T) {
	fakeXclip(t, `if [ "$2" = "primary" ]; then printf 'primary text'; fi`)
	got, err := PasteText()
	if err != nil || got != "primary text" {
		t.Fatalf("unexpected paste %q, %v", got, err)
	}
}

func TestPastePrefersClipboardImageOverPrimarySelection(t *testing.T) {
	var buf bytes.Buffer
	if err := png.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 2, 2))); err != nil {
		t.Fatal(err)
	}
	pngPath := filepath.Join(t.TempDir(), "clip.png")
	if err := os.WriteFile(pngPath, buf.Bytes(), 0600); err != nil {
		t.Fatal(err)
	}
	fakeXclip(t, `case "$2:$4" in
  primary:UTF8_STRING) printf 'stale primary text';;
  clipboard:image/png) /bin/cat "`+pngPath+`";;
  *) exit 1;;
esac`)
	text, pngData, err := Paste()
	if err != nil || text != "" || len(pngData) == 0 {
		t.Fatalf("got (text=%q, png=%d, err=%v), want clipboard PNG without primary fallback", text, len(pngData), err)
	}
}

func TestPasteRejectsRawPNGBytesReturnedAsUTF8String(t *testing.T) {
	var buf bytes.Buffer
	if err := png.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 2, 2))); err != nil {
		t.Fatal(err)
	}
	pngPath := filepath.Join(t.TempDir(), "clip.png")
	if err := os.WriteFile(pngPath, buf.Bytes(), 0600); err != nil {
		t.Fatal(err)
	}
	// Real xclip -t image/png -i serves the raw PNG payload even when queried with -t UTF8_STRING.
	fakeXclip(t, `case "$2:$4" in
  clipboard:UTF8_STRING|clipboard:image/png) /bin/cat "`+pngPath+`";;
  *) exit 1;;
esac`)
	text, pngData, err := Paste()
	if err != nil || text != "" || len(pngData) == 0 {
		t.Fatalf("got (text=%q, png=%d, err=%v), want PNG instead of raw binary text", text, len(pngData), err)
	}
}
