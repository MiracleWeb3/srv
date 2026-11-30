//go:build !windows

package web

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/config"
)

func TestDesktopClientDiffingOverCookieAuth(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("SHELL", "/bin/bash")
	fixture := filepath.Join(dir, "altscreen")
	script := `#!/bin/sh
stty raw -echo
printf '\033[?1049h'
printf '\033[1;1HSTATIC-TOP-LINE'
printf '\033[2;1HINITIAL-ROW2'
printf '\033[6;1HSTATIC-BOTTOM-LINE'
dd bs=1 count=1 >/dev/null 2>&1
printf '\033[2;1H\033[2KCHANGED-ROW2'
sleep 5
`
	if err := os.WriteFile(fixture, []byte(script), 0700); err != nil {
		t.Fatal(err)
	}
	h := newHub(config.Config{Presets: []config.Preset{{Name: "Alt", Command: []string{fixture}}}})
	cfg := settings{Path: secret(16), Key: secret(20), Signing: secret(32)}
	s := &server{cfg: cfg, h: h, failures: map[string]attempt{}}
	tlsSrv := httptest.NewTLSServer(s.handler(false))
	defer tlsSrv.Close()
	s.cfg.Domain = strings.TrimPrefix(tlsSrv.URL, "https://")
	base := tlsSrv.URL + "/" + cfg.Path + "/"
	client := tlsSrv.Client()

	// Authenticate with browser cookie (vScope.channel == "web").
	loginBody, _ := json.Marshal(map[string]string{"key": cfg.Key})
	req, _ := http.NewRequest("POST", base+"login", bytes.NewReader(loginBody))
	req.Header.Set("Origin", tlsSrv.URL)
	req.Header.Set("Content-Type", "application/json")
	resp, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	cookies := resp.Cookies()
	resp.Body.Close()
	if resp.StatusCode != 204 || len(cookies) != 1 {
		t.Fatalf("login failed: status=%d cookies=%d", resp.StatusCode, len(cookies))
	}
	cookie := cookies[0]

	launchBody, _ := json.Marshal(Launch{Host: "local", Agent: "Alt", Dir: dir, Rows: 8, Cols: 40})
	req, _ = http.NewRequest("POST", base+"api/sessions", bytes.NewReader(launchBody))
	req.Header.Set("Origin", tlsSrv.URL)
	req.Header.Set("Content-Type", "application/json")
	req.AddCookie(cookie)
	resp, err = client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	var created Info
	if err := json.NewDecoder(resp.Body).Decode(&created); err != nil {
		resp.Body.Close()
		t.Fatal(err)
	}
	resp.Body.Close()
	defer h.remove(created.ID)

	wsURL := "wss" + strings.TrimPrefix(base, "https") + "api/sessions/" + created.ID + "/stream?v=2&client=desktop"
	dialer := websocket.Dialer{TLSClientConfig: client.Transport.(*http.Transport).TLSClientConfig}
	headers := http.Header{"Origin": {tlsSrv.URL}, "Cookie": {cookie.Name + "=" + cookie.Value}}
	conn, _, err := dialer.Dial(wsURL, headers)
	if err != nil {
		t.Fatalf("cookie desktop WS dial failed: %v", err)
	}
	defer conn.Close()
	conn.SetReadDeadline(time.Now().Add(5 * time.Second))

	var lastSeq uint64
	for {
		var f frame
		if err := conn.ReadJSON(&f); err != nil {
			t.Fatal(err)
		}
		if f.Seq == 0 {
			t.Fatalf("expected desktop frame Seq > 0 over cookie auth, got %+v", f)
		}
		lastSeq = f.Seq
		if strings.Contains(f.Data, "STATIC-BOTTOM-LINE") {
			break
		}
	}

	// Client pong replies to server keepalive pings must not close the stream.
	if err := conn.WriteJSON(map[string]string{"type": "pong", "text": ""}); err != nil {
		t.Fatal(err)
	}
	// Trigger a single-row update via binary frame and verify row-level diffing omits unchanged rows.
	if err := conn.WriteMessage(websocket.BinaryMessage, []byte("x")); err != nil {
		t.Fatal(err)
	}
	for {
		var f frame
		if err := conn.ReadJSON(&f); err != nil {
			t.Fatal(err)
		}
		if strings.Contains(f.Data, "CHANGED-ROW2") {
			if f.Snapshot {
				t.Fatalf("expected incremental diff frame, got snapshot: %+v", f)
			}
			if f.Seq <= lastSeq {
				t.Fatalf("expected increasing desktop Seq (> %d), got %d", lastSeq, f.Seq)
			}
			if strings.Contains(f.Data, "STATIC-TOP-LINE") || strings.Contains(f.Data, "STATIC-BOTTOM-LINE") {
				t.Fatalf("cookie client=desktop resent unchanged rows: %q", f.Data)
			}
			break
		}
	}
}

