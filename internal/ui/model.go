package ui

import (
	"context"
	"fmt"
	tea "github.com/charmbracelet/bubbletea"
	"net/url"
	"path"
	"slices"
	"sort"
	"srv.local/launcher/internal/agents"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/setup"
	"srv.local/launcher/internal/ssh"
	"strconv"
	"strings"
	"sync"
	"time"
)

type Ref struct{ Area, Host, Key string }
type Option struct {
	Label, Hint string
	Target      Ref
}
type Live struct {
	Key, Name, Detail string
	Window            launcher.Window
	Remote            ssh.Session
}
type modal struct {
	kind, title, input, body   string
	fields                     [4]string
	addNode                    bool
	addErr                     string
	field, index, scroll, x, y int
	options                    []Option
	target                     Ref
	frozen                     Live
	wrapped                    []string
	wrapWidth                  int
	access                     *AccessModel
}
type snap struct {
	meta       ssh.Meta
	inv        ssh.Inventory
	nodeDirs   []config.Project
	catalog    nodeclient.Catalog
	hasCatalog bool
	err        string
}
type refreshed struct {
	nodes map[string]snap
	wins  []launcher.Window
	err   error
}
type nodeDirsLoaded struct {
	host       string
	projects   []config.Project
	catalog    nodeclient.Catalog
	hasCatalog bool
	err        error
}
type tick time.Time
type result struct {
	title, body string
	err         error
	detail      bool
	cfg         *config.Config
	scannedHost string
	scannedDirs []config.Project
	removedHost string
}
type Model struct {
	board, newTab                               bool
	motion                                      motion
	cfg                                         config.Config
	path                                        string
	w, h                                        int
	host, project, layout, token                string
	step                                        wizardStep
	folder                                      Ref
	serverSelection                             Ref
	sessions                                    map[string]serverSessions
	sessionMarks                                map[Ref]bool
	marked                                      []string
	pathInput                                   *pathEditor
	savingFolder                                bool
	catalog                                     map[string][]config.Project
	agent                                       int
	persist, tree, polling, again, busy, picker bool
	exit                                        int
	nodes                                       map[string]snap
	wins                                        []launcher.Window
	socket                                      bool
	status                                      string
	modal                                       *modal
	lastHit                                     Ref
	lastClick                                   time.Time
	ambientPending                              bool
}

func New(c config.Config, path string) Model {
	m := Model{cfg: c, path: path, host: c.Servers[0].Host, project: "~", layout: "Single", token: launcher.Token(), persist: bool(c.Persistent), nodes: map[string]snap{}, catalog: map[string][]config.Project{}, sessions: map[string]serverSessions{}, sessionMarks: map[Ref]bool{}}
	for _, h := range c.Servers {
		m.catalog[h.Host] = ssh.Projects(h)
	}
	return m
}
func Picker() Model {
	m := Model{picker: true, cfg: config.Config{Theme: config.Themes[0]}}
	p := &modal{kind: "pick", title: "Terminal", x: -1}
	for i, v := range launcher.TerminalItems {
		p.options = append(p.options, Option{v, "", Ref{"pick", "", strconv.Itoa(i)}})
	}
	m.modal = p
	return m
}
func (m Model) Exit() int { return m.exit }
func clock() tea.Cmd      { return tea.Tick(8*time.Second, func(t time.Time) tea.Msg { return tick(t) }) }
func mergeNodeProjects(h config.Server, home string, roots, dirs []string, includeHome bool) []config.Project {
	seen := map[string]bool{}
	for _, dir := range h.Hidden {
		seen[config.RemoteHomeKey(dir, home)] = true
	}
	var out []config.Project
	add := func(p config.Project) {
		key := config.RemoteHomeKey(p.Dir, home)
		if !seen[key] {
			out = append(out, p)
			seen[key] = true
		}
	}
	if includeHome {
		add(config.Project{Name: "Домашняя папка", Dir: "~"})
	}
	for _, root := range roots {
		if root == "" || root == "~" || !config.Valid(root) {
			continue
		}
		if path.IsAbs(root) || strings.HasPrefix(root, "~/") {
			add(config.Project{Name: path.Base(root), Dir: root})
		}
	}
	for _, dir := range h.Pinned {
		if !includeHome && config.RemoteHomeKey(dir, home) == "~" {
			continue
		}
		add(config.Project{Name: path.Base(dir), Dir: dir})
	}
	if includeHome {
		for _, p := range h.Repos() {
			add(p)
		}
	} else {
		for _, p := range h.Projects {
			if config.RemoteHomeKey(p.Dir, home) == "~" {
				continue
			}
			add(p)
		}
	}
	for _, dir := range dirs {
		if (path.IsAbs(dir) || strings.HasPrefix(dir, "~/")) && config.Valid(dir) {
			add(config.Project{Name: path.Base(dir), Dir: dir})
		}
	}
	return out
}

func joinRemotePath(base, name string) string {
	base = strings.TrimRight(base, "/")
	if base == "" {
		return "/" + name
	}
	return base + "/" + name
}

