//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gorilla/websocket"
)

type BrowserTab struct {
	ID     string `json:"id"`
	Title  string `json:"title"`
	URL    string `json:"url"`
	Active bool   `json:"active"`
	wsURL  string
}

type BrowserStatus struct {
	Running     bool         `json:"running"`
	Port        int          `json:"port,omitempty"`
	ActiveTabID string       `json:"active_tab_id,omitempty"`
	Tabs        []BrowserTab `json:"tabs"`
	Error       string       `json:"error,omitempty"`
}

type browserManager struct {
	mu      sync.Mutex
	cmd     *exec.Cmd
	port    int
	wsPath  string
	dataDir string
	client  *http.Client
}

var defaultBrowser = newBrowserManager()

func newBrowserManager() *browserManager {
	return &browserManager{
		client: &http.Client{Timeout: 3 * time.Second},
	}
}

func browserHomeDir() string {
	if h, err := os.UserHomeDir(); err == nil && h != "" {
		return h
	}
	return "/root"
}

func findChromeBinary() string {
	if env := strings.TrimSpace(os.Getenv("SRV_CHROME_BIN")); env != "" {
		if st, err := os.Stat(env); err == nil && !st.IsDir() {
			return env
		}
	}
	for _, name := range []string{"google-chrome", "google-chrome-stable", "chromium", "chromium-browser"} {
		if p, err := exec.LookPath(name); err == nil && p != "" {
			return p
		}
	}
	for _, p := range []string{"/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"} {
		if st, err := os.Stat(p); err == nil && !st.IsDir() {
			return p
		}
	}
	return ""
}

func parseDevToolsActivePort(raw []byte) (int, string, bool) {
	lines := strings.Split(strings.ReplaceAll(string(raw), "\r\n", "\n"), "\n")
	var clean []string
	for _, l := range lines {
		l = strings.TrimSpace(l)
		if l != "" {
			clean = append(clean, l)
		}
	}
	if len(clean) < 2 {
		return 0, "", false
	}
	port, err := strconv.Atoi(clean[0])
	if err != nil || port <= 0 || port > 65535 || !strings.HasPrefix(clean[1], "/") {
		return 0, "", false
	}
	return port, clean[1], true
}

func (m *browserManager) probeCDP(port int) bool {
	if port <= 0 {
		return false
	}
	resp, err := m.client.Get(fmt.Sprintf("http://127.0.0.1:%d/json/version", port))
	if err != nil {
		return false
	}
	defer resp.Body.Close()
	return resp.StatusCode == http.StatusOK
}

// syncChromeAutoConnect mirrors DevToolsActivePort into ~/.config/google-chrome so
// chrome-devtools-mcp --autoConnect (used by agy /browser) attaches to this exact Chrome.
func syncChromeAutoConnect(home string, port int, wsPath string) {
	if home == "" || port <= 0 || wsPath == "" {
		return
	}
	chromeDir := filepath.Join(home, ".config", "google-chrome")
	if err := os.MkdirAll(chromeDir, 0700); err != nil {
		return
	}
	// Do not overwrite an already live non-SRV desktop Chrome session holding SingletonLock.
	lockPath := filepath.Join(chromeDir, "SingletonLock")
	if target, err := os.Readlink(lockPath); err == nil {
		if _, pidStr, ok := strings.Cut(target, "-"); ok {
			if pid, perr := strconv.Atoi(strings.TrimSpace(pidStr)); perr == nil && pid > 0 {
				alive := runtime.GOOS != "linux"
				if runtime.GOOS == "linux" {
					_, serr := os.Stat(fmt.Sprintf("/proc/%d", pid))
					alive = serr == nil
				}
				if alive {
					if raw, rerr := os.ReadFile(filepath.Join(chromeDir, "DevToolsActivePort")); rerr == nil {
						if existingPort, _, ok := parseDevToolsActivePort(raw); ok && existingPort != port {
							return
						}
					}
				} else {
					_ = os.Remove(lockPath)
				}
			}
		}
	}
	payload := fmt.Sprintf("%d\n%s\n", port, wsPath)
	tmp := filepath.Join(chromeDir, ".DevToolsActivePort.srv.tmp")
	if err := os.WriteFile(tmp, []byte(payload), 0600); err == nil {
		_ = os.Rename(tmp, filepath.Join(chromeDir, "DevToolsActivePort"))
	}
}