func makeSampleImage(w, h int) *image.RGBA {
	im := image.NewRGBA(image.Rect(0, 0, w, h))
	for y := range h {
		for x := range w {
			im.SetRGBA(x, y, color.RGBA{R: 0x16, G: 0x19, B: 0x1f, A: 0xff})
		}
	}
	return im
}

func makeMinimalWebPVP8L(w, h int) []byte {
	// RIFF + size + WEBP + VP8L + chunkSize(5) + 0x2f + 4-byte packed (w-1, h-1)
	var b bytes.Buffer
	b.WriteString("RIFF")
	var riffSize [4]byte
	binary.LittleEndian.PutUint32(riffSize[:], 4+8+5)
	b.Write(riffSize[:])
	b.WriteString("WEBP")
	b.WriteString("VP8L")
	var chunkSize [4]byte
	binary.LittleEndian.PutUint32(chunkSize[:], 5)
	b.Write(chunkSize[:])
	b.WriteByte(0x2f)
	bits := uint32((w-1)&0x3fff) | (uint32((h-1)&0x3fff) << 14)
	var packed [4]byte
	binary.LittleEndian.PutUint32(packed[:], bits)
	b.Write(packed[:])
	return b.Bytes()
}

func makeMinimalWebPVP8(w, h int) []byte {
	var b bytes.Buffer
	b.WriteString("RIFF")
	var riffSize [4]byte
	binary.LittleEndian.PutUint32(riffSize[:], 4+8+10)
	b.Write(riffSize[:])
	b.WriteString("WEBP")
	b.WriteString("VP8 ")
	var chunkSize [4]byte
	binary.LittleEndian.PutUint32(chunkSize[:], 10)
	b.Write(chunkSize[:])
	b.Write([]byte{0x00, 0x00, 0x00}) // keyframe tag (bit 0 == 0)
	b.Write([]byte{0x9d, 0x01, 0x2a}) // VP8 start code
	var dims [4]byte
	binary.LittleEndian.PutUint16(dims[0:2], uint16(w))
	binary.LittleEndian.PutUint16(dims[2:4], uint16(h))
	b.Write(dims[:])
	return b.Bytes()
}

func makeMinimalWebPVP8X(w, h int) []byte {
	var b bytes.Buffer
	b.WriteString("RIFF")
	var riffSize [4]byte
	binary.LittleEndian.PutUint32(riffSize[:], 4+8+10)
	b.Write(riffSize[:])
	b.WriteString("WEBP")
	b.WriteString("VP8X")
	var chunkSize [4]byte
	binary.LittleEndian.PutUint32(chunkSize[:], 10)
	b.Write(chunkSize[:])
	b.Write([]byte{0x00, 0x00, 0x00, 0x00}) // flags + reserved
	wm1 := w - 1
	hm1 := h - 1
	b.Write([]byte{byte(wm1), byte(wm1 >> 8), byte(wm1 >> 16)})
	b.Write([]byte{byte(hm1), byte(hm1 >> 8), byte(hm1 >> 16)})
	return b.Bytes()
}