func scanNodeDirs(ctx context.Context, h config.Server, configPath string) ([]config.Project, nodeclient.Catalog, bool, error) {
	client := nodeclient.For(h)
	cat, catErr := client.Catalog(ctx)
	hasCat := catErr == nil

	queryRoots := []string{""}
	var explicitRoots []string
	includeHome := true
	if hasCat && len(cat.Hosts["local"]) > 0 {
		queryRoots = cat.Hosts["local"]
		explicitRoots = cat.Hosts["local"]
		if !cat.IsAdmin && !cat.CanInvite && cat.Role != "owner" {
			includeHome = slices.Contains(cat.Hosts["local"], "~")
		}
	}

	var homePath string
	var dirs []string
	seenDir := map[string]bool{}
	var firstErr error
	listedAny := false
	for _, root := range queryRoots {
		listing, err := client.ListDirs(ctx, root)
		if err != nil {
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		listedAny = true
		if listing.Path != "" && (homePath == "" || root == "" || root == "~") {
			homePath = listing.Path
		}
		base := strings.TrimRight(listing.Path, "/")
		for _, name := range listing.Dirs {
			if name == "" || !config.Valid(name) {
				continue
			}
			dir := name
			if !path.IsAbs(dir) && !strings.HasPrefix(dir, "~/") {
				dir = joinRemotePath(base, name)
			}
			if (path.IsAbs(dir) || strings.HasPrefix(dir, "~/")) && config.Valid(dir) && !seenDir[dir] {
				seenDir[dir] = true
				dirs = append(dirs, dir)
			}
		}
	}
	if !listedAny {
		return nil, cat, hasCat, firstErr
	}
	sort.Strings(dirs)
	if configPath != "" && homePath != "" {
		_ = ssh.SaveProjectCache(configPath, h.Host, homePath, dirs)
	}
	return mergeNodeProjects(h, homePath, explicitRoots, dirs, includeHome), cat, hasCat, nil
}

func snapshot(c config.Config) tea.Cmd {
	return func() tea.Msg {
		var wg sync.WaitGroup
		var mu sync.Mutex
		sem := make(chan struct{}, 5)
		r := refreshed{nodes: map[string]snap{}}
		wg.Add(1)
		go func() { defer wg.Done(); r.wins, r.err = launcher.Windows(c) }()
		for _, v := range c.Servers {
			h := v
			wg.Add(1)
			go func() {
				defer wg.Done()
				sem <- struct{}{}
				defer func() { <-sem }()
				var n snap
				if h.IsNode() {
					start := time.Now()
					ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
					projects, cat, hasCat, e := scanNodeDirs(ctx, h, "")
					cancel()
					n.catalog, n.hasCatalog = cat, hasCat
					if e != nil {
						n.meta = ssh.Meta{Mark: "○", Address: h.URL}
						n.err = e.Error()
					} else {
						n.meta = ssh.Meta{
							Mark:    "●",
							Latency: max(time.Millisecond, time.Since(start)),
							User:    "node",
							Address: h.URL,
						}
						n.nodeDirs = projects
					}
				} else {
					n = snap{meta: ssh.Probe(h)}
					if n.meta.PID > 0 || h.WebSessions || (!ssh.SupportsControlMaster() && n.meta.Mark == "●") {
						var e error
						n.inv, e = ssh.Inspect(h)
						if e != nil {
							n.err = e.Error()
						}
						var ack []string
						for _, ev := range n.inv.Done {
							if launcher.Notify(ev.Text) == nil {
								ack = append(ack, ev.ID)
							}
						}
						if len(ack) > 0 {
							_ = ssh.Ack(h.Host, ack)
						}
					}
				}
				mu.Lock()
				r.nodes[h.Host] = n
				mu.Unlock()
			}()
		}
		wg.Wait()
		return r
	}
}
func (m Model) Init() tea.Cmd {
	if m.picker {
		return nil
	}
	if m.board {
		cmds := []tea.Cmd{func() tea.Msg { return requestSessions{} }, boardClock()}
		if !AnimDisabled() {
			cmds = append(cmds, nextAmbientTick())
		}
		return tea.Batch(cmds...)
	}
	return tea.Batch(snapshot(m.cfg), func() tea.Msg { return requestSessions{} }, clock())
}
func (m *Model) refresh() tea.Cmd {
	if m.polling {
		m.again = true
		return nil
	}
	m.polling = true
	return snapshot(m.cfg)
}
func (m Model) server() config.Server { h, _ := m.cfg.Host(m.host); return h }
func (m Model) projects(host string) []ssh.Project {
	branches := map[string]string{}
	for _, p := range m.nodes[host].inv.Projects {
		branches[p.Dir] = p.Branch
	}
	var list []ssh.Project
	for _, p := range m.catalog[host] {
		list = append(list, ssh.Project{Project: p, Branch: branches[p.Dir]})
	}
	return list
}
func (m Model) repo() config.Project {
	list := m.projects(m.host)
	for _, p := range list {
		if config.DirKey(p.Dir) == config.DirKey(m.project) {
			return p.Project
		}
	}
	if len(list) > 0 {
		return list[0].Project
	}
	return config.Project{Name: "Домашняя папка", Dir: "~"}
}
func (m Model) lives(host string) []Live {
	var r []Live
	for _, w := range m.wins {
		if host == w.Host {
			r = append(r, Live{"win:" + strconv.Itoa(w.ID), w.Title, fmt.Sprintf("PTY #%d", w.ID), w, ssh.Session{}})
		}
	}
	for _, v := range m.nodes[host].inv.Sessions {
		n := v.Name
		if v.Kind == "worktree" {
			n = path.Base(v.ID)
		}
		r = append(r, Live{v.Kind + ":" + v.ID, n, v.Kind, launcher.Window{}, v})
	}
	return r
}
func (m Model) lookup(r Ref) (Live, bool) {
	if row, ok := m.session(r); ok {
		return Live{Key: row.ID, Name: row.Agent, Detail: r.Host + " · " + row.Dir, Remote: ssh.Session{Kind: "managed", ID: row.ID, Name: row.Agent, Dir: row.Dir}}, true
	}
	for _, v := range m.lives(r.Host) {
		if v.Key == r.Key {
			return v, true
		}
	}
	return Live{}, false
}
func (m *Model) selectHost(host string) {
	if host == m.host {
		return
	}
	if _, ok := m.cfg.Host(host); !ok {
		return
	}
	m.host = host
	m.marked = nil
	m.project = "~"
	m.folder = Ref{}
}
func (m Model) plan() launcher.Plan {
	return launcher.NewPlan(m.server(), m.repo(), m.cfg.Presets[m.agent], m.layout, m.token, m.persist, m.tree)
}
func (m *Model) toggleFolder(dir string) {
	if i := slices.Index(m.marked, dir); i >= 0 {
		m.marked = slices.Delete(m.marked, i, i+1)
		return
	}
	m.marked = append(m.marked, dir)
}
func (m Model) launchPlan() launcher.Plan {
	if len(m.marked) == 0 {
		return m.plan()
	}
	m.project = m.marked[0]
	p := m.plan()
	if len(m.marked) > 1 {
		p.Layout = "Single"
		p.Placement = "tab"
	}
	token := m.token
	for i, dir := range m.marked[1:] {
		m.project = dir
		m.token = fmt.Sprintf("%s-%d", token, i+2)
		p.Extra = append(p.Extra, m.plan())
	}
	return p
}
func (m *Model) job(title string, detail bool, fn func() (string, error)) tea.Cmd {
	if m.busy {
		m.status = "Дождитесь текущей операции"
		return nil
	}
	m.busy = true
	m.status = title + "…"
	return func() tea.Msg { s, e := fn(); return result{title: title, body: s, err: e, detail: detail} }
}
func (m *Model) launch(where string) tea.Cmd {
	p := m.launchPlan()
	if where != "" {
		p.Placement = where
	}
	if m.newTab {
		p.Placement = "tab"
	}
	if m.busy {
		return nil
	}
	m.token = launcher.Token()
	return m.job("Launch · "+p.Job.Name, false, func() (string, error) { return "", p.Run() })
}
func (m *Model) openLive(ref Ref) tea.Cmd {
	item, ok := m.lookup(ref)
	if !ok {
		m.status = "Объект уже закрыт"
		return nil
	}
	if item.Window.ID != 0 {
		return m.job("Focus", false, func() (string, error) { return "", launcher.Focus(item.Window) })
	}
	p := m.plan()
	p.Branch = ""
	p.Layout = "Single"
	p.Placement = "tab"
	p.Job.Dir = item.Remote.Dir
	p.Job.CreateDir = false
	if item.Remote.Kind == "web" {
		p.SessionID = item.Remote.ID
		p.Job.Name = item.Remote.Name
	} else if item.Remote.Kind == "dtach" {
		p.Job.Attach = item.Remote.ID
		p.Job.Name = item.Remote.Name
	} else {
		p.Job.Args = nil
		p.Job.Name = path.Base(item.Remote.Dir)
	}
	return m.job("Open · "+item.Name, false, func() (string, error) { return "", p.Run() })
}
func (m *Model) remove(item Live, host string) tea.Cmd {
	cfg := m.cfg
	return m.job("Close · "+item.Name, false, func() (string, error) {
		if item.Remote.Kind == "managed" {
			if h, ok := cfg.Host(host); ok && h.IsNode() {
				ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
				defer cancel()
				return "", nodeclient.For(h).KillSession(ctx, item.Remote.ID)
			}
			return "", ssh.KillSession(host, item.Remote.ID)
		}
		if item.Window.ID != 0 {
			e := launcher.CloseWindow(item.Window.ID)
			return "", e
		}
		if item.Remote.Kind == "worktree" {
			ws, e := launcher.Windows(cfg)
			if e != nil {
				return "", e
			}
			for _, w := range ws {
				if w.Host == host && w.Dir == item.Remote.Dir {
					return "", fmt.Errorf("сначала закройте окно #%d в этом worktree", w.ID)
				}
			}
		}
		return ssh.Delete(host, item.Remote)
	})
}
func (m *Model) action(r Ref) tea.Cmd {
	if r.Host != "" {
		m.selectHost(r.Host)
	}
	switch r.Area {
	case "persist", "cycle-layout", "layout", "tree", "ports", "tunnel":
		m.motion.flash = time.Now()
		m.motion.button = r.Area
	}
	switch r.Area {
	case "fleet":
		m.step = serverStep
		m.serverSelection = r
	case "managed", "new-session-row":
		m.step = serverStep
		m.serverSelection = r
	case "new-session":
		return m.newSession()
	case "attach-tab":
		return m.openSessions(r, "tab")
	case "attach-split":
		return m.openSessions(r, "split")
	case "attach-current":
		return m.openSessions(r, "current")
	case "rename-session":
		m.openRenameSession(r)
	case "project":
		m.step = folderStep
		m.folder = r
		m.project = r.Key
	case "agent", "launch-agent":
		m.agent, _ = strconv.Atoi(r.Key)
		m.step = agentStep
		if r.Area == "launch-agent" {
			return m.launch("")
		}
	case "live":
		m.step = folderStep
		m.folder = Ref{"live-select", m.host, r.Key}
		return m.openLive(r)
	case "live-select", "scan-row", "manual-row":
		m.step = folderStep
		m.folder = r
	case "type-path":
		m.step = folderStep
		m.pathInput = &pathEditor{}
		m.status = ""
	case "mark-folder":
		m.action(Ref{"project", m.host, r.Key})
		m.toggleFolder(r.Key)
	case "hide-folder":
		return m.storeFolder(r.Key, true)
	case "use-folder":
		return m.storeFolder(r.Key, false)
	case "create-folder":
		return m.createAndStoreFolder(r.Key)
	case "browse-dir":
		return m.openBrowseDir(r.Key)
	case "remove-server":
		return m.confirmRemoveServer(r.Host)
	case "layout":
		if m.newTab && r.Key == "Current" {
			return nil
		}
		m.layout = r.Key
	case "cycle-layout":
		if len(m.marked) > 1 {
			m.status = "Для нескольких папок открывается одна вкладка с сеткой"
			return nil
		}
		for i, l := range launcher.Layouts {
			if l == m.layout {
				next := launcher.Layouts[(i+1)%len(launcher.Layouts)]
				if m.newTab && next == "Current" {
					next = launcher.Layouts[(i+2)%len(launcher.Layouts)]
				}
				m.layout = next
				break
			}
		}
	case "persist":
		m.status = "Новые сессии продолжают работать на сервере после отсоединения"
	case "tree":
		m.tree = !m.tree
	case "launch":
		return m.launch(r.Key)
	case "ports":
		opts := m.portOptions()
		if len(opts) == 1 {
			return m.action(opts[0].Target)
		}
		if len(opts) == 0 {
			m.status = "Для этого сервера порты не заданы"
			return nil
		}
		m.modal = &modal{kind: "ports", title: "Проброс портов · " + m.host, options: opts, x: -1}
	case "next":
		return m.advance()
	case "previous":
		return m.back()
	case "delete":
		item, ok := m.lookup(r)
		if !ok {
			return nil
		}
		verb := "Закрыть окно"
		if item.Remote.Kind == "worktree" {
			verb = "Удалить worktree"
		}
		if item.Remote.Kind == "managed" {
			verb = "Завершить серверную сессию"
		} else if item.Remote.Kind == "dtach" {
			verb = "Завершить dtach"
		}
		m.modal = &modal{kind: "confirm", title: verb + " · " + item.Name, body: item.Detail, target: r, frozen: item, x: -1, options: []Option{{Label: "Отмена", Target: Ref{Area: "cancel"}}, {Label: "Подтвердить", Target: Ref{Area: "confirmed", Host: r.Host}}}}
	case "tunnel":
		port, _ := strconv.Atoi(r.Key)
		h := m.server()
		if h.IsNode() {
			m.status = "SSH-туннель недоступен для HTTPS-узла"
			return nil
		}
		for _, v := range h.Ports {
			if v == port {
				return m.job(fmt.Sprintf("Tunnel · %d", port), false, func() (string, error) { return "", ssh.Tunnel(h.Host, port) })
			}
		}
	case "scan":
		h := m.server()
		cfgPath := m.path
		if h.IsNode() {
			var scanned []config.Project
			cmd := m.job("Поиск папок · "+h.Host, false, func() (string, error) {
				ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
				defer cancel()
				var err error
				scanned, _, _, err = scanNodeDirs(ctx, h, cfgPath)
				return "", err
			})
			if cmd == nil {
				return nil
			}
			return func() tea.Msg {
				v := cmd().(result)
				if v.err == nil {
					v.scannedHost = h.Host
					v.scannedDirs = scanned
				}
				return v
			}
		}
		cmd := m.job("Поиск папок · "+h.Host, false, func() (string, error) { return "", ssh.Scan(h, cfgPath) })
		if cmd == nil {
			return nil
		}
		return func() tea.Msg {
			v := cmd().(result)
			if v.err == nil {
				v.scannedHost = h.Host
			}
			return v
		}
	case "refresh":
		if m.step == serverStep {
			return tea.Batch(m.refresh(), m.refreshSessions(true))
		}
		h := m.server()
		if h.IsNode() {
			return tea.Batch(m.refresh(), m.refreshSessions(true))
		}
		host := m.host
		return m.job("SSH Mux · "+host, false, func() (string, error) { return "", ssh.Ensure(host) })
	case "preview":
		m.modal = &modal{kind: "result", title: "CMD PREVIEW", body: m.launchPlan().Preview(), x: -1}
	case "copy":
		s := m.preview()
		return m.job("Copy", false, func() (string, error) { return "Команда скопирована", launcher.Copy(s) })
	case "add":
		m.modal = &modal{kind: "add", title: "Добавить сервер", addNode: true, fields: [4]string{"", "", "", ""}, x: -1}
	case "exec":
		m.modal = &modal{kind: "exec", title: "Exec · " + m.host, body: m.repo().Dir, x: -1}
	case "access":
		host := r.Host
		if host == "" {
			host = m.accessHost(m.selected())
		}
		if host == "" || !m.canManageAccess(host) {
			m.status = "Доступы доступны только владельцу сервера"
			return nil
		}
		am, err := newAccessModel(m.cfg, host, false)
		if err != nil {
			m.status = err.Error()
			return nil
		}
		m.motion.skip()
		m.modal = &modal{kind: "access", title: "Доступы", access: am, x: -1}
		return tea.Batch(am.Init(), m.ensureAmbient())
	case "theme":
		return m.save(nil, r.Key)
	case "pick":
		i, _ := strconv.Atoi(r.Key)
		m.exit = 20 + i
		return tea.Quit

	case "palette", "filter":
		m.modal = &modal{kind: r.Area, title: map[string]string{"palette": "Command Palette", "filter": "Find host"}[r.Area], x: -1}
	}
	return nil
}
func (m *Model) save(h *config.Server, t string) tea.Cmd {
	if m.busy {
		return nil
	}
	m.busy = true
	path := m.path
	return func() tea.Msg {
		c, e := config.Edit(path, h, t)
		body := t
		if h != nil {
			body = h.Host
		}
		return result{title: "Config", body: body, cfg: &c, err: e}
	}
}

func (m *Model) confirmRemoveServer(host string) tea.Cmd {
	if host == "" {
		return nil
	}
	if len(m.cfg.Servers) <= 1 {
		m.status = "Нельзя удалить последний сервер — сначала добавьте другой"
		return nil
	}
	srv, ok := m.cfg.Host(host)
	if !ok {
		return nil
	}
	body := "Убрать из списка серверов в config.yaml"
	if srv.IsNode() {
		body = srv.URL
	}
	m.modal = &modal{
		kind:  "confirm",
		title: "Удалить сервер · " + host,
		body:  body,
		x:     -1,
		options: []Option{
			{Label: "Отмена", Target: Ref{Area: "cancel"}},
			{Label: "Удалить", Target: Ref{Area: "confirmed-remove-server", Host: host}},
		},
	}
	return nil
}

func (m *Model) removeServer(host string) tea.Cmd {
	if m.busy {
		return nil
	}
	m.busy = true
	cfgPath := m.path
	return func() tea.Msg {
		c, e := config.RemoveServer(cfgPath, host)
		return result{title: "Удалён сервер", body: host, cfg: &c, err: e, removedHost: host}
	}
}

func (m *Model) saveNode(alias, baseURL, token string) tea.Cmd {
	if m.busy {
		return nil
	}
	m.busy = true
	cfgPath := m.path
	srv := config.Server{Host: alias, URL: baseURL, Token: token}
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		if _, err := nodeclient.For(srv).Catalog(ctx); err != nil {
			return result{title: "Подключение", body: alias, err: fmt.Errorf("проверка %s: %w", baseURL, err)}
		}
		if err := config.UpsertNode(cfgPath, srv); err != nil {
			return result{title: "Сервер", body: alias, err: err}
		}
		c, err := config.Load(cfgPath)
		return result{title: "Сервер", body: alias, cfg: &c, err: err}
	}
}

