package clipboard

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"image/png"
	"os"
	"os/exec"
	"runtime"
	"srv.local/launcher/internal/command"
	"strings"
	"time"
	"unicode/utf16"
	"unicode/utf8"
)

const maxOSC52Bytes = 4 << 20

func OSC52(s string) string {
	return "\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte(s)) + "\x07"
}

// DecodeOSC52 parses the body of an OSC 52 sequence ("52;<sel>;<base64>") and
// returns the decoded UTF-8 text. Queries ("?"), empty/oversized payloads,
// invalid base64, NUL bytes, and invalid UTF-8 are rejected.
func DecodeOSC52(data []byte) (string, bool) {
	if len(data) > maxOSC52Bytes {
		return "", false
	}
	cmd, rest, ok := strings.Cut(string(data), ";")
	if !ok || cmd != "52" {
		return "", false
	}
	_, payload, ok := strings.Cut(rest, ";")
	if !ok || payload == "" || payload == "?" {
		return "", false
	}
	if strings.ContainsAny(payload, " \t\r\n") {
		payload = strings.Map(func(r rune) rune {
			if r == ' ' || r == '\t' || r == '\r' || r == '\n' {
				return -1
			}
			return r
		}, payload)
	}
	decoded, err := base64.StdEncoding.DecodeString(payload)
	if err != nil {
		decoded, err = base64.RawStdEncoding.DecodeString(payload)
		if err != nil {
			return "", false
		}
	}
	if len(decoded) == 0 || len(decoded) > maxOSC52Bytes || bytes.IndexByte(decoded, 0) >= 0 || !utf8.Valid(decoded) {
		return "", false
	}
	return string(decoded), true
}
func platformArgs(kind string) [][]string {
	var result [][]string
	if runtime.GOOS == "darwin" {
		switch kind {
		case "png":
			return [][]string{{"pngpaste", "-"}, {"osascript", "-e", `set p to (the clipboard as «class PNGf»)
return p`}}
		case "read":
			return [][]string{{"pbpaste"}}
		case "write":
			return [][]string{{"pbcopy"}}
		}
	}
	if os.Getenv("WAYLAND_DISPLAY") != "" {
		switch kind {
		case "png":
			result = append(result, []string{"wl-paste", "-n", "-t", "image/png"})
		case "read":
			result = append(result, []string{"wl-paste", "-n", "--type", "text"})
		case "write":
			result = append(result, []string{"wl-copy"})
		}
	}
	if os.Getenv("DISPLAY") != "" {
		a := []string{"xclip", "-selection", "clipboard"}
		switch kind {
		case "png":
			a = append(a, "-t", "image/png", "-o")
		case "read":
			a = append(a, "-t", "UTF8_STRING", "-o")
		case "write":
			a = append(a, "-t", "UTF8_STRING", "-i")
		}
		result = append(result, a)
	}
	if runtime.GOOS == "windows" || os.Getenv("WSL_DISTRO_NAME") != "" || os.Getenv("WSL_INTEROP") != "" {
		switch kind {
		case "png":
			result = append(result, []string{"powershell.exe", "-STA", "-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms; $im=[Windows.Forms.Clipboard]::GetImage(); if (!$im) {exit 1}; $ms=New-Object IO.MemoryStream; $im.Save($ms,[Drawing.Imaging.ImageFormat]::Png); [Console]::Write([Convert]::ToBase64String($ms.ToArray()))`})
		case "read":
			result = append(result, []string{"powershell.exe", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))"})
		case "write":
			result = append(result, []string{"clip.exe"})
			result = append(result, []string{"powershell.exe", "-NoProfile", "-Command", "[Console]::InputEncoding=[Text.UTF8Encoding]::new($false); Set-Clipboard -Value ([Console]::In.ReadToEnd())"})
		}
	}
	return result
}
func Sources(kind string) []string {
	var names []string
	for _, a := range platformArgs(kind) {
		if _, e := exec.LookPath(a[0]); e == nil {
			names = append(names, a[0])
		}
	}
	return names
}
func read(kind string) ([]byte, error) {
	for _, a := range platformArgs(kind) {
		if _, e := exec.LookPath(a[0]); e != nil {
			continue
		}
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		cmd := exec.CommandContext(ctx, a[0], a[1:]...)
		sink := &command.Sink{Limit: 90 << 20}
		cmd.Stdout = sink
		err := cmd.Run()
		cancel()
		if err != nil || sink.Truncated {
			continue
		}
		data := sink.Bytes()
		if kind == "read" && (bytes.IndexByte(data, 0) >= 0 || !utf8.Valid(data)) {
			continue
		}
		if kind == "png" {
			switch a[0] {
			case "powershell.exe":
				data, err = base64.StdEncoding.DecodeString(strings.TrimSpace(string(data)))
			case "osascript":
				s := strings.TrimSpace(string(data))
				s = strings.TrimSuffix(strings.TrimPrefix(s, "«data PNGf"), "»")
				data, err = hex.DecodeString(s)
			}
			if err != nil || len(data) > 64<<20 {
				continue
			}
			if _, e := png.DecodeConfig(bytes.NewReader(data)); e != nil {
				continue
			}
		}
		return data, nil
	}
	return nil, fmt.Errorf("%s clipboard unavailable (%s)", kind, strings.Join(Sources(kind), ", "))
}
func PNG() ([]byte, error)  { return read("png") }
func Text() (string, error) { b, e := read("read"); return string(b), e }
// PrimaryText reads the X11 PRIMARY selection when DISPLAY is set.
func PrimaryText() (string, error) {
	if os.Getenv("DISPLAY") == "" {
		return "", nil
	}
	s, err := command.Run(2*time.Second, nil, "xclip", "-selection", "primary", "-t", "UTF8_STRING", "-o")
	if err != nil || strings.ContainsRune(s, 0) || !utf8.ValidString(s) {
		return "", err
	}
	return s, nil
}

// Paste reads CLIPBOARD text first, then CLIPBOARD PNG, falling back to X11
// PRIMARY only when CLIPBOARD holds neither text nor an image.
func Paste() (string, []byte, error) {
	text, err := Text()
	if err == nil && text != "" {
		return text, nil, nil
	}
	if pngData, pngErr := PNG(); pngErr == nil {
		return "", pngData, nil
	}
	if primary, e := PrimaryText(); e == nil && primary != "" {
		return primary, nil, nil
	}
	if err != nil {
		return "", nil, err
	}
	return "", nil, errors.New("Clipboard is empty")
}

func PasteText() (string, error) {
	text, err := Text()
	if err == nil && text != "" {
		return text, nil
	}
	if primary, e := PrimaryText(); e == nil && primary != "" {
		return primary, nil
	}
	if err != nil {
		return "", err
	}
	return "", errors.New("Clipboard is empty")
}

func readClipboardBack(ctx context.Context, args []string, text string, windows bool) error {
	if _, err := exec.LookPath(args[0]); err != nil {
		return err
	}
	// X11 helpers may return before their background process owns CLIPBOARD.
	timeout := 450 * time.Millisecond
	if windows {
		timeout = 1800 * time.Millisecond
	}
	deadline := time.Now().Add(timeout)
	for {
		attempt, cancel := context.WithDeadline(ctx, deadline)
		cmd := exec.CommandContext(attempt, args[0], args[1:]...)
		sink := &command.Sink{Limit: max(256, len(text)*2+16)}
		cmd.Stdout = sink
		cmd.WaitDelay = 100 * time.Millisecond
		err := cmd.Run()
		cancel()
		if err == nil && !sink.Truncated {
			got := sink.String()
			if windows {
				got = strings.ReplaceAll(got, "\r\n", "\n")
			}
			if got == text {
				return nil
			}
		}
		if time.Now().Add(25*time.Millisecond).After(deadline) || ctx.Err() != nil {
			return errors.New("clipboard write not confirmed")
		}
		time.Sleep(25 * time.Millisecond)
	}
}

func Copy(s string) error {
	for _, a := range platformArgs("write") {
		if _, err := exec.LookPath(a[0]); err != nil {
			continue
		}
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		cmd := exec.CommandContext(ctx, a[0], a[1:]...)
		cmd.Stdin = strings.NewReader(s)
		if a[0] == "clip.exe" {
			// clip.exe detects UTF-16 with a BOM on redirected stdin.
			units := utf16.Encode([]rune(s))
			b := make([]byte, 2*(len(units)+1))
			binary.LittleEndian.PutUint16(b, 0xfeff)
			for i, unit := range units {
				binary.LittleEndian.PutUint16(b[2*(i+1):], unit)
			}
			cmd.Stdin = bytes.NewReader(b)
		}
		cmd.WaitDelay = 250 * time.Millisecond
		err := cmd.Run()
		if err == nil {
			var reader []string
			expected := s
			win := false
			switch a[0] {
			case "pbcopy":
				reader = []string{"pbpaste"}
			case "wl-copy":
				reader = []string{"wl-paste", "-n", "--type", "text"}
			case "xclip":
				reader = []string{"xclip", "-selection", "clipboard", "-t", "UTF8_STRING", "-o"}
			case "clip.exe", "powershell.exe":
				reader = []string{"powershell.exe", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))"}
				expected = strings.ReplaceAll(expected, "\r\n", "\n")
				win = true
			}
			err = readClipboardBack(ctx, reader, expected, win)
		}
		cancel()
		if err == nil {
			return nil
		}
	}
	return errors.New("system clipboard unavailable")
}
