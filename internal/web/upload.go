//go:build !windows

package web

import (
	"bytes"
	"errors"
	"fmt"
	"image/png"
	"io"
	"net/http"
	"os"
	"regexp"
	"srv.local/launcher/internal/command"
	"strings"
	"time"
)

var imagePath = regexp.MustCompile(`^/tmp/clip_[0-9]+_[A-Za-z0-9]+\.png$`)

func upload(w http.ResponseWriter, r *http.Request, host string) (string, error) {
	data, e := io.ReadAll(http.MaxBytesReader(w, r.Body, 12<<20))
	if e != nil {
		return "", e
	}
	meta, e := png.DecodeConfig(bytes.NewReader(data))
	if e != nil || int64(meta.Width)*int64(meta.Height) > 16_000_000 {
		return "", errors.New("нужен PNG до 16 мегапикселей и 12 MiB")
	}
	if _, e = png.Decode(bytes.NewReader(data)); e != nil {
		return "", e
	}
	if host != "local" {
		out, e := command.Run(30*time.Second, bytes.NewReader(data), "ssh", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", host, `umask 077; f=$(mktemp "/tmp/clip_$(date +%s)_XXXXXXXX.png") || exit 1; if cat > "$f"; then printf '%s' "$f"; else rm -f -- "$f"; exit 1; fi`)
		name := strings.TrimSpace(out)
		if e == nil && !imagePath.MatchString(name) {
			e = errors.New("неожиданный ответ сервера")
		}
		return name, e
	}
	file, e := os.CreateTemp("/tmp", fmt.Sprintf("clip_%d_*.png", time.Now().Unix()))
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