func (m *Model) saveSSH(alias, target, group, dir string) tea.Cmd {
	if m.busy {
		return nil
	}
	m.busy = true
	cfgPath := m.path
	if group == "" {
		group = "PROD"
	}
	if dir == "" {
		dir = "~"
	}
	srv := config.Server{
		Host:     alias,
		Group:    group,
		Color:    "#a6adc8",
		Projects: []config.Project{{Name: projectName(dir), Dir: dir}},
	}
	return func() tea.Msg {
		if target != "" {
			if err := setup.AddSSHHost(alias, target); err != nil {
				return result{title: "SSH", body: alias, err: err}
			}
		}
		c, err := config.Edit(cfgPath, &srv, "")
		return result{title: "Сервер", body: alias, cfg: &c, err: err}
	}
}

func parseAddNodeFields(fields [4]string) (alias, baseURL, token string, err error) {
	raw0 := strings.TrimSpace(fields[0])
	rawTok := strings.TrimSpace(fields[1])
	rawAlias := strings.TrimSpace(fields[2])
	if raw0 == "" {
		return "", "", "", fmt.Errorf("введите ссылку srv join или https:// URL")
	}
	if u, tok, defAlias, perr := nodeclient.ParseJoinLink(raw0); perr == nil {
		baseURL = u
		token = rawTok
		if token == "" {
			token = tok
		}
		alias = rawAlias
		if alias == "" {
			alias = defAlias
		}
	} else {
		u, uerr := url.Parse(raw0)
		if uerr != nil || u.Host == "" || (u.Scheme != "https" && u.Scheme != "http") {
			return "", "", "", fmt.Errorf("ожидается ссылка https://host/?key=... или URL https://host")
		}
		baseURL = u.Scheme + "://" + u.Host
		token = rawTok
		if token == "" {
			return "", "", "", fmt.Errorf("укажите токен или вставьте полную ссылку с ?key=")
		}
		alias = rawAlias
		if alias == "" {
			alias = nodeclient.DeriveAlias(u.Hostname())
		}
	}
	if !config.Alias.MatchString(alias) {
		return "", "", "", fmt.Errorf("некорректный алиас %q", alias)
	}
	if !config.Valid(token) {
		return "", "", "", fmt.Errorf("некорректный токен")
	}
	return alias, baseURL, token, nil
}
func (m Model) palette() []Option {
	var a []Option
	add := func(label, hint, area, h, k string) { a = append(a, Option{label, hint, Ref{area, h, k}}) }
	for _, h := range m.cfg.Servers {
		add(h.Host, h.Group, "fleet", h.Host, "")
		if m.modal.kind == "filter" {
			continue
		}
		for _, p := range m.projects(h.Host) {
			add(p.Name, h.Host+" · "+p.Dir, "project", h.Host, p.Dir)
		}
		for _, l := range m.lives(h.Host) {
			add(l.Name, h.Host+" · "+l.Detail, "live", h.Host, l.Key)
		}
		for _, port := range h.Ports {
			s := strconv.Itoa(port)
			add("Tunnel :"+s, h.Host, "tunnel", h.Host, s)
		}
	}
	if m.modal.kind == "filter" {
		return a
	}
	for i, v := range m.cfg.Presets {
		add("Launch "+v.Name, m.host, "launch-agent", m.host, strconv.Itoa(i))
	}
	for _, v := range []struct{ s, k string }{{"Launch selected", "launch"}, {"Scan repositories", "scan"}, {"Quick Add", "add"}, {"Quick Exec", "exec"}, {"Refresh fleet", "refresh"}, {"Copy command", "copy"}, {"Full command preview", "preview"}, {"Isolated worktree · toggle", "tree"}} {
		add(v.s, "action", v.k, m.host, "")
	}
	if m.hasAdminNode() {
		add("Доступы (Access Control)", "access", "access", m.accessHost(m.selected()), "")
	}
	for _, l := range launcher.Layouts {
		add(l, "layout", "layout", m.host, l)
	}
	for _, t := range config.Themes {
		add(t, "theme", "theme", "", t)
	}
	return a
}
func fuzzy(hay, needle string) (int, bool) {
	a := []rune(strings.ToLower(hay))
	b := []rune(strings.ToLower(needle))
	if len(b) == 0 {
		return 0, true
	}
	i, score, last := 0, 0, -2
	for j, r := range a {
		if r == b[i] {
			score += j
			if j == last+1 {
				score -= 8
			}
			last = j
			i++
			if i == len(b) {
				return score, true
			}
		}
	}
	return 0, false
}
func (m Model) options() []Option {
	p := m.modal
	if p.kind != "palette" && p.kind != "filter" {
		return p.options
	}
	type hit struct {
		o Option
		n int
	}
	var hits []hit
	for _, o := range m.palette() {
		if n, ok := fuzzy(o.Label+" "+o.Hint, p.input); ok {
			hits = append(hits, hit{o, n})
		}
	}
	sort.SliceStable(hits, func(i, j int) bool { return hits[i].n < hits[j].n })
	r := make([]Option, len(hits))
	for i := range hits {
		r[i] = hits[i].o
	}
	return r
}
func (m Model) hasNodeServer() bool {
	return m.nodeServerCount() > 0
}

