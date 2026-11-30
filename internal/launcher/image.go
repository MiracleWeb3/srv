package launcher

import (
	"context"
	"errors"
	"fmt"
	"os"
	"regexp"
	"strconv"
	"strings"
	"time"

	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ssh"
	"srv.local/launcher/internal/terminal"
)

var (
	clipPath     = regexp.MustCompile(`^/tmp/clip_[0-9]+_[A-Za-z0-9]+\.png$`)
	clipboardPNG = clipboard.PNG
)

func PasteImage(id string, c config.Config) error {
	n, err := strconv.Atoi(id)
	if err != nil || n <= 0 {
		return errors.New("invalid window ID")
	}
	destination := func() (Window, error) {
		wins, e := Windows(c)
		if e != nil {
			return Window{}, e
		}
		for _, w := range wins {
			if strconv.Itoa(w.ID) == id && w.Peer != "" {
				return w, nil
			}
		}
		return Window{}, errors.New("Alt+V requires an SSH window with an alias from srv config")
	}
	win, e := destination()
	if e != nil {
		return e
	}
	host := win.Peer
	data, e := clipboardPNG()
	if e != nil {
		return e
	}
	if srv, ok := c.Host(host); ok && srv.IsNode() {
		if win.SessionID == "" {
			return errors.New("Alt+V for an HTTPS node requires an active session")
		}
		ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
		defer cancel()
		remotePath, e := nodeclient.For(srv).UploadPNG(ctx, win.SessionID, data)
		if e != nil {
			return e
		}
		if current, err := destination(); err != nil || current.Peer != host || current.SessionID != win.SessionID {
			return fmt.Errorf("window switched session; PNG saved on %s at %s", host, remotePath)
		}
		if e = (terminal.BuiltinMuxDriver{}).SendText(n, remotePath); e != nil {
			return fmt.Errorf("PNG saved on %s at %s: %w", host, remotePath, e)
		}
		return nil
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
		return fmt.Errorf("unexpected mktemp response on %s", host)
	}
	scp := append([]string{"scp"}, ssh.ClientArgs()[1:]...)
	scp = append(scp, "-q", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", f.Name(), host+":"+path)
	if _, e = command.Run(time.Minute, nil, scp...); e != nil {
		_, _ = ssh.Script(host, `rm -f -- "$1"`, path)
		return e
	}
	if current, err := destination(); err != nil || current.Peer != host {
		return fmt.Errorf("window switched SSH host; PNG saved on %s at %s", host, path)
	}
	e = (terminal.BuiltinMuxDriver{}).SendText(n, path)
	if e != nil {
		return fmt.Errorf("PNG saved on %s at %s: %w", host, path, e)
	}
	return nil
}
