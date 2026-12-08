//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"github.com/charmbracelet/x/term"
	"github.com/gorilla/websocket"
	"io"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"srv.local/launcher/internal/config"
	"strings"
	"sync/atomic"
	"syscall"
	"time"
)

func dialLocal(ctx context.Context, _, _ string) (net.Conn, error) {
	return (&net.Dialer{Timeout: 3 * time.Second}).DialContext(ctx, "unix", socketPath())
}

// CheckLocal checks the private control socket without reading terminal output.
func CheckLocal(ctx context.Context) error {
	transport := &http.Transport{DialContext: dialLocal}
	defer transport.CloseIdleConnections()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://unix/api/sessions", nil)
	if err != nil {
		return err
	}
	res, err := (&http.Client{Transport: transport}).Do(req)
	if err != nil {
		return err
	}
	res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return fmt.Errorf("srv web: HTTP %d", res.StatusCode)
	}
	return nil
}

type localHTTPError struct {
	code   int
	status string
	body   string
}

func (e *localHTTPError) Error() string { return e.status + ": " + e.body }

func localCall(method, path string, body any, out any) error {
	var b bytes.Buffer
	if body != nil {
		if e := json.NewEncoder(&b).Encode(body); e != nil {
			return e
		}
	}
	req, e := http.NewRequest(method, "http://unix/api/"+path, &b)
	if e != nil {
		return e
	}
	req.Header.Set("Content-Type", "application/json")
	tr := &http.Transport{DialContext: dialLocal}
	defer tr.CloseIdleConnections()
	client := http.Client{Transport: tr, Timeout: 15 * time.Second}
	res, e := client.Do(req)
	if e != nil {
		return e
	}
	defer res.Body.Close()
	if res.StatusCode >= 300 {
		data, _ := io.ReadAll(io.LimitReader(res.Body, 512))
		return &localHTTPError{res.StatusCode, res.Status, strings.TrimSpace(string(data))}
	}
	if out != nil {
		return json.NewDecoder(res.Body).Decode(out)
	}
	return nil
}

var sessionID = regexp.MustCompile(`^[a-f0-9]{32}$`)

