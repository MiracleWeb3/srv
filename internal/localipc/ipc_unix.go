//go:build !windows

package localipc

import (
	"net"
	"path/filepath"
	"time"
)

func Listen(dir, name string) (net.Listener, string, error) {
	addr := filepath.Join(dir, name)
	listener, err := net.Listen("unix", addr)
	return listener, addr, err
}

func Dial(addr string, timeout time.Duration) (net.Conn, error) {
	return net.DialTimeout("unix", addr, timeout)
}