func (m *browserManager) discoverRunningLocked(home string) (int, string, bool) {
	if m.port > 0 && m.probeCDP(m.port) {
		return m.port, m.wsPath, true
	}
	candidates := []string{
		filepath.Join(home, ".config", "srv-chrome", "DevToolsActivePort"),
		filepath.Join(home, ".config", "google-chrome", "DevToolsActivePort"),
	}
	for _, p := range candidates {
		raw, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		port, wsPath, ok := parseDevToolsActivePort(raw)
		if ok && m.probeCDP(port) {
			m.port = port
			m.wsPath = wsPath
			return port, wsPath, true
		}
	}
	return 0, "", false
}

func (m *browserManager) ensureRunning() (int, error) {
	m.mu.Lock()
	defer m.mu.Unlock()

	home := browserHomeDir()
	if port, wsPath, ok := m.discoverRunningLocked(home); ok {
		syncChromeAutoConnect(home, port, wsPath)
		return port, nil
	}

	bin := findChromeBinary()
	if bin == "" {
		return 0, errors.New("Google Chrome / Chromium is not installed on this server")
	}

	dataDir := filepath.Join(home, ".config", "srv-chrome")
	if err := os.MkdirAll(dataDir, 0700); err != nil {
		return 0, fmt.Errorf("create chrome profile dir: %w", err)
	}
	portFile := filepath.Join(dataDir, "DevToolsActivePort")
	_ = os.Remove(portFile)

	args := []string{
		"--headless=new",
		"--remote-debugging-port=0",
		"--remote-debugging-address=127.0.0.1",
		"--user-data-dir=" + dataDir,
		"--no-first-run",
		"--no-default-browser-check",
		"--password-store=basic",
		"--disable-dev-shm-usage",
		"--disable-backgrounding-occluded-windows",
		"--disable-renderer-backgrounding",
		"--window-size=1440,900",
	}
	if os.Geteuid() == 0 {
		args = append(args, "--no-sandbox")
	}
	args = append(args, "about:blank")

	cmd := exec.Command(bin, args...)
	cmd.Env = append(os.Environ(), "HOME="+home)
	cmd.Stdout = io.Discard
	cmd.Stderr = io.Discard
	if err := cmd.Start(); err != nil {
		return 0, fmt.Errorf("start chrome: %w", err)
	}
	m.cmd = cmd
	m.dataDir = dataDir
	go func(c *exec.Cmd) { _ = c.Wait() }(cmd)

	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		if raw, err := os.ReadFile(portFile); err == nil {
			if port, wsPath, ok := parseDevToolsActivePort(raw); ok && m.probeCDP(port) {
				m.port = port
				m.wsPath = wsPath
				syncChromeAutoConnect(home, port, wsPath)
				return port, nil
			}
		}
		time.Sleep(100 * time.Millisecond)
	}
	_ = cmd.Process.Kill()
	return 0, errors.New("timed out waiting for Chrome DevTools endpoint")
}

type cdpTarget struct {
	ID                   string `json:"id"`
	Type                 string `json:"type"`
	Title                string `json:"title"`
	URL                  string `json:"url"`
	WebSocketDebuggerURL string `json:"webSocketDebuggerUrl"`
}

func filterPageTargets(targets []cdpTarget) []BrowserTab {
	out := make([]BrowserTab, 0, len(targets))
	for _, t := range targets {
		if t.Type != "page" || t.ID == "" {
			continue
		}
		if strings.HasPrefix(t.URL, "devtools://") || strings.HasPrefix(t.URL, "chrome://omnibox-popup") {
			continue
		}
		title := strings.TrimSpace(t.Title)
		if title == "" {
			title = t.URL
		}
		if title == "" {
			title = "New Tab"
		}
		out = append(out, BrowserTab{
			ID:    t.ID,
			Title: title,
			URL:   t.URL,
			wsURL: t.WebSocketDebuggerURL,
		})
	}
	return out
}

