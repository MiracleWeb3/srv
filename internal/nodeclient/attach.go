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
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/ptyio"
)

type desktopFrame struct {
	Type      string   `json:"type,omitempty"`
	Seq       uint64   `json:"seq,omitempty"`
	Snapshot  bool     `json:"snapshot,omitempty"`
	History   []string `json:"history,omitempty"`
	Data      string   `json:"data"`
	Clipboard string   `json:"clipboard,omitempty"`
	Cols      int      `json:"cols"`
	Rows      int      `json:"rows"`
	Exited    bool     `json:"exited"`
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
	if f.Clipboard != "" {
		prefix.WriteString(clipboard.OSC52(f.Clipboard))
	}
	_, err := io.WriteString(out, prefix.String())
	return err
}

// Attachment streams a remote session directly over WebSocket without spawning
// an SSH subprocess. It satisfies workspace.paneProcess and transparently
// reconnects on transient network drops (e.g. close 1006 / unexpected EOF / 5xx).
type Attachment struct {
	client    *Client
	id        string
	endpoint  string
	wsMu      sync.Mutex
	ws        *websocket.Conn
	lastSize  ptyio.Size
	pr        *os.File
	pw        *os.File
	ctx       context.Context
	cancel    context.CancelFunc
	input     chan []byte
	done      chan struct{}
	finished  chan struct{}
	stopOnce  sync.Once
	closed    atomic.Bool
	connected atomic.Bool
	waitErr   error
}

const (
	wsReadTimeout  = 45 * time.Second
	wsWriteTimeout = 15 * time.Second
	wsPingInterval = 15 * time.Second
	wsBackoffMin   = 250 * time.Millisecond
	wsBackoffMax   = 5 * time.Second
)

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
		Proxy:             http.ProxyFromEnvironment,
		HandshakeTimeout:  10 * time.Second,
		EnableCompression: true,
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

