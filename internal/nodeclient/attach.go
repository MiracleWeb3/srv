package nodeclient

import (
	"bytes"
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/ptyio"
)

type desktopFrame struct {
	Type     string   `json:"type,omitempty"`
	Snapshot bool     `json:"snapshot,omitempty"`
	History  []string `json:"history,omitempty"`
	Data     string   `json:"data"`
	Cols     int      `json:"cols"`
	Rows     int      `json:"rows"`
	Exited   bool     `json:"exited"`
}

// writeDesktopFrame formats incoming desktop frames identically to
// internal/web/session_cli.go so workspace.pane consumes them natively.
func writeDesktopFrame(out io.Writer, f desktopFrame) error {
	data := f.Data
	var prefix strings.Builder
	if f.Snapshot && strings.HasPrefix(data, "\x1bc") {
		// Replace the previous snapshot, including history, on a resize.
		prefix.WriteString("\x1b[?1049l\x1bc\x1b[3J")
		data = data[2:]
	} else if len(f.History) > 0 {
		// Alternate-screen deltas carry newly scrolled rows separately. Append
		// them to primary history before repainting the alternate screen.
		prefix.WriteString("\x1b[?2026h\x1b[?1049l")
		data = "\x1b[?1049h" + data
	}
	if len(f.History) > 0 {
		prefix.WriteString("\x1b[?7l\x1b[H")
		for _, line := range f.History[max(0, len(f.History)-5000):] {
			prefix.WriteString("\x1b[2K")
			prefix.WriteString(line)
			prefix.WriteString("\r\n")
		}
		prefix.WriteString(strings.Repeat("\x1b[2K\r\n", max(0, f.Rows-1)))
	}
	prefix.WriteString(data)
	_, err := io.WriteString(out, prefix.String())
	return err
}

// Attachment streams a remote session directly over WebSocket without spawning
// an SSH subprocess. It satisfies workspace.paneProcess.
type Attachment struct {
	client   *Client
	id       string
	ws       *websocket.Conn
	pr       *os.File
	pw       *os.File
	ctx      context.Context
	cancel   context.CancelFunc
	input    chan []byte
	done     chan struct{}
	finished chan struct{}
	stopOnce sync.Once
	closed   atomic.Bool
	waitErr  error
}

func (c *Client) wsURL(path string) (string, error) {
	u, err := url.Parse(c.baseURL)
	if err != nil {
		return "", err
	}
	switch u.Scheme {
	case "https":
		u.Scheme = "wss"
	case "http":
		u.Scheme = "ws"
	default:
		return "", fmt.Errorf("неподдерживаемая схема %q", u.Scheme)
	}
	target, err := url.Parse(path)
	if err != nil {
		return "", err
	}
	return u.ResolveReference(target).String(), nil
}

func (c *Client) wsDialer() *websocket.Dialer {
	d := &websocket.Dialer{
		Proxy:            http.ProxyFromEnvironment,
		HandshakeTimeout: 8 * time.Second,
	}
	if c.httpClient != nil {
		if tr, ok := c.httpClient.Transport.(*http.Transport); ok && tr != nil {
			// Never share net/http's tls.Config directly: HTTP/2 mutates NextProtos to include "h2",
			// which gorilla/websocket rejects on TLS handshake.
			if tr.TLSClientConfig != nil {
				tlsCfg := tr.TLSClientConfig.Clone()
				tlsCfg.NextProtos = []string{"http/1.1"}
				d.TLSClientConfig = tlsCfg
			} else {
				d.TLSClientConfig = &tls.Config{NextProtos: []string{"http/1.1"}}
			}
			d.NetDialContext = tr.DialContext
			d.Proxy = tr.Proxy
		}
	}
	return d
}

