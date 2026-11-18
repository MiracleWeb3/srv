package kitty

import (
	"errors"
	"os"
	"path/filepath"
	"srv.local/launcher/internal/command"
	"strings"
	"syscall"
	"time"
)

func Address() (string, error) {
	s := os.Getenv("KITTY_LISTEN_ON")
	if !strings.HasPrefix(s, "unix:/") {
		return "", errors.New("нужен kitty с профилем srv-ux.conf")
	}
	p := s[5:]
	d, e := os.Lstat(filepath.Dir(p))
	if e != nil || !d.IsDir() || d.Mode().Perm() != 0700 || d.Sys().(*syscall.Stat_t).Uid != uint32(os.Getuid()) {
		return "", errors.New("нужен личный каталог сокета 0700")
	}
	f, e := os.Lstat(p)
	if e != nil || f.Mode()&os.ModeSocket == 0 || f.Sys().(*syscall.Stat_t).Uid != uint32(os.Getuid()) {
		return "", errors.New("сокет kitty недоступен")
	}
	return s, nil
}
func call(t time.Duration, args ...string) (string, error) {
	s, e := Address()
	if e != nil {
		return "", e
	}
	v, e := command.Run(t, nil, append([]string{"kitten", "@", "--to", s}, args...)...)
	return strings.TrimSpace(v), e
}
func RC(args ...string) (string, error) { return call(5*time.Second, args...) }
