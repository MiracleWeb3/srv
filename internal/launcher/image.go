package launcher

import (
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/terminal"

	"errors"
	"fmt"

	"os"

	"regexp"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/ssh"
	"strconv"
	"strings"
	"time"
)

var clipPath = regexp.MustCompile(`^/tmp/clip_[0-9]+_[A-Za-z0-9]+\.png$`)

func PasteImage(id string, c config.Config) error {
	n, err := strconv.Atoi(id)
	if err != nil || n <= 0 {
		return errors.New("неверный ID окна")
	}
	destination := func() (string, error) {
		wins, e := Windows(c)
		if e != nil {
			return "", e
		}
		for _, w := range wins {
			if strconv.Itoa(w.ID) == id && w.Peer != "" {
				return w.Peer, nil
			}
		}
		return "", errors.New("Alt+V требует SSH-окно с алиасом из конфига srv")
	}
	host, e := destination()
	if e != nil {
		return e
	}
	data, e := clipboard.PNG()
	if e != nil {
		return e
	}
	if e = ssh.Ensure(host); e != nil {
		return e
	}
	f, e := os.CreateTemp("", "srv-clip-*.png")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	if _, e = f.Write(data); e != nil {
		f.Close()
		return e
	}
	if e = f.Close(); e != nil {
		return e
	}
	path, e := ssh.Script(host, `umask 077; mktemp "/tmp/clip_$(date +%s)_XXXXXXXX.png"`)
	path = strings.TrimSpace(path)
	if e != nil {
		return e
	}
	if !clipPath.MatchString(path) {
		return fmt.Errorf("неожиданный ответ mktemp на %s", host)
	}
	scp := append([]string{"scp"}, ssh.ClientArgs()[1:]...)
	scp = append(scp, "-q", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", f.Name(), host+":"+path)
	if _, e = command.Run(time.Minute, nil, scp...); e != nil {
		_, _ = ssh.Script(host, `rm -f -- "$1"`, path)
		return e
	}
	if current, err := destination(); err != nil || current != host {
		return fmt.Errorf("окно сменило SSH-хост; PNG сохранён на %s в %s", host, path)
	}
	e = (terminal.BuiltinMuxDriver{}).SendText(n, path)
	if e != nil {
		return fmt.Errorf("PNG сохранён на %s в %s: %w", host, path, e)
	}
	return nil
}