func (m Model) nodeServerCount() int {
	n := 0
	for _, h := range m.cfg.Servers {
		if h.IsNode() {
			n++
		}
	}
	return n
}

func (m Model) canManageAccess(host string) bool {
	h, ok := m.cfg.Host(host)
	if !ok || !h.IsNode() {
		return false
	}
	n, ok := m.nodes[host]
	if !ok || !n.hasCatalog {
		return true
	}
	return n.catalog.IsAdmin || n.catalog.CanInvite || n.catalog.Role == "owner"
}

func (m Model) hasAdminNode() bool {
	for _, h := range m.cfg.Servers {
		if m.canManageAccess(h.Host) {
			return true
		}
	}
	return false
}

type indexedPreset struct {
	index  int
	preset config.Preset
}

func presetMatchesCatalogAgent(p config.Preset, allowed []agents.Agent) bool {
	if len(p.Command) == 0 {
		for _, a := range allowed {
			if strings.EqualFold(a.ID, "shell") {
				return true
			}
		}
		return false
	}
	for _, a := range allowed {
		if p.Agent != "" && (strings.EqualFold(p.Agent, a.ID) || strings.EqualFold(p.Agent, a.Name)) {
			return true
		}
		if strings.EqualFold(p.Name, a.Name) || strings.EqualFold(p.Name, a.ID) {
			return true
		}
		if strings.EqualFold(p.Command[0], a.ID) {
			return true
		}
	}
	return false
}