func Run(args []string) error {
	if len(args) > 0 {
		switch args[0] {
		case "qr":
			cfg, err := loadSettings()
			if err != nil {
				return err
			}
			return printAccessQR(cfg)
		case "setup":
			return setup(args[1:])
		case "apply-proxy":
			if len(args) == 3 {
				return applyProxy(args[1], args[2])
			}
			return errors.New("specify domain and loopback address")
		case "pair":
			if len(args) != 1 {
				return errors.New("srv web pair")
			}
			var address string
			if err := localCall("POST", "pair", nil, &address); err != nil {
				return err
			}
			fmt.Println(address)
			return nil
		case "sync-tools":
			if len(args) != 1 {
				return errors.New("srv web sync-tools")
			}
			return syncSharedTools(context.Background(), true)
		case "ls":
			var rows []Info
			if e := localCall("GET", "sessions", nil, &rows); e != nil {
				return e
			}
			return json.NewEncoder(os.Stdout).Encode(rows)
		case "new":
			f := flag.NewFlagSet("srv web new", flag.ContinueOnError)
			l := Launch{}
			f.StringVar(&l.Host, "host", "local", "server")
			f.StringVar(&l.Dir, "dir", "~", "directory")
			f.StringVar(&l.Agent, "agent", "claude", "agent")
			f.StringVar(&l.Name, "name", "", "session name")
			attach := f.Bool("attach", false, "attach in this terminal")
			if e := f.Parse(args[1:]); e != nil {
				return e
			}
			if *attach {
				l.Cols, l.Rows, _ = term.GetSize(os.Stdout.Fd())
				l.Cols = max(20, min(240, l.Cols))
				l.Rows = max(6, min(80, l.Rows))
			}
			var s Info
			if e := localCall("POST", "sessions", l, &s); e != nil {
				return e
			}
			if *attach {
				return attachSession(s.ID)
			}
			fmt.Println(s.ID)
			return nil
		case "attach", "close":
			if len(args) != 2 || !sessionID.MatchString(args[1]) {
				return errors.New("session ID from srv web ls is required")
			}
			if args[0] == "attach" {
				return attachSession(args[1])
			}
			return localCall("POST", "sessions/"+args[1]+"/close", nil, nil)
		case "rename":
			if len(args) < 2 || !sessionID.MatchString(args[1]) {
				return errors.New("usage: srv web rename ID [name]")
			}
			name := strings.TrimSpace(strings.Join(args[2:], " "))
			return localCall("POST", "sessions/"+args[1]+"/name", map[string]string{"name": name}, nil)
		}
	}
	f := flag.NewFlagSet("srv web", flag.ContinueOnError)
	listen := f.String("listen", "", "loopback address")
	var zone zones
	f.StringVar(&zone.workerSocket, "worker-socket", "", "Unix socket of shared PTYs for gateway")
	f.StringVar(&zone.upstream, "upstream", "", "Unix socket of shared PTY worker")
	f.StringVar(&zone.ownerUpstream, "owner-upstream", "", "Unix socket of personal PTYs")
	f.StringVar(&zone.adminSocket, "admin-socket", "", "Unix socket for worker provisioning")
	f.StringVar(&zone.adminUpstream, "admin-upstream", "", "Unix socket of worker admin daemon")
	f.StringVar(&zone.browserSocket, "browser-socket", "", "Unix socket for standalone owner CDP browser daemon")
	f.StringVar(&zone.browserUpstream, "browser-upstream", "", "Unix socket of owner CDP browser daemon")
	f.BoolVar(&zone.personal, "personal", false, "personal worker")

	if e := f.Parse(args); e != nil {
		return e
	}
	if f.NArg() != 0 {
		return errors.New("srv web [setup | new | ls | attach | close]")
	}
	if zone.browserSocket != "" {
		ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
		defer stop()
		return serveBrowserSocket(ctx, zone.browserSocket)
	}
	if zone.upstream == "" && zone.ownerUpstream == "" {
		loadLoginPaths()
	}
	cfg, e := loadSettings()
	if e != nil {
		if zone.workerSocket != "" && os.IsNotExist(e) {
			cfg = settings{
				Domain:  "worker.local",
				Path:    "000000000000",
				Key:     strings.Repeat("a", 32),
				Signing: strings.Repeat("b", 32),
				Listen:  "127.0.0.1:18787",
			}
		} else {
			return fmt.Errorf("srv web setup: %w", e)
		}
	}
	if *listen != "" {
		cfg.Listen = *listen
	}
	if e = cfg.validate(); e != nil {
		return e
	}
	projects, e := config.Load(config.DefaultPath())
	if e != nil && !os.IsNotExist(e) {
		return e
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if zone == (zones{}) {
		var daemon bool
		if localCall(http.MethodGet, "session-daemon", nil, &daemon) == nil && daemon {
			zone.sessionUpstream = socketPath()
		}
	}
	return serveZone(ctx, cfg, newHub(projects), zone)
}

func serve(ctx context.Context, c settings, h *hub) error {
	return serveZone(ctx, c, h, zones{})
}
func serveZone(ctx context.Context, c settings, h *hub, z zones) error {
	modes := 0
	for _, v := range []string{z.upstream, z.workerSocket} {
		if v != "" {
			modes++
		}
	}
	if modes > 1 || z.personal && z.workerSocket == "" || (z.adminSocket != "" && z.adminSocket == z.workerSocket) {
		return errors.New("incompatible workspace modes")
	}
	if (c.TeamKey != "" && (z.ownerUpstream == "" || z.upstream == "" || z.upstream == z.ownerUpstream)) ||
		(z.ownerUpstream != "" && z.upstream != "" && z.upstream == z.ownerUpstream) {
		return errors.New("shared socket and team_key are required")
	}
	var grants *GrantStore
	if z.workerSocket == "" && !z.localOnly {
		var err error
		grants, err = NewGrantStore(grantsPath())
		if err != nil {
			return err
		}
	}
	var ln net.Listener
	var e error
	if !z.localOnly {
		if e := loopback(c.Listen); e != nil {
			return e
		}
		if z.workerSocket != "" {
			ln, e = openUnixEndpoint(z.workerSocket, 0660)
		} else {
			ln, e = net.Listen("tcp", c.Listen)
		}
		if e != nil {
			return e
		}
		defer ln.Close()
	}
	p := socketPath()
	lockName := "service.lock"
	if z.sessionUpstream != "" {
		p = filepath.Join(filepath.Dir(p), "web.sock")
		lockName = "web.lock"
	}
	dir := filepath.Dir(p)
	if e = os.MkdirAll(dir, 0700); e != nil {
		return e
	}
	st, e := os.Lstat(dir)
	if e != nil || !st.IsDir() || st.Mode().Perm() != 0700 {
		return fmt.Errorf("%s requires 0700 permissions", dir)
	}
	lock, e := os.OpenFile(filepath.Join(dir, lockName), os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lock.Close()
	if e = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); e != nil {
		return errors.New("srv web is already running")
	}
	if st, e := os.Lstat(p); e == nil {
		if st.Mode()&os.ModeSocket == 0 {
			return fmt.Errorf("%s is in use", p)
		}
		if e = os.Remove(p); e != nil {
			return e
		}
	} else if !os.IsNotExist(e) {
		return e
	}
	sock, e := net.Listen("unix", p)
	if e != nil {
		return e
	}
	defer sock.Close()
	if e = os.Chmod(p, 0700); e != nil {
		return e
	}
	events := newEventHub()
	h.mu.Lock()
	h.onChange = events.notify
	h.mu.Unlock()
	var current atomic.Pointer[server]
	makeServer := func(c settings) *server {
		s := &server{cfg: c, h: h, grants: grants, events: events, failures: map[string]attempt{}, retire: make(chan struct{}), personal: z.personal, worker: z.workerSocket != ""}
		if z.upstream != "" {
			s.proxy = workerProxy(z.upstream)
		} else if z.sessionUpstream != "" {
			s.proxy = workerProxy(z.sessionUpstream)
		}
		if z.ownerUpstream != "" {
			s.ownerProxy = workerProxy(z.ownerUpstream)
		}
		if z.adminUpstream != "" {
			s.adminClient = newAdminClient(z.adminUpstream)
		}
		if z.browserUpstream != "" {
			s.browserProxy = workerProxy(z.browserUpstream)
		}
		return s
	}
	current.Store(makeServer(c))
	reload := make(chan chan error)
	api := func(private bool) *http.Server {
		handler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if private && r.URL.Path == "/api/desktop-session" && r.Method == http.MethodPost &&
				z.upstream == "" && z.sessionUpstream == "" && z.ownerUpstream == "" {
				var request desktopLaunch
				if !decode(w, r, &request) {
					return
				}
				sess, err := h.startSession(request.Launch, &request)
				if err != nil {
					http.Error(w, err.Error(), http.StatusBadRequest)
					return
				}
				jsonOut(w, sess.status())
				return
			}
			if private && z.localOnly && r.URL.Path == "/api/session-daemon" && r.Method == http.MethodGet {
				jsonOut(w, true)
				return
			}
			if private && r.URL.Path == "/api/reload" && r.Method == "POST" {
				done := make(chan error, 1)
				select {
				case reload <- done:
				case <-ctx.Done():
					return
				}
				select {
				case err := <-done:
					if err != nil {
						http.Error(w, err.Error(), 409)
					} else {
						w.WriteHeader(204)
					}
				case <-ctx.Done():
				}
				return
			}
			if !private && z.workerSocket != "" {
				if r.URL.Path == "/api/catalog" || r.URL.Path == "/api/dirs" || r.URL.Path == "/api/files" || strings.HasPrefix(r.URL.Path, "/api/files/") || r.URL.Path == "/api/browser" || strings.HasPrefix(r.URL.Path, "/api/browser/") || r.URL.Path == "/api/system/stats" || r.URL.Path == "/api/sessions" || r.URL.Path == "/api/visible-sessions" || strings.HasPrefix(r.URL.Path, "/api/sessions/") || strings.HasPrefix(r.URL.Path, "/api/session-access/") {
					v := workerViewer(r)
					r = withViewer(r, v)
					if !z.personal && v.role == "owner" && r.Header.Get("X-Srv-Share") == "1" {
						r = r.WithContext(context.WithValue(r.Context(), releaseToTeamKey{}, true))
					}
					current.Load().handler(true).ServeHTTP(w, r)
				} else {
					missing(w)
				}
				return
			}
			current.Load().handler(private).ServeHTTP(w, r)
		})
		return &http.Server{Handler: handler, ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 45 * time.Second, WriteTimeout: 60 * time.Second, IdleTimeout: 90 * time.Second, MaxHeaderBytes: 16 << 10}
	}
	var adminLn net.Listener
	if z.adminSocket != "" {
		adminLn, e = openUnixEndpoint(z.adminSocket, 0660)
		if e != nil {
			return e
		}
		defer adminLn.Close()
	}
	errc := make(chan error, 3)
	start := func(srv *http.Server, l net.Listener) {
		go func() {
			if err := srv.Serve(l); err != http.ErrServerClosed {
				errc <- err
			}
		}()
	}
	public, local := api(false), api(true)
	var adminSrv *http.Server
	if adminLn != nil {
		adminSrv = &http.Server{
			Handler:           adminHandler(newLinuxProvisioner()),
			ReadHeaderTimeout: 5 * time.Second,
			ReadTimeout:       30 * time.Second,
			WriteTimeout:      60 * time.Second,
			IdleTimeout:       90 * time.Second,
			MaxHeaderBytes:    16 << 10,
		}
		start(adminSrv, adminLn)
	}
	if ln != nil {
		start(public, ln)
		fmt.Fprintf(os.Stderr, "srv web · %s\n", ln.Addr())
	}
	start(local, sock)