func (m *browserManager) listTabs(port int) ([]BrowserTab, error) {
	resp, err := m.client.Get(fmt.Sprintf("http://127.0.0.1:%d/json/list", port))
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("cdp /json/list status %d", resp.StatusCode)
	}
	var raw []cdpTarget
	if err := json.NewDecoder(resp.Body).Decode(&raw); err != nil {
		return nil, err
	}
	return filterPageTargets(raw), nil
}

func normalizeBrowserURL(raw string) string {
	u := strings.TrimSpace(raw)
	if u == "" {
		return "about:blank"
	}
	if strings.Contains(u, "://") || strings.HasPrefix(u, "about:") || strings.HasPrefix(u, "chrome:") {
		return u
	}
	if strings.HasPrefix(u, "localhost") || strings.HasPrefix(u, "127.0.0.1") || strings.HasPrefix(u, "[::1]") {
		return "http://" + u
	}
	if strings.Contains(u, ".") && !strings.ContainsAny(u, " \t\n") {
		return "https://" + u
	}
	return "https://www.google.com/search?q=" + url.QueryEscape(u)
}

func (m *browserManager) newTab(port int, rawURL string) (BrowserTab, error) {
	target := normalizeBrowserURL(rawURL)
	endpoint := fmt.Sprintf("http://127.0.0.1:%d/json/new?%s", port, url.QueryEscape(target))
	req, err := http.NewRequest(http.MethodPut, endpoint, nil)
	if err != nil {
		return BrowserTab{}, err
	}
	resp, err := m.client.Do(req)
	if err != nil {
		return BrowserTab{}, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		// Older Chrome accepts GET /json/new
		resp2, err2 := m.client.Get(endpoint)
		if err2 != nil {
			return BrowserTab{}, err2
		}
		defer resp2.Body.Close()
		var t cdpTarget
		if err := json.NewDecoder(resp2.Body).Decode(&t); err != nil {
			return BrowserTab{}, err
		}
		return BrowserTab{ID: t.ID, Title: t.Title, URL: t.URL, wsURL: t.WebSocketDebuggerURL}, nil
	}
	var t cdpTarget
	if err := json.NewDecoder(resp.Body).Decode(&t); err != nil {
		return BrowserTab{}, err
	}
	title := strings.TrimSpace(t.Title)
	if title == "" {
		title = t.URL
	}
	return BrowserTab{ID: t.ID, Title: title, URL: t.URL, wsURL: t.WebSocketDebuggerURL}, nil
}

func (m *browserManager) activateTab(port int, tabID string) {
	if tabID == "" {
		return
	}
	resp, err := m.client.Get(fmt.Sprintf("http://127.0.0.1:%d/json/activate/%s", port, url.PathEscape(tabID)))
	if err == nil {
		_ = resp.Body.Close()
	}
}

func (m *browserManager) closeTab(port int, tabID string) {
	if tabID == "" {
		return
	}
	resp, err := m.client.Get(fmt.Sprintf("http://127.0.0.1:%d/json/close/%s", port, url.PathEscape(tabID)))
	if err == nil {
		_ = resp.Body.Close()
	}
}