func TestUploadDirectPNGJPEGWebPAndRejectInvalid(t *testing.T) {
	im := makeSampleImage(4, 3)

	var pngBuf bytes.Buffer
	if err := png.Encode(&pngBuf, im); err != nil {
		t.Fatal(err)
	}
	var jpgBuf bytes.Buffer
	if err := jpeg.Encode(&jpgBuf, im, &jpeg.Options{Quality: 85}); err != nil {
		t.Fatal(err)
	}

	validCases := []struct {
		name string
		data []byte
		ext  string
	}{
		{"png", pngBuf.Bytes(), ".png"},
		{"jpeg", jpgBuf.Bytes(), ".jpg"},
		{"webp-vp8l", makeMinimalWebPVP8L(8, 6), ".webp"},
		{"webp-vp8", makeMinimalWebPVP8(12, 10), ".webp"},
		{"webp-vp8x", makeMinimalWebPVP8X(16, 9), ".webp"},
	}
	for _, tc := range validCases {
		t.Run(tc.name, func(t *testing.T) {
			req := httptest.NewRequest(http.MethodPost, "/api/sessions/abc/png", bytes.NewReader(tc.data))
			rec := httptest.NewRecorder()
			p, err := upload(rec, req, "local")
			if err != nil {
				t.Fatalf("upload(%s) failed: %v", tc.name, err)
			}
			defer os.Remove(p)
			if !strings.HasSuffix(p, tc.ext) {
				t.Fatalf("upload(%s) path %q missing ext %q", tc.name, p, tc.ext)
			}
			if !imagePath.MatchString(p) {
				t.Fatalf("upload(%s) path %q failed imagePath check", tc.name, p)
			}
			got, err := os.ReadFile(p)
			if err != nil || !bytes.Equal(got, tc.data) {
				t.Fatalf("upload(%s) stored bytes mismatch (err=%v)", tc.name, err)
			}
			st, err := os.Stat(p)
			if err != nil || st.Mode().Perm() != 0600 {
				t.Fatalf("upload(%s) permissions=%v err=%v", tc.name, st.Mode().Perm(), err)
			}
		})
	}

	invalidCases := []struct {
		name string
		data []byte
	}{
		{"empty", nil},
		{"plain-text", []byte("not an image")},
		{"spoofed-png", []byte("\x89PNG\r\n\x1a\ncorrupt")},
		{"spoofed-jpeg", []byte{0xff, 0xd8, 0xff, 0xe0, 0x00, 0x01}},
		{"truncated-webp", []byte("RIFF\x10\x00\x00\x00WEBP")},
		{"bad-webp-chunk", []byte("RIFF\x0c\x00\x00\x00WEBPXXXX\x00\x00\x00\x00")},
		{"oversized-webp-vp8x", makeMinimalWebPVP8X(5000, 5000)},
		{"exceeds-12mib", bytes.Repeat([]byte("A"), (12<<20)+1)},
	}
	for _, tc := range invalidCases {
		t.Run(tc.name, func(t *testing.T) {
			req := httptest.NewRequest(http.MethodPost, "/api/sessions/abc/png", bytes.NewReader(tc.data))
			rec := httptest.NewRecorder()
			p, err := upload(rec, req, "local")
			if err == nil {
				os.Remove(p)
				t.Fatalf("upload(%s) unexpectedly succeeded with %q", tc.name, p)
			}
		})
	}
}

func TestPasteInputZeroLatencyNoCR(t *testing.T) {
	dir := t.TempDir()
	cmd := exec.Command("/bin/sh", "-c", "stty raw -echo; cat > capture")
	cmd.Dir = dir
	s, err := spawn(Launch{Dir: dir, Cols: 80, Rows: 24}, cmd)
	if err != nil {
		t.Fatal(err)
	}
	defer s.terminate()

	// Give the shell a moment to switch to raw -echo and start cat.
	time.Sleep(40 * time.Millisecond)

	// Invalid paste inputs must be rejected.
	for _, bad := range []string{"", "has\x1besc", "has\x00nul"} {
		if err := s.writeOnce(input{Type: "paste", Text: bad}, ""); err == nil {
			t.Fatalf("expected error for invalid paste %q", bad)
		}
	}
	// Idempotency key remains exclusive to "prompt".
	if err := s.writeOnce(input{Type: "paste", Text: "ok"}, strings.Repeat("b", 32)); err == nil {
		t.Fatal("expected error when passing idempotency key to paste")
	}

	start := time.Now()
	if err := s.writeOnce(input{Type: "paste", Text: "line1\r\nline2"}, ""); err != nil {
		t.Fatalf("paste writeOnce failed: %v", err)
	}
	elapsed := time.Since(start)
	if elapsed >= 45*time.Millisecond {
		t.Fatalf("paste slept unexpectedly: elapsed=%v", elapsed)
	}

	want := "\x1b[200~line1\nline2\x1b[201~"
	deadline := time.Now().Add(2 * time.Second)
	for {
		b, _ := os.ReadFile(filepath.Join(dir, "capture"))
		if string(b) == want {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("captured paste = %q, want %q", b, want)
		}
		time.Sleep(5 * time.Millisecond)
	}
	// Ensure no delayed trailing \r arrives after 80ms.
	time.Sleep(80 * time.Millisecond)
	b, err := os.ReadFile(filepath.Join(dir, "capture"))
	if err != nil || string(b) != want {
		t.Fatalf("captured paste after settle = %q (err=%v), want %q", b, err, want)
	}
}