func (c *Client) dialWS(ctx context.Context, wsEndpoint string) (*websocket.Conn, int, string, error) {
	headers := http.Header{
		"Authorization": []string{c.authHeader()},
	}
	ws, resp, err := c.wsDialer().DialContext(ctx, wsEndpoint, headers)
	if err != nil {
		if resp != nil {
			status := resp.Status
			code := resp.StatusCode
			_ = resp.Body.Close()
			return nil, code, status, err
		}
		return nil, 0, "", err
	}
	return ws, http.StatusSwitchingProtocols, "", nil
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
	dialCtx, dialCancel := context.WithTimeout(context.Background(), 10*time.Second)
	ws, code, status, err := c.dialWS(dialCtx, wsEndpoint)
	dialCancel()
	if err != nil {
		if code != 0 {
			return nil, fmt.Errorf("сессия %s: %s", id, status)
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
		endpoint: wsEndpoint,
		ws:       ws,
		lastSize: size,
		pr:       pr,
		pw:       pw,
		ctx:      ctx,
		cancel:   cancel,
		input:    make(chan []byte, 64),
		done:     make(chan struct{}),
		finished: make(chan struct{}),
	}
	a.connected.Store(true)
	go a.run(ws)
	return a, nil
}

func (a *Attachment) signalDone() {
	a.stopOnce.Do(func() {
		a.cancel()
		close(a.done)
	})
}

func (a *Attachment) setWS(ws *websocket.Conn) {
	a.wsMu.Lock()
	a.ws = ws
	a.wsMu.Unlock()
	a.connected.Store(ws != nil)
}

func (a *Attachment) closeCurrentWS() {
	a.wsMu.Lock()
	ws := a.ws
	a.ws = nil
	a.wsMu.Unlock()
	a.connected.Store(false)
	if ws != nil {
		_ = ws.WriteControl(websocket.CloseMessage, websocket.FormatCloseMessage(websocket.CloseNormalClosure, ""), time.Now().Add(250*time.Millisecond))
		_ = ws.Close()
	}
}

func (a *Attachment) run(initial *websocket.Conn) {
	defer func() {
		a.signalDone()
		a.closeCurrentWS()
		_ = a.pw.Close()
		close(a.finished)
	}()

	ws := initial
	for {
		exited, pipeErr := a.pumpConn(ws)
		a.setWS(nil)
		_ = ws.Close()

		if a.closed.Load() || exited {
			a.waitErr = nil
			return
		}
		if pipeErr != nil {
			a.waitErr = pipeErr
			return
		}

		// Transient WS drop (e.g. close 1006 / network lag / gateway restart):
		// transparently reconnect with exponential backoff while keeping the pane alive.
		next, err := a.reconnectLoop()
		if err != nil {
			a.waitErr = err
			return
		}
		if next == nil {
			a.waitErr = nil
			return
		}
		ws = next
		a.setWS(ws)
	}
}

func (a *Attachment) pumpConn(ws *websocket.Conn) (exited bool, pipeErr error) {
	_ = ws.SetReadDeadline(time.Now().Add(wsReadTimeout))
	ws.SetPongHandler(func(string) error {
		return ws.SetReadDeadline(time.Now().Add(wsReadTimeout))
	})
	ws.SetPingHandler(func(appData string) error {
		_ = ws.SetReadDeadline(time.Now().Add(wsReadTimeout))
		return ws.WriteControl(websocket.PongMessage, []byte(appData), time.Now().Add(wsWriteTimeout))
	})

	connDone := make(chan struct{})
	writerExited := make(chan struct{})
	acks := make(chan uint64, 1)
	go func() {
		defer close(writerExited)
		a.writeConn(ws, connDone, acks)
	}()
	defer func() {
		close(connDone)
		<-writerExited
	}()

	for {
		var f desktopFrame
		if err := ws.ReadJSON(&f); err != nil {
			return false, nil
		}
		_ = ws.SetReadDeadline(time.Now().Add(wsReadTimeout))
		if f.Type == "ping" || f.Type == "pong" {
			continue
		}
		if err := writeDesktopFrame(a.pw, f); err != nil {
			return false, err
		}
		if f.Seq > 0 {
			select {
			case acks <- f.Seq:
			default:
				select {
				case <-acks:
				default:
				}
				select {
				case acks <- f.Seq:
				default:
				}
			}
		}
		if f.Exited {
			return true, nil
		}
	}
}

func (a *Attachment) writeConn(ws *websocket.Conn, connDone <-chan struct{}, acks <-chan uint64) {
	ping := time.NewTicker(wsPingInterval)
	defer ping.Stop()
	for {
		select {
		case <-a.done:
			_ = ws.WriteControl(websocket.CloseMessage, websocket.FormatCloseMessage(websocket.CloseNormalClosure, ""), time.Now().Add(250*time.Millisecond))
			_ = ws.Close()
			return
		case <-connDone:
			return
		case <-ping.C:
			if err := ws.WriteControl(websocket.PingMessage, nil, time.Now().Add(wsWriteTimeout)); err != nil {
				_ = ws.Close()
				return
			}
		case seq := <-acks:
			_ = ws.SetWriteDeadline(time.Now().Add(wsWriteTimeout))
			msg := struct {
				Type string `json:"type"`
				Text string `json:"text"`
			}{Type: "ack", Text: strconv.FormatUint(seq, 10)}
			if err := ws.WriteJSON(msg); err != nil {
				_ = ws.Close()
				return
			}
		case chunk := <-a.input:
			for len(chunk) < 24<<10 {
				select {
				case more := <-a.input:
					chunk = append(chunk, more...)
				default:
					goto sendChunk
				}
			}
		sendChunk:
			_ = ws.SetWriteDeadline(time.Now().Add(wsWriteTimeout))
			if err := ws.WriteMessage(websocket.BinaryMessage, chunk); err != nil {
				_ = ws.Close()
				return
			}
		}
	}
}

func (a *Attachment) reconnectLoop() (*websocket.Conn, error) {
	backoff := wsBackoffMin
	for {
		timer := time.NewTimer(backoff)
		select {
		case <-a.done:
			timer.Stop()
			return nil, nil
		case <-timer.C:
		}

		dialCtx, cancel := context.WithTimeout(a.ctx, 10*time.Second)
		ws, code, status, err := a.client.dialWS(dialCtx, a.endpoint)
		cancel()
		if err == nil {
			a.wsMu.Lock()
			size := a.lastSize
			a.wsMu.Unlock()
			if size.Cols > 0 && size.Rows > 0 {
				rctx, rcancel := context.WithTimeout(a.ctx, 3*time.Second)
				_ = a.client.ResizeSession(rctx, a.id, size)
				rcancel()
			}
			return ws, nil
		}
		if a.closed.Load() || a.ctx.Err() != nil {
			return nil, nil
		}
		switch code {
		case http.StatusUnauthorized, http.StatusForbidden:
			return nil, fmt.Errorf("сессия %s: %s", a.id, status)
		case http.StatusNotFound:
			return nil, nil
		}
		backoff = min(wsBackoffMax, backoff*2)
	}
}

func (a *Attachment) Read(b []byte) (int, error) {
	return a.pr.Read(b)
}

func (a *Attachment) Write(data []byte) (int, error) {
	if a.closed.Load() {
		return 0, io.ErrClosedPipe
	}
	if !a.connected.Load() {
		// Drop keystrokes while reconnecting rather than returning an error (which
		// would permanently stop the pane's input pump) or replaying stale input later.
		return len(data), nil
	}
	const chunkSize = 24 << 10
	total := 0
	for len(data) > 0 {
		n := min(len(data), chunkSize)
		chunk := bytes.Clone(data[:n])
		select {
		case <-a.done:
			return total, io.ErrClosedPipe
		case a.input <- chunk:
		default:
			// Never block forever if connection dropped right after the check.
			if !a.connected.Load() {
				return len(data) + total, nil
			}
			select {
			case <-a.done:
				return total, io.ErrClosedPipe
			case a.input <- chunk:
			}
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
	a.wsMu.Lock()
	a.lastSize = size
	a.wsMu.Unlock()
	rctx, cancel := context.WithTimeout(a.ctx, 5*time.Second)
	defer cancel()
	return a.client.ResizeSession(rctx, a.id, size)
}

func (a *Attachment) PID() int { return 0 }

func (a *Attachment) Close() error {
	a.closed.Store(true)
	a.signalDone()
	a.closeCurrentWS()
	_ = a.pw.Close()
	_ = a.pr.Close()
	return nil
}

func (a *Attachment) Wait() error {
	<-a.finished
	return a.waitErr
}
