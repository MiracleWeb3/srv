//go:build !windows

package web

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"image/jpeg"
	"image/png"
	"io"
	"net/http"
	"os"
	"regexp"
	"srv.local/launcher/internal/command"
	"strings"
	"time"
)

const maxImagePixels = 16_000_000

var imagePath = regexp.MustCompile(`^/tmp/clip_[0-9]+_[A-Za-z0-9]+\.(png|jpg|webp)$`)

func validateImage(data []byte) (string, error) {
	const errInvalid = "PNG, JPEG, or WebP up to 16 megapixels and 12 MiB required"
	switch {
	case bytes.HasPrefix(data, []byte("\x89PNG\r\n\x1a\n")):
		meta, e := png.DecodeConfig(bytes.NewReader(data))
		if e != nil || meta.Width <= 0 || meta.Height <= 0 || int64(meta.Width)*int64(meta.Height) > maxImagePixels {
			return "", errors.New(errInvalid)
		}
		if _, e = png.Decode(bytes.NewReader(data)); e != nil {
			return "", e
		}
		return ".png", nil
	case len(data) >= 3 && data[0] == 0xff && data[1] == 0xd8 && data[2] == 0xff:
		meta, e := jpeg.DecodeConfig(bytes.NewReader(data))
		if e != nil || meta.Width <= 0 || meta.Height <= 0 || int64(meta.Width)*int64(meta.Height) > maxImagePixels {
			return "", errors.New(errInvalid)
		}
		if _, e = jpeg.Decode(bytes.NewReader(data)); e != nil {
			return "", e
		}
		return ".jpg", nil
	case len(data) >= 12 && string(data[:4]) == "RIFF" && string(data[8:12]) == "WEBP":
		w, h, ok := webpDimensions(data)
		if !ok || w <= 0 || h <= 0 || int64(w)*int64(h) > maxImagePixels {
			return "", errors.New(errInvalid)
		}
		return ".webp", nil
	default:
		return "", errors.New(errInvalid)
	}
}

func webpDimensions(data []byte) (int, int, bool) {
	if len(data) < 20 || string(data[:4]) != "RIFF" || string(data[8:12]) != "WEBP" {
		return 0, 0, false
	}
	riffSize := uint64(binary.LittleEndian.Uint32(data[4:8]))
	if riffSize < 12 || riffSize+8 > uint64(len(data)) {
		return 0, 0, false
	}
	chunkSize := uint64(binary.LittleEndian.Uint32(data[16:20]))
	if 20+chunkSize > uint64(len(data)) {
		return 0, 0, false
	}
	switch string(data[12:16]) {
	case "VP8 ":
		if len(data) < 30 || chunkSize < 10 {
			return 0, 0, false
		}
		if data[20]&1 != 0 || data[23] != 0x9d || data[24] != 0x01 || data[25] != 0x2a {
			return 0, 0, false
		}
		w := int(binary.LittleEndian.Uint16(data[26:28]) & 0x3fff)
		h := int(binary.LittleEndian.Uint16(data[28:30]) & 0x3fff)
		return w, h, w > 0 && h > 0
	case "VP8L":
		if len(data) < 25 || chunkSize < 5 || data[20] != 0x2f {
			return 0, 0, false
		}
		bits := binary.LittleEndian.Uint32(data[21:25])
		w := int(bits&0x3fff) + 1
		h := int((bits>>14)&0x3fff) + 1
		return w, h, true
	case "VP8X":
		if len(data) < 30 || chunkSize < 10 {
			return 0, 0, false
		}
		w := (int(data[24]) | int(data[25])<<8 | int(data[26])<<16) + 1
		h := (int(data[27]) | int(data[28])<<8 | int(data[29])<<16) + 1
		return w, h, true
	default:
		return 0, 0, false
	}
}

func upload(w http.ResponseWriter, r *http.Request, host string) (string, error) {
	data, e := io.ReadAll(http.MaxBytesReader(w, r.Body, 12<<20))
	if e != nil {
		return "", e
	}
	ext, e := validateImage(data)
	if e != nil {
		return "", e
	}
	if host != "local" {
		remoteCmd := fmt.Sprintf(`umask 077; f=$(mktemp "/tmp/clip_$(date +%%s)_XXXXXXXX%s") || exit 1; if cat > "$f"; then printf '%%s' "$f"; else rm -f -- "$f"; exit 1; fi`, ext)
		out, e := command.Run(30*time.Second, bytes.NewReader(data), "ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, remoteCmd)
		name := strings.TrimSpace(out)
		if e == nil && (!imagePath.MatchString(name) || !strings.HasSuffix(name, ext)) {
			e = errors.New("unexpected server response")
		}
		return name, e
	}
	file, e := os.CreateTemp("/tmp", fmt.Sprintf("clip_%d_*%s", time.Now().Unix(), ext))
	if e != nil {
		return "", e
	}
	_, e = file.Write(data)
	ce := file.Close()
	if e == nil {
		e = ce
	}
	if e != nil {
		os.Remove(file.Name())
		return "", e
	}
	return file.Name(), nil
}