func (m Model) visiblePresets() []indexedPreset {
	all := make([]indexedPreset, 0, len(m.cfg.Presets))
	for i, p := range m.cfg.Presets {
		all = append(all, indexedPreset{index: i, preset: p})
	}
	h := m.server()
	if !h.IsNode() {
		return all
	}
	n, ok := m.nodes[m.host]
	if !ok || !n.hasCatalog || n.catalog.IsAdmin || n.catalog.CanInvite || n.catalog.Role == "owner" {
		return all
	}
	out := make([]indexedPreset, 0, len(all))
	for _, ip := range all {
		if presetMatchesCatalogAgent(ip.preset, n.catalog.Agents) {
			out = append(out, ip)
		}
	}
	return out
}

func (m *Model) syncAgentSelection() {
	vp := m.visiblePresets()
	if len(vp) == 0 {
		return
	}
	for _, ip := range vp {
		if ip.index == m.agent {
			return
		}
	}
	m.agent = vp[0].index
}

func (m Model) hasBusySession() bool {
	now := time.Now()
	for _, h := range m.cfg.Servers {
		for _, s := range m.sessions[h.Host].rows {
			if s.Exited {
				continue
			}
			if s.Waiting || (s.Updated > 0 && now.Sub(time.UnixMilli(s.Updated)) < 4*time.Second) {
				return true
			}
		}
	}
	return false
}