// AttachSession connects to WS /api/sessions/{id}/stream?v=2&client=desktop
// and returns an Attachment implementing workspace.paneProcess.
func (c *Client) AttachSession(id string, size ptyio.Size) (*Attachment, error) {
	if !sessionIDPattern.MatchString(id) {
		return nil, errors.New("неверный ID сессии")
	}
	if size.Cols > 0 && size.Rows > 0 {
		// Completed sessions still have a snapshot; an exited PTY may reject resize.
		rctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
		_ = c.ResizeSession(rctx, id, size)
		cancel()
	}
	wsEndpoint, err := c.wsURL("/api/sessions/" + id + "/stream?v=2&client=desktop")
	if err != nil {
		return nil, err
	}
	headers := http.Header{
		"Authorization": []string{c.authHeader()},
	}
	ws, resp, err := c.wsDialer().Dial(wsEndpoint, headers)
	if err != nil {
		if resp != nil {
			_ = resp.Body.Close()
			return nil, fmt.Errorf("сессия %s: %s", id, resp.Status)
		}
		return nil, err
	}
	pr, pw, err := os.Pipe()
	if err != nil {
		_ = ws.Close()
		return nil, err
	}
	ctx, cancel := context.WithCancel(context.Background())
	a := &Attachment{
		client:   c,
		id:       id,
		ws:       ws,
		pr:       pr,
		pw:       pw,
		ctx:      ctx,
		cancel:   cancel,
		input:    make(chan []byte, 64),
		done:     make(chan struct{}),
		finished: make(chan struct{}),
	}
	go a.writeLoop()
	go a.readLoop()
	return a, nil
}

func (a *Attachment) signalDone() {
	a.stopOnce.Do(func() {
		a.cancel()
		close(a.done)
	})
}

func (a *Attachment) readLoop() {
	defer func() {
		a.signalDone()
		_ = a.pw.Close()
		_ = a.ws.Close()
		close(a.finished)
	}()
	for {
		var f desktopFrame
		if err := a.ws.ReadJSON(&f); err != nil {
			if a.closed.Load() {
				a.waitErr = nil
				return
			}
			a.waitErr = err
			return
		}
		if f.Type == "ping" || f.Type == "pong" {
			continue
		}
		if err := writeDesktopFrame(a.pw, f); err != nil {
			if !a.closed.Load() {
				a.waitErr = err
			}
			return
		}
		if f.Exited {
			a.waitErr = nil
			return
		}
	}
}

func (a *Attachment) writeLoop() {
	for {
		select {
		case <-a.done:
			_ = a.ws.WriteControl(websocket.CloseMessage, websocket.FormatCloseMessage(websocket.CloseNormalClosure, ""), time.Now().Add(250*time.Millisecond))
			_ = a.ws.Close()
			return
		case chunk := <-a.input:
			_ = a.ws.SetWriteDeadline(time.Now().Add(10 * time.Second))
			if err := a.ws.WriteMessage(websocket.BinaryMessage, chunk); err != nil {
				a.signalDone()
				_ = a.ws.Close()
				return
			}
		}
	}
}

func (a *Attachment) Read(b []byte) (int, error) {
	return a.pr.Read(b)
}

func (a *Attachment) Write(data []byte) (int, error) {
	const chunkSize = 24 << 10
	total := 0
	for len(data) > 0 {
		n := min(len(data), chunkSize)
		chunk := bytes.Clone(data[:n])
		select {
		case <-a.done:
			return total, io.ErrClosedPipe
		case a.input <- chunk:
		}
		data = data[n:]
		total += n
	}
	return total, nil
}

func (a *Attachment) Resize(size ptyio.Size) error {
	if a.closed.Load() {
		return io.ErrClosedPipe
	}
	rctx, cancel := context.WithTimeout(a.ctx, 5*time.Second)
	defer cancel()
	return a.client.ResizeSession(rctx, a.id, size)
}

func (a *Attachment) PID() int { return 0 }

func (a *Attachment) Close() error {
	a.closed.Store(true)
	a.signalDone()
	_ = a.ws.Close()
	_ = a.pw.Close()
	_ = a.pr.Close()
	return nil
}

func (a *Attachment) Wait() error {
	<-a.finished
	return a.waitErr
}