run:
	for {
		select {
		case <-ctx.Done():
			break run
		case e = <-errc:
			break run
		case reply := <-reload:
			if z.localOnly {
				reply <- errors.New("restart the web gateway to apply settings")
				continue
			}
			next, err := loadSettings()
			if err == nil && next.TeamKey != "" && (z.ownerUpstream == "" || z.upstream == "") {
				err = errors.New("access mode changed: gateway restart required")
			}
			if err == nil && next != current.Load().cfg {
				if z.workerSocket == "" && next.Listen != current.Load().cfg.Listen {
					var listener net.Listener
					if listener, err = net.Listen("tcp", next.Listen); err == nil {
						old := public
						public = api(false)
						start(public, listener)
						old.Close()
					}
				}
				if err == nil {
					old := current.Swap(makeServer(next))
					close(old.retire)
				}
			}
			reply <- err
		}
	}
	close(current.Load().retire)
	if adminSrv != nil {
		adminSrv.Close()
	}
	public.Close()
	local.Close()
	for _, info := range h.list() {
		h.remove(info.ID)
	}
	return e
}

func attachSession(id string) error {
	d := websocket.Dialer{NetDialContext: dialLocal, HandshakeTimeout: 4 * time.Second}
	conn, res, e := d.Dial("ws://unix/api/sessions/"+id+"/stream", nil)
	if e != nil {
		if res != nil {
			res.Body.Close()
		}
		return e
	}
	defer conn.Close()
	fd := os.Stdin.Fd()
	if term.IsTerminal(fd) {
		state, e := term.MakeRaw(fd)
		if e != nil {
			return e
		}
		defer term.Restore(fd, state)
	}
	fmt.Print("\x1b[?1049h\x1b[>0u")
	defer fmt.Print("\x1b[<u\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l")
	ctx, cancel := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGHUP)
	defer cancel()
	go func() { <-ctx.Done(); conn.Close() }()
	go func() {
		b := make([]byte, 4096)
		for {
			n, e := os.Stdin.Read(b)
			if n > 0 {
				// Ctrl+] detaches this viewer. The server owns the child and its PTY.
				if bytes.IndexByte(b[:n], 29) >= 0 {
					cancel()
					return
				}
				if e = conn.WriteMessage(websocket.BinaryMessage, b[:n]); e != nil {
					return
				}
			}
			if e != nil {
				cancel()
				return
			}
		}
	}()
	for {
		var f frame
		if e = conn.ReadJSON(&f); e != nil {
			if ctx.Err() != nil {
				return nil
			}
			return e
		}
		if _, e = io.WriteString(os.Stdout, f.Data); e != nil {
			return e
		}
		if f.Exited {
			return nil
		}
	}
}