func (m Model) wantsAmbient() bool {
	if AnimDisabled() || m.motion.paused {
		return false
	}
	return (m.modal != nil && m.modal.access != nil) || m.board || m.hasBusySession()
}

func (m *Model) ensureAmbient() tea.Cmd {
	if m.ambientPending || !m.wantsAmbient() {
		return nil
	}
	m.ambientPending = true
	return nextAmbientTick()
}

func (m Model) accessHost(r Ref) string {
	if m.step == folderStep {
		if m.canManageAccess(m.host) {
			return m.host
		}
		return ""
	}
	if r.Host != "" && m.canManageAccess(r.Host) {
		return r.Host
	}
	if m.canManageAccess(m.host) {
		return m.host
	}
	for _, h := range m.cfg.Servers {
		if m.canManageAccess(h.Host) {
			return h.Host
		}
	}
	return ""
}

func (m *Model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	var cmd tea.Cmd
	if a, ok := msg.(ambientTickMsg); ok {
		m.ambientPending = false
		m.motion.stepAmbient(a.at)
		return m, m.ensureAmbient()
	}
	if f, ok := msg.(frameMsg); ok {
		if m.motion.paused || m.motion.generation != f.generation {
			return m, nil
		}
		m.motion.pending = false
		m.motion.frame(f.at)
		return m, m.motion.schedule()
	}
	before := m.step
	var old Ref
	input := false
	switch msg.(type) {
	case tea.KeyMsg:
		input = !m.picker
	case tea.MouseMsg:
		input = !m.picker && msg.(tea.MouseMsg).Action == tea.MouseActionPress
	}
	if input {
		old = m.selected()
	}
	switch v := msg.(type) {
	case tea.BlurMsg:
		m.motion.paused = true
		m.motion.pending = false
		m.motion.generation++
	case tea.FocusMsg:
		m.motion.paused = false
		cmd = m.ensureAmbient()
	case tea.WindowSizeMsg:
		m.w, m.h = max(0, v.Width), max(0, v.Height)
		cmd = tea.ClearScreen
	case tea.MouseMsg:
		cmd = m.mouse(v)
	case tea.KeyMsg:
		cmd = m.key(v)
	case accessLoadedMsg, accessMutatedMsg, accessCopiedMsg, accessDirBrowseMsg:
		if m.modal != nil && m.modal.access != nil {
			cmd = m.modal.access.handleMsg(v)
		}
	case nodeDirsLoaded:
		if v.hasCatalog {
			n := m.nodes[v.host]
			n.catalog = v.catalog
			n.hasCatalog = true
			m.nodes[v.host] = n
			if v.host == m.host {
				m.syncAgentSelection()
			}
		}
		if v.err == nil && len(v.projects) > 0 {
			m.catalog[v.host] = v.projects
		} else if v.host == m.host && m.step == folderStep && v.err != nil {
			m.status = "Папки недоступны · " + command.Clean(v.err.Error())
		}
	case browseDirMsg:
		m.handleBrowseDir(v)
	case foldersConnected:
		if v.host == m.host && m.step == folderStep && v.err != nil {
			m.status = "Фоновые сессии недоступны · " + command.Clean(v.err.Error())
		}
		if v.err == nil {
			cmd = m.refresh()
		}
	case folderMissing:
		m.promptMissingFolder(v)
	case folderStored:
		cmd = m.folderSaved(v)
	case refreshed:
		m.socket = v.err == nil
		m.wins = v.wins
		for host, n := range v.nodes {
			if !n.hasCatalog {
				if prev, ok := m.nodes[host]; ok && prev.hasCatalog {
					n.catalog = prev.catalog
					n.hasCatalog = true
					v.nodes[host] = n
				}
			}
		}
		m.nodes = v.nodes
		for host, n := range v.nodes {
			if len(n.nodeDirs) > 0 {
				m.catalog[host] = n.nodeDirs
			}
		}
		m.syncAgentSelection()
		m.polling = false
		if v.err != nil {
			m.status = v.err.Error()
		}
		if m.again {
			m.again = false
			cmd = m.refresh()
		}
	case requestSessions:
		cmd = m.refreshSessions(false)
	case boardTick:
		cmd = tea.Batch(boardClock(), m.refreshSessions(false))
	case sessionResults:
		m.receiveSessions(v)
		cmd = m.ensureAmbient()
	case tick:
		cmd = tea.Batch(clock(), m.refresh(), m.refreshSessions(false))
	case result:
		v.body = command.Clean(v.body)
		m.busy = false
		if v.err != nil {
			m.status = command.Clean(v.err.Error())
			if m.modal != nil && m.modal.kind == "add" {
				m.modal.addErr = m.status
			} else if v.detail || len([]rune(m.status)) > 48 {
				if m.pathInput == nil {
					m.modal = &modal{kind: "result", title: v.title, body: strings.TrimSpace(v.body + "\n" + m.status), x: -1}
				}
			}
		} else {
			m.status = v.title + " · " + v.body
			if v.body == "" {
				m.status = v.title + " · OK"
			}
			if v.scannedHost != "" {
				old := m.catalog[v.scannedHost]
				if len(v.scannedDirs) > 0 {
					m.catalog[v.scannedHost] = v.scannedDirs
				} else if h, ok := m.cfg.Host(v.scannedHost); ok {
					m.catalog[v.scannedHost] = ssh.Projects(h)
				}
				m.status = fmt.Sprintf("%s · Доступно папок: %d", v.title, len(m.catalog[v.scannedHost]))
				if m.pathInput == nil && m.host == v.scannedHost && m.step == folderStep && m.folder.Area == "scan-row" {
					known := map[string]bool{}
					for _, p := range old {
						known[p.Dir] = true
					}
					for _, p := range m.catalog[v.scannedHost] {
						if !known[p.Dir] {
							m.action(Ref{"project", m.host, p.Dir})
							break
						}
					}
				}
			}
			if v.detail {
				m.modal = &modal{kind: "result", title: v.title, body: v.body, x: -1}
			}
			if v.cfg != nil {
				m.modal = nil
				if v.removedHost != "" {
					delete(m.sessions, v.removedHost)
					delete(m.nodes, v.removedHost)
					delete(m.catalog, v.removedHost)
				}
				m.applyConfig(*v.cfg)
				if v.removedHost == "" {
					if _, ok := m.cfg.Host(v.body); ok {
						m.selectHost(v.body)
					}
				}
			}
		}
		cmd = tea.Batch(m.refresh(), m.refreshSessions(true))
	}
	if !m.picker {
		now := time.Now()
		if input {
			m.motion.skip()
		}
		if before != m.step {
			m.motion.transition = now
			m.motion.now = now
			m.motion.direction = 1
			if before > m.step {
				m.motion.direction = -1
			}
			m.motion.pos = 0
		} else if input && old != m.selected() {
			m.motion.oldRow = old
			m.motion.cursor = now
			m.motion.now = now
		}
	}
	return m, tea.Batch(cmd, m.motion.schedule())
}
func Run(c config.Config, path string, pick bool) (int, error) {
	var m Model
	if pick {
		m = Picker()
	} else {
		m = New(c, path)
		m.polling = true
	}
	return runModel(m)
}
func RunBoard(c config.Config, path string) (int, error) {
	m := New(c, path)
	m.board = true
	m.ambientPending = !AnimDisabled()
	return runModel(m)
}
func RunTab(c config.Config, path string) (int, error) {
	m := New(c, path)
	m.newTab = true
	m.polling = true
	return runModel(m)
}
func runModel(m Model) (int, error) {
	p := tea.NewProgram(&m, tea.WithAltScreen(), tea.WithFPS(60), tea.WithReportFocus(), tea.WithMouseCellMotion())
	last, e := p.Run()
	if e != nil {
		return 1, e
	}
	return last.(*Model).Exit(), nil
}
