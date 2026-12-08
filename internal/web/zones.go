//go:build !windows

package web

import (
	"context"

	"errors"

	"net"
	"net/http"
	"net/http/httputil"

	"os"
	"path/filepath"

	"time"
)

// Only user-facing session operations cross the gateway. Its signing key,
// invitation endpoint and management socket belong to a different OS user.
type zones struct {
	upstream, workerSocket, ownerUpstream string
	sessionUpstream                       string
	adminUpstream, adminSocket            string
	browserUpstream, browserSocket        string
	personal                              bool
	localOnly                             bool
}

func unixTransport(path string) *http.Transport {
	return &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{Timeout: 4 * time.Second}).DialContext(ctx, "unix", path)
	}}
}
func workerProxy(path string) *httputil.ReverseProxy {
	proxy := &httputil.ReverseProxy{Transport: unixTransport(path), Rewrite: func(p *httputil.ProxyRequest) {
		p.Out.URL.Scheme = "http"
		p.Out.URL.Host = "worker"
		p.Out.Host = "worker"
		p.Out.Header.Del("Cookie")
		p.Out.Header.Del("Authorization")
	}}
	return proxy
}
func openUnixEndpoint(path string, mode os.FileMode) (net.Listener, error) {
	if !filepath.IsAbs(path) {
		return nil, errors.New("absolute socket path required")
	}
	dir, err := os.Stat(filepath.Dir(path))
	if err != nil {
		return nil, err
	}
	if !dir.IsDir() || dir.Mode().Perm()&0022 != 0 {
		return nil, errors.New("socket directory is writable by others")
	}
	if st, err := os.Lstat(path); err == nil {
		if st.Mode()&os.ModeSocket == 0 {
			return nil, errors.New("path is occupied by a regular file")
		}
		conn, err := net.DialTimeout("unix", path, 250*time.Millisecond)
		if err == nil {
			conn.Close()
			return nil, errors.New("socket is already in use")
		}
		if err = os.Remove(path); err != nil {
			return nil, err
		}
	} else if !os.IsNotExist(err) {
		return nil, err
	}
	l, err := net.Listen("unix", path)
	if err != nil {
		return nil, err
	}
	if err = os.Chmod(path, mode); err != nil {
		l.Close()
		return nil, err
	}
	return l, nil
}