func (m *browserManager) status(startIfNeeded bool) BrowserStatus {
	var port int
	var err error
	if startIfNeeded {
		port, err = m.ensureRunning()
	} else {
		m.mu.Lock()
		var ok bool
		var wsPath string
		home := browserHomeDir()
		port, wsPath, ok = m.discoverRunningLocked(home)
		if ok {
			syncChromeAutoConnect(home, port, wsPath)
		}
		m.mu.Unlock()
		if !ok {
			return BrowserStatus{Running: false, Tabs: []BrowserTab{}}
		}
	}
	if err != nil {
		return BrowserStatus{Running: false, Tabs: []BrowserTab{}, Error: err.Error()}
	}
	tabs, err := m.listTabs(port)
	if err != nil {
		return BrowserStatus{Running: true, Port: port, Tabs: []BrowserTab{}, Error: err.Error()}
	}
	activeID := ""
	if len(tabs) > 0 {
		tabs[0].Active = true
		activeID = tabs[0].ID
	}
	return BrowserStatus{
		Running:     true,
		Port:        port,
		ActiveTabID: activeID,
		Tabs:        tabs,
	}
}

type browserNavReq struct {
	Action string `json:"action"`
	URL    string `json:"url"`
	TabID  string `json:"tab_id"`
}

func (s *server) handleBrowser(w http.ResponseWriter, r *http.Request, parts []string) {
	sub := ""
	if len(parts) > 1 {
		sub = parts[1]
	}
	switch {
	case (sub == "" || sub == "status") && r.Method == http.MethodGet:
		jsonOut(w, defaultBrowser.status(false))
	case sub == "start" && r.Method == http.MethodPost:
		st := defaultBrowser.status(true)
		if st.Error != "" && !st.Running {
			http.Error(w, st.Error, http.StatusServiceUnavailable)
			return
		}
		jsonOut(w, st)
	case sub == "navigate" && r.Method == http.MethodPost:
		var req browserNavReq
		if !decode(w, r, &req) {
			return
		}
		port, err := defaultBrowser.ensureRunning()
		if err != nil {
			http.Error(w, err.Error(), http.StatusServiceUnavailable)
			return
		}
		switch req.Action {
		case "new":
			if _, err := defaultBrowser.newTab(port, req.URL); err != nil {
				http.Error(w, err.Error(), http.StatusBadGateway)
				return
			}
		case "close":
			defaultBrowser.closeTab(port, req.TabID)
		case "activate":
			defaultBrowser.activateTab(port, req.TabID)
		default:
			tabs, err := defaultBrowser.listTabs(port)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadGateway)
				return
			}
			var target *BrowserTab
			for i := range tabs {
				if req.TabID != "" && tabs[i].ID == req.TabID {
					target = &tabs[i]
					break
				}
			}
			if target == nil && len(tabs) > 0 {
				target = &tabs[0]
			}
			if target == nil {
				if _, err := defaultBrowser.newTab(port, req.URL); err != nil {
					http.Error(w, err.Error(), http.StatusBadGateway)
					return
				}
			} else if target.wsURL != "" && strings.TrimSpace(req.URL) != "" {
				if err := cdpNavigateOnce(r.Context(), target.wsURL, normalizeBrowserURL(req.URL)); err != nil {
					http.Error(w, err.Error(), http.StatusBadGateway)
					return
				}
			}
		}
		jsonOut(w, defaultBrowser.status(false))
	case sub == "stream" && r.Method == http.MethodGet:
		defaultBrowser.serveStreamWS(w, r)
	default:
		missing(w)
	}
}

func cdpNavigateOnce(ctx context.Context, wsURL, targetURL string) error {
	c, _, err := websocket.DefaultDialer.DialContext(ctx, wsURL, nil)
	if err != nil {
		return err
	}
	defer c.Close()
	return c.WriteJSON(map[string]any{
		"id":     1,
		"method": "Page.navigate",
		"params": map[string]any{"url": targetURL},
	})
}

type browserClientMsg struct {
	Type       string  `json:"type"`
	URL        string  `json:"url,omitempty"`
	TabID      string  `json:"tab_id,omitempty"`
	Width      int     `json:"width,omitempty"`
	Height     int     `json:"height,omitempty"`
	Event      string  `json:"event,omitempty"`
	X          float64 `json:"x,omitempty"`
	Y          float64 `json:"y,omitempty"`
	Button     string  `json:"button,omitempty"`
	ClickCount int     `json:"click_count,omitempty"`
	DeltaX     float64 `json:"delta_x,omitempty"`
	DeltaY     float64 `json:"delta_y,omitempty"`
	Modifiers  int     `json:"modifiers,omitempty"`
	Key        string  `json:"key,omitempty"`
	Code       string  `json:"code,omitempty"`
	Text       string  `json:"text,omitempty"`
	VK         int     `json:"vk,omitempty"`
}

