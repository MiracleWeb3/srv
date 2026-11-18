package clipboard

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"image/png"
	"io"
	"os"
	"os/exec"
	"runtime"
	"srv.local/launcher/internal/command"
	"strings"
	"time"
)

func OSC52(s string) string {
	return "\x1b]52;c;" + base64.StdEncoding.EncodeToString([]byte(s)) + "\x07"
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
			a = append(a, "-o")
		case "write":
			a = append(a, "-i")
		}
		result = append(result, a)
	}
	if os.Getenv("WSL_DISTRO_NAME") != "" || os.Getenv("WSL_INTEROP") != "" {
		switch kind {
		case "png":
			result = append(result, []string{"powershell.exe", "-STA", "-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms; $im=[Windows.Forms.Clipboard]::GetImage(); if (!$im) {exit 1}; $ms=New-Object IO.MemoryStream; $im.Save($ms,[Drawing.Imaging.ImageFormat]::Png); [Console]::Write([Convert]::ToBase64String($ms.ToArray()))`})
		case "read":
			result = append(result, []string{"powershell.exe", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))"})
		case "write":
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
	return nil, fmt.Errorf("буфер %s недоступен (%s)", kind, strings.Join(Sources(kind), ", "))
}
func PNG() ([]byte, error)  { return read("png") }
func Text() (string, error) { b, e := read("read"); return string(b), e }
func Copy(s string) error {
	for _, a := range platformArgs("write") {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		cmd := exec.CommandContext(ctx, a[0], a[1:]...)
		cmd.Stdin = strings.NewReader(s)
		cmd.Stdout = io.Discard
		cmd.WaitDelay = 250 * time.Millisecond
		e := cmd.Run()
		cancel()
		if e == nil {
			return nil
		}
	}
	return errors.New("системный буфер недоступен")
}