type browserStateMsg struct {
	Type        string       `json:"type"`
	Tabs        []BrowserTab `json:"tabs"`
	ActiveTabID string       `json:"active_tab_id"`
	URL         string       `json:"url"`
	Title       string       `json:"title"`
	Width       int          `json:"width"`
	Height      int          `json:"height"`
	Error       string       `json:"error,omitempty"`
}

type cdpEnvelope struct {
	ID     int             `json:"id,omitempty"`
	Method string          `json:"method,omitempty"`
	Params json.RawMessage `json:"params,omitempty"`
	Result json.RawMessage `json:"result,omitempty"`
}

type cdpScreencastFrame struct {
	Data      string `json:"data"`
	SessionID int    `json:"sessionId"`
	Metadata  struct {
		DeviceWidth  float64 `json:"deviceWidth"`
		DeviceHeight float64 `json:"deviceHeight"`
	} `json:"metadata"`
}

func clampViewport(w, h int) (int, int) {
	if w < 320 {
		w = 1280
	}
	if w > 2560 {
		w = 2560
	}
	if h < 240 {
		h = 800
	}
	if h > 1600 {
		h = 1600
	}
	return w, h
}

func (m *browserManager) serveStreamWS(w http.ResponseWriter, r *http.Request) {
	upgrader := websocket.Upgrader{
		CheckOrigin:      func(*http.Request) bool { return true },
		HandshakeTimeout: 5 * time.Second,
	}
	clientConn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer clientConn.Close()

	var clientWriteMu sync.Mutex
	sendText := func(v any) error {
		clientWriteMu.Lock()
		defer clientWriteMu.Unlock()
		_ = clientConn.SetWriteDeadline(time.Now().Add(10 * time.Second))
		return clientConn.WriteJSON(v)
	}
	sendFrame := func(jpeg []byte) error {
		buf := make([]byte, 1+len(jpeg))
		buf[0] = 1
		copy(buf[1:], jpeg)
		clientWriteMu.Lock()
		defer clientWriteMu.Unlock()
		_ = clientConn.SetWriteDeadline(time.Now().Add(10 * time.Second))
		return clientConn.WriteMessage(websocket.BinaryMessage, buf)
	}

	port, err := m.ensureRunning()
	if err != nil {
		_ = sendText(browserStateMsg{Type: "state", Tabs: []BrowserTab{}, Error: err.Error()})
		return
	}

	vw, _ := strconv.Atoi(r.URL.Query().Get("w"))
	vh, _ := strconv.Atoi(r.URL.Query().Get("h"))
	vw, vh = clampViewport(vw, vh)
	wantURL := strings.TrimSpace(r.URL.Query().Get("url"))
	wantTab := strings.TrimSpace(r.URL.Query().Get("tab"))

	tabs, err := m.listTabs(port)
	if err != nil {
		_ = sendText(browserStateMsg{Type: "state", Tabs: []BrowserTab{}, Error: err.Error()})
		return
	}
	if len(tabs) == 0 {
		t, nerr := m.newTab(port, wantURL)
		if nerr != nil {
			_ = sendText(browserStateMsg{Type: "state", Tabs: []BrowserTab{}, Error: nerr.Error()})
			return
		}
		tabs = []BrowserTab{t}
		wantURL = ""
	}

	pickTab := func(list []BrowserTab, preferred string) *BrowserTab {
		if preferred != "" {
			for i := range list {
				if list[i].ID == preferred {
					return &list[i]
				}
			}
		}
		if len(list) > 0 {
			return &list[0]
		}
		return nil
	}

	activeTab := pickTab(tabs, wantTab)
	if activeTab == nil {
		return
	}
	activeID := activeTab.ID

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()

	var cdpMu sync.Mutex
	var cdpConn *websocket.Conn
	var cdpCancel context.CancelFunc
	var cdpSeq int
	var pendingNavBack, pendingNavForward bool
	var navHistoryID int

	sendCDP := func(method string, params map[string]any) int {
		cdpMu.Lock()
		defer cdpMu.Unlock()
		if cdpConn == nil {
			return 0
		}
		cdpSeq++
		id := cdpSeq
		msg := map[string]any{"id": id, "method": method}
		if params != nil {
			msg["params"] = params
		}
		_ = cdpConn.SetWriteDeadline(time.Now().Add(5 * time.Second))
		_ = cdpConn.WriteJSON(msg)
		return id
	}

	startScreencast := func(width, height int) {
		sendCDP("Emulation.setDeviceMetricsOverride", map[string]any{
			"width":             width,
			"height":            height,
			"deviceScaleFactor": 1,
			"mobile":            false,
		})
		sendCDP("Page.stopScreencast", nil)
		sendCDP("Page.startScreencast", map[string]any{
			"format":        "jpeg",
			"quality":       78,
			"maxWidth":      width,
			"maxHeight":     height,
			"everyNthFrame": 1,
		})
	}

	var attachTab func(tab BrowserTab, navURL string) error
	attachTab = func(tab BrowserTab, navURL string) error {
		cdpMu.Lock()
		if cdpCancel != nil {
			cdpCancel()
			cdpCancel = nil
		}
		if cdpConn != nil {
			_ = cdpConn.Close()
			cdpConn = nil
		}
		cdpMu.Unlock()

		if tab.wsURL == "" {
			return errors.New("tab missing CDP websocket URL")
		}
		c, _, derr := websocket.DefaultDialer.DialContext(ctx, tab.wsURL, nil)
		if derr != nil {
			return derr
		}
		c.SetReadLimit(16 << 20)
		tctx, tcancel := context.WithCancel(ctx)

		cdpMu.Lock()
		cdpConn = c
		cdpCancel = tcancel
		activeID = tab.ID
		cdpMu.Unlock()

		m.activateTab(port, tab.ID)
		sendCDP("Page.enable", nil)
		startScreencast(vw, vh)
		if navURL != "" {
			sendCDP("Page.navigate", map[string]any{"url": normalizeBrowserURL(navURL)})
		}

		go func(conn *websocket.Conn, subCtx context.Context) {
			defer conn.Close()
			for {
				_, raw, rerr := conn.ReadMessage()
				if rerr != nil {
					return
				}
				select {
				case <-subCtx.Done():
					return
				default:
				}
				var env cdpEnvelope
				if json.Unmarshal(raw, &env) != nil {
					continue
				}
				if env.Method == "Page.screencastFrame" {
					var f cdpScreencastFrame
					if json.Unmarshal(env.Params, &f) == nil {
						sendCDP("Page.screencastFrameAck", map[string]any{"sessionId": f.SessionID})
						if decoded, berr := base64.StdEncoding.DecodeString(f.Data); berr == nil && len(decoded) > 0 {
							if sendFrame(decoded) != nil {
								cancel()
								return
							}
						}
					}
					continue
				}
				if env.ID != 0 && env.ID == navHistoryID && len(env.Result) > 0 {
					var hist struct {
						CurrentIndex int `json:"currentIndex"`
						Entries      []struct {
							ID int `json:"id"`
						} `json:"entries"`
					}
					if json.Unmarshal(env.Result, &hist) == nil {
						cdpMu.Lock()
						back := pendingNavBack
						fwd := pendingNavForward
						pendingNavBack = false
						pendingNavForward = false
						cdpMu.Unlock()
						targetIdx := -1
						if back && hist.CurrentIndex > 0 {
							targetIdx = hist.CurrentIndex - 1
						} else if fwd && hist.CurrentIndex+1 < len(hist.Entries) {
							targetIdx = hist.CurrentIndex + 1
						}
						if targetIdx >= 0 && targetIdx < len(hist.Entries) {
							sendCDP("Page.navigateToHistoryEntry", map[string]any{"entryId": hist.Entries[targetIdx].ID})
						}
					}
				}
			}
		}(c, tctx)
		return nil
	}

	knownTabIDs := map[string]bool{}
	for _, t := range tabs {
		knownTabIDs[t.ID] = true
	}

	if err := attachTab(*activeTab, wantURL); err != nil {
		_ = sendText(browserStateMsg{Type: "state", Tabs: tabs, Error: err.Error()})
		return
	}

	var lastStateJSON []byte
	pushState := func(force bool, autoFollowNew bool) {
		curTabs, lerr := m.listTabs(port)
		if lerr != nil {
			return
		}
		if len(curTabs) == 0 {
			if t, nerr := m.newTab(port, "about:blank"); nerr == nil {
				curTabs = []BrowserTab{t}
			}
		}
		// Auto-follow newly opened tabs (e.g. opened by agy /browser via chrome-devtools-mcp!)
		if autoFollowNew {
			for i := range curTabs {
				if !knownTabIDs[curTabs[i].ID] {
					knownTabIDs[curTabs[i].ID] = true
					_ = attachTab(curTabs[i], "")
					break
				}
			}
		}
		knownTabIDs = map[string]bool{}
		for _, t := range curTabs {
			knownTabIDs[t.ID] = true
		}

		cdpMu.Lock()
		curActive := activeID
		cdpMu.Unlock()
		found := false
		curURL := ""
		curTitle := ""
		for i := range curTabs {
			if curTabs[i].ID == curActive {
				curTabs[i].Active = true
				curURL = curTabs[i].URL
				curTitle = curTabs[i].Title
				found = true
				break
			}
		}
		if !found && len(curTabs) > 0 {
			curTabs[0].Active = true
			curActive = curTabs[0].ID
			curURL = curTabs[0].URL
			curTitle = curTabs[0].Title
			_ = attachTab(curTabs[0], "")
		}

		st := browserStateMsg{
			Type:        "state",
			Tabs:        curTabs,
			ActiveTabID: curActive,
			URL:         curURL,
			Title:       curTitle,
			Width:       vw,
			Height:      vh,
		}
		b, _ := json.Marshal(st)
		if !force && bytes.Equal(b, lastStateJSON) {
			return
		}
		lastStateJSON = b
		if sendText(st) != nil {
			cancel()
		}
	}

	pushState(true, false)

	go func() {
		ticker := time.NewTicker(900 * time.Millisecond)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				pushState(false, true)
			}
		}
	}()

	clientConn.SetReadLimit(1 << 20)
	_ = clientConn.SetReadDeadline(time.Now().Add(90 * time.Second))
	clientConn.SetPongHandler(func(string) error {
		return clientConn.SetReadDeadline(time.Now().Add(90 * time.Second))
	})

	defer func() {
		cdpMu.Lock()
		if cdpCancel != nil {
			cdpCancel()
		}
		if cdpConn != nil {
			_ = cdpConn.Close()
		}
		cdpMu.Unlock()
	}()

	for {
		_, raw, rerr := clientConn.ReadMessage()
		if rerr != nil {
			return
		}
		_ = clientConn.SetReadDeadline(time.Now().Add(90 * time.Second))
		var msg browserClientMsg
		if json.Unmarshal(raw, &msg) != nil {
			continue
		}
		switch msg.Type {
		case "ping":
			_ = sendText(map[string]string{"type": "pong"})
		case "navigate":
			if strings.TrimSpace(msg.URL) != "" {
				sendCDP("Page.navigate", map[string]any{"url": normalizeBrowserURL(msg.URL)})
				go func() {
					time.Sleep(250 * time.Millisecond)
					pushState(true, false)
				}()
			}
		case "back":
			cdpMu.Lock()
			pendingNavBack = true
			pendingNavForward = false
			cdpMu.Unlock()
			navHistoryID = sendCDP("Page.getNavigationHistory", nil)
		case "forward":
			cdpMu.Lock()
			pendingNavBack = false
			pendingNavForward = true
			cdpMu.Unlock()
			navHistoryID = sendCDP("Page.getNavigationHistory", nil)
		case "reload":
			sendCDP("Page.reload", nil)
		case "resize":
			nw, nh := clampViewport(msg.Width, msg.Height)
			if nw != vw || nh != vh {
				vw, vh = nw, nh
				startScreencast(vw, vh)
				pushState(true, false)
			}
		case "tab_new":
			if t, nerr := m.newTab(port, msg.URL); nerr == nil {
				knownTabIDs[t.ID] = true
				_ = attachTab(t, "")
				pushState(true, false)
			}
		case "tab_select":
			if curTabs, lerr := m.listTabs(port); lerr == nil {
				for i := range curTabs {
					if curTabs[i].ID == msg.TabID {
						_ = attachTab(curTabs[i], "")
						pushState(true, false)
						break
					}
				}
			}
		case "tab_close":
			target := msg.TabID
			if target == "" {
				cdpMu.Lock()
				target = activeID
				cdpMu.Unlock()
			}
			m.closeTab(port, target)
			time.Sleep(120 * time.Millisecond)
			pushState(true, false)
		case "mouse":
			params := map[string]any{
				"type":      msg.Event,
				"x":         msg.X,
				"y":         msg.Y,
				"modifiers": msg.Modifiers,
			}
			if msg.Button != "" {
				params["button"] = msg.Button
			}
			if msg.ClickCount > 0 {
				params["clickCount"] = msg.ClickCount
			}
			if msg.Event == "mouseWheel" {
				params["deltaX"] = msg.DeltaX
				params["deltaY"] = msg.DeltaY
			}
			sendCDP("Input.dispatchMouseEvent", params)
		case "key":
			ev := msg.Event
			if ev == "" {
				ev = "keyDown"
			}
			params := map[string]any{
				"type":      ev,
				"modifiers": msg.Modifiers,
			}
			if msg.Key != "" {
				params["key"] = msg.Key
			}
			if msg.Code != "" {
				params["code"] = msg.Code
			}
			if msg.Text != "" {
				params["text"] = msg.Text
				params["unmodifiedText"] = msg.Text
			}
			if msg.VK != 0 {
				params["windowsVirtualKeyCode"] = msg.VK
				params["nativeVirtualKeyCode"] = msg.VK
			}
			sendCDP("Input.dispatchKeyEvent", params)
		case "paste":
			if msg.Text != "" {
				sendCDP("Input.insertText", map[string]any{"text": msg.Text})
			}
		}
	}
}

func serveBrowserSocket(ctx context.Context, sockPath string) error {
	ln, err := openUnixEndpoint(sockPath, 0660)
	if err != nil {
		return err
	}
	defer ln.Close()
	// Warm Chrome + sync DevToolsActivePort right away so agy /browser (--autoConnect) attaches immediately.
	go func() {
		_, _ = defaultBrowser.ensureRunning()
	}()
	srv := &http.Server{
		ReadHeaderTimeout: 5 * time.Second,
		Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if !strings.HasPrefix(r.URL.Path, "/api/browser") {
				missing(w)
				return
			}
			route := strings.TrimPrefix(r.URL.Path, "/api/")
			parts := strings.Split(route, "/")
			(&server{}).handleBrowser(w, r, parts)
		}),
	}
	errCh := make(chan error, 1)
	go func() {
		if err := srv.Serve(ln); err != nil && !errors.Is(err, http.ErrServerClosed) {
			errCh <- err
		}
		close(errCh)
	}()
	select {
	case <-ctx.Done():
		shutCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		_ = srv.Shutdown(shutCtx)
		return nil
	case err := <-errCh:
		return err
	}
}
