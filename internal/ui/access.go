package ui

import (
	"context"
	"errors"
	"fmt"
	"math"
	"os"
	"regexp"
	"strconv"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/terminal"
	"srv.local/launcher/internal/ui/theme"
)

var accessWorkerIDPattern = regexp.MustCompile(`^[a-z][a-z0-9_-]{1,20}$`)

type accessMode int

const (
	accessModeList accessMode = iota
	accessModeCreate
	accessModeEdit
	accessModeInvite
	accessModeQR
	accessModeConfirmDelete
	accessModeBrowseDir
)

const accessToastDuration = 3500 * time.Millisecond

type accessPreset struct {
	name         string
	summary      string
	readOnly     bool
	allowShell   bool
	allAgents    bool
	agents       []string
	defaultRAMMB int
	maxSessions  int
}

var accessPresets = []accessPreset{
	{
		name:         "Агенты (claude/codex)",
		summary:      "claude, codex · без shell · без лимитов",
		allAgents:    false,
		agents:       []string{"claude", "codex"},
		defaultRAMMB: 0,
		maxSessions:  0,
	},
	{
		name:         "Полный",
		summary:      "все агенты · shell разрешён · без лимитов",
		allAgents:    true,
		allowShell:   true,
		defaultRAMMB: 0,
		maxSessions:  0,
	},
	{
		name:         "Просмотр",
		summary:      "только просмотр (read-only) · без запуска",
		allAgents:    false,
		agents:       []string{},
		readOnly:     true,
		defaultRAMMB: 0,
		maxSessions:  0,
	},
}

type accessForm struct {
	id        string
	preset    int
	dirs      string
	ram       string
	ramEdited bool
	field     int
	err       string
}

func newAccessForm() accessForm {
	return accessForm{
		preset: 0,
		ram:    strconv.Itoa(accessPresets[0].defaultRAMMB),
	}
}

func (f *accessForm) setPreset(idx int) {
	f.preset = cycle(idx, 0, len(accessPresets))
	if !f.ramEdited {
		f.ram = strconv.Itoa(accessPresets[f.preset].defaultRAMMB)
	}
	f.err = ""
}

func (f accessForm) toRequest() (nodeclient.CreateGrantRequest, error) {
	id := strings.ToLower(strings.TrimSpace(f.id))
	if !accessWorkerIDPattern.MatchString(id) {
		return nodeclient.CreateGrantRequest{}, errors.New("ID: 2–21 символ [a-z0-9_-], начинается с буквы")
	}
	ramMB, err := parseNonNegInt(f.ram, "RAM (МБ)")
	if err != nil {
		return nodeclient.CreateGrantRequest{}, err
	}
	dirs, err := parseCSVDirs(f.dirs)
	if err != nil {
		return nodeclient.CreateGrantRequest{}, err
	}
	p := accessPresets[f.preset]
	allowDesktop := true
	allowWeb := true
	readOnly := p.readOnly
	allowShell := p.allowShell
	req := nodeclient.CreateGrantRequest{
		ID:           id,
		ReadOnly:     &readOnly,
		AllowDesktop: &allowDesktop,
		AllowWeb:     &allowWeb,
		AllowShell:   &allowShell,
		AllowedDirs:  dirs,
		MaxSessions:  p.maxSessions,
		MemoryMB:     ramMB,
	}
	if !p.allAgents {
		list := append([]string{}, p.agents...)
		req.AllowedAgents = &list
	}
	return req, nil
}

type accessEditForm struct {
	id             string
	label          string
	allowDesktop   bool
	allowWeb       bool
	allowShell     bool
	readOnly       bool
	agents         string // "" = all (nil), "-" = none ([]string{}), CSV = list
	isolatedAgents string // "" = use owner tools, CSV = isolated tools
	dirs           string // CSV
	memoryMB       string
	cpuPercent     string
	maxSessions    string
	field          int // 0..9
	err            string
}

const accessEditFieldCount = 10

func newAccessEditForm(g nodeclient.GrantView) accessEditForm {
	agents := ""
	if g.AllowedAgents != nil {
		if len(g.AllowedAgents) == 0 {
			agents = "-"
		} else {
			agents = strings.Join(g.AllowedAgents, ", ")
		}
	}
	return accessEditForm{
		id:             g.ID,
		label:          g.Label,
		allowDesktop:   g.AllowDesktop,
		allowWeb:       g.AllowWeb,
		allowShell:     g.AllowShell,
		readOnly:       g.ReadOnly,
		agents:         agents,
		isolatedAgents: strings.Join(g.IsolatedAgents, ", "),
		dirs:           strings.Join(g.AllowedDirs, ", "),
		memoryMB:       strconv.Itoa(g.MemoryMB),
		cpuPercent:     strconv.Itoa(g.CPUPercent),
		maxSessions:    strconv.Itoa(g.MaxSessions),
	}
}

func (f *accessEditForm) toggleField(idx int) bool {
	switch idx {
	case 0:
		f.allowDesktop = !f.allowDesktop
	case 1:
		f.allowWeb = !f.allowWeb
	case 2:
		f.allowShell = !f.allowShell
	case 3:
		f.readOnly = !f.readOnly
	default:
		return false
	}
	f.err = ""
	return true
}

func (f accessEditForm) toRequest() (nodeclient.UpdateGrantRequest, error) {
	ramMB, err := parseNonNegInt(f.memoryMB, "RAM (МБ)")
	if err != nil {
		return nodeclient.UpdateGrantRequest{}, err
	}
	cpuPct, err := parseNonNegInt(f.cpuPercent, "CPU (%)")
	if err != nil {
		return nodeclient.UpdateGrantRequest{}, err
	}
	maxSess, err := parseNonNegInt(f.maxSessions, "Макс. сессий")
	if err != nil {
		return nodeclient.UpdateGrantRequest{}, err
	}
	dirs, err := parseCSVDirs(f.dirs)
	if err != nil {
		return nodeclient.UpdateGrantRequest{}, err
	}
	if dirs == nil {
		dirs = []string{}
	}

	var agentsSlice []string
	rawAgents := strings.TrimSpace(f.agents)
	switch rawAgents {
	case "":
		agentsSlice = nil // marshals as JSON null => all agents allowed
	case "-":
		agentsSlice = []string{} // marshals as JSON [] => no agents allowed
	default:
		agentsSlice = []string{}
		for _, part := range strings.Split(rawAgents, ",") {
			ag := strings.TrimSpace(part)
			if ag == "" {
				continue
			}
			if !config.Valid(ag) {
				return nodeclient.UpdateGrantRequest{}, errors.New("Недопустимый символ в имени агента")
			}
			agentsSlice = append(agentsSlice, ag)
		}
	}

	isoSlice, err := parseCSVAgents(f.isolatedAgents)
	if err != nil {
		return nodeclient.UpdateGrantRequest{}, err
	}

	allowDesktop := f.allowDesktop
	allowWeb := f.allowWeb
	allowShell := f.allowShell
	readOnly := f.readOnly
	return nodeclient.UpdateGrantRequest{
		AllowDesktop:   &allowDesktop,
		AllowWeb:       &allowWeb,
		AllowShell:     &allowShell,
		ReadOnly:       &readOnly,
		AllowedAgents:  &agentsSlice,
		IsolatedAgents: &isoSlice,
		AllowedDirs:    &dirs,
		MemoryMB:       &ramMB,
		CPUPercent:     &cpuPct,
		MaxSessions:    &maxSess,
	}, nil
}

func parseCSVAgents(raw string) ([]string, error) {
	list := []string{}
	for _, part := range strings.Split(raw, ",") {
		ag := strings.TrimSpace(part)
		if ag == "" {
			continue
		}
		if !config.Valid(ag) {
			return nil, errors.New("Недопустимый символ в имени агента")
		}
		list = append(list, ag)
	}
	return list, nil
}

func parseNonNegInt(raw, label string) (int, error) {
	s := strings.TrimSpace(raw)
	if s == "" {
		return 0, nil
	}
	v, err := strconv.Atoi(s)
	if err != nil || v < 0 {
		return 0, fmt.Errorf("%s должен быть целым числом >= 0", label)
	}
	return v, nil
}

func parseCSVDirs(raw string) ([]string, error) {
	if strings.TrimSpace(raw) == "" {
		return nil, nil
	}
	var dirs []string
	for _, part := range strings.Split(raw, ",") {
		dir := strings.TrimSpace(part)
		if dir == "" {
			continue
		}
		if !config.Valid(dir) {
			return nil, errors.New("Недопустимый символ в пути папки")
		}
		dirs = append(dirs, dir)
	}
	return dirs, nil
}

type accessLoadedMsg struct {
	host   string
	seq    uint64
	grants []nodeclient.GrantView
	err    error
}

type accessMutatedMsg struct {
	host          string
	op            string
	id            string
	grant         nodeclient.GrantView
	hasGrant      bool
	copyAttempted bool
	copyErr       error
	err           error
}

type accessCopiedMsg struct {
	label string
	text  string
	err   error
}

type accessDirBrowseMsg struct {
	host    string
	listing nodeclient.FolderListing
	err     error
}

// AccessModel implements the interactive Bubble Tea «Доступы» Access Control TUI.
// It runs standalone via RunAccess or embedded inside Model as an overlay modal.
type AccessModel struct {
	nodes          []config.Server
	nodeIndex      int
	theme          string
	standalone     bool
	w, h           int
	motion         motion
	mode           accessMode
	grants         []nodeclient.GrantView
	index          int
	loading        bool
	busy           bool
	mutated        bool
	loadSeq        uint64
	status         string
	err            string
	toastMsg       string
	toastIsErr     bool
	toastUntil     time.Time
	toastDur       time.Duration
	form           accessForm
	editForm       accessEditForm
	invite         nodeclient.GrantView
	inviteCopyNote string
	inviteShowQR   bool
	printOnExit    string
	confirmID      string
	confirmLabel   string
	confirmPurge   bool
	browseReturn   accessMode
	browsePath     string
	browseParent   string
	browseDirs     []string
	browseIndex    int
	browseLoading  bool
	copyFn         func(string) error
}

var _ tea.Model = (*AccessModel)(nil)

func nodeServers(c config.Config) []config.Server {
	var out []config.Server
	for _, h := range c.Servers {
		if h.IsNode() {
			out = append(out, h)
		}
	}
	return out
}

func newAccessModel(c config.Config, host string, standalone bool) (*AccessModel, error) {
	nodes := nodeServers(c)
	if len(nodes) == 0 {
		return nil, errors.New("нет подключённых HTTPS-узлов; сначала выполните srv join <link>")
	}
	idx := 0
	if host != "" {
		srv, ok := c.Host(host)
		if !ok {
			return nil, fmt.Errorf("сервер %q не найден в конфиге", host)
		}
		if !srv.IsNode() {
			return nil, fmt.Errorf("сервер %q не подключён как HTTPS-узел (выполните srv join)", host)
		}
		for i, n := range nodes {
			if n.Host == host {
				idx = i
				break
			}
		}
	}
	th := c.Theme
	if th == "" {
		th = config.Themes[0]
	}
	return &AccessModel{
		nodes:      nodes,
		nodeIndex:  idx,
		theme:      th,
		standalone: standalone,
		w:          100,
		h:          28,
		form:       newAccessForm(),
	}, nil
}

// RunAccess launches the standalone interactive Access Control TUI for host
// (or the first configured HTTPS node when host is empty).
func RunAccess(c config.Config, host string) error {
	am, err := newAccessModel(c, host, true)
	if err != nil {
		return err
	}
	p := tea.NewProgram(am, tea.WithAltScreen(), tea.WithFPS(60), tea.WithReportFocus(), tea.WithMouseCellMotion())
	final, err := p.Run()
	if err != nil {
		return err
	}
	if m, ok := final.(*AccessModel); ok && m.printOnExit != "" {
		fmt.Fprint(os.Stdout, m.printOnExit)
	}
	return nil
}

func (a *AccessModel) currentServer() config.Server {
	return a.nodes[a.nodeIndex]
}

func (a *AccessModel) currentHost() string {
	return a.nodes[a.nodeIndex].Host
}

func (a *AccessModel) setToast(msg string, isErr bool) {
	a.toastMsg = msg
	a.toastIsErr = isErr
	a.toastDur = accessToastDuration
	a.toastUntil = time.Now().Add(accessToastDuration)
}

func (a *AccessModel) toastProgress() float64 {
	if a.toastMsg == "" || a.toastDur <= 0 {
		return 0
	}
	rem := time.Until(a.toastUntil)
	if rem <= 0 {
		return 0
	}
	p := float64(rem) / float64(a.toastDur)
	if p > 1 {
		return 1
	}
	return p
}

func (a *AccessModel) Init() tea.Cmd {
	if a.standalone && !AnimDisabled() {
		return tea.Batch(a.loadGrants(), nextAmbientTick())
	}
	return a.loadGrants()
}

func (a *AccessModel) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch v := msg.(type) {
	case tea.WindowSizeMsg:
		a.w, a.h = max(0, v.Width), max(0, v.Height)
		return a, tea.ClearScreen
	case tea.BlurMsg:
		a.motion.paused = true
		return a, nil
	case tea.FocusMsg:
		a.motion.paused = false
		if a.standalone && !AnimDisabled() {
			return a, nextAmbientTick()
		}
		return a, nil
	case ambientTickMsg:
		a.motion.stepAmbient(v.at)
		if a.standalone && !a.motion.paused && !AnimDisabled() {
			return a, nextAmbientTick()
		}
		return a, nil
	case tea.KeyMsg:
		if v.String() == "ctrl+c" {
			return a, tea.Quit
		}
		closeModal, cmd := a.handleKey(v)
		if closeModal && a.standalone {
			return a, tea.Quit
		}
		return a, cmd
	case tea.MouseMsg:
		if v.Action != tea.MouseActionPress {
			return a, nil
		}
		if v.Button == tea.MouseButtonWheelUp {
			a.move(-1)
			return a, nil
		}
		if v.Button == tea.MouseButtonWheelDown {
			a.move(1)
			return a, nil
		}
		if v.Button == tea.MouseButtonLeft {
			if r, ok := a.scene().at(v.X, v.Y); ok {
				closeModal, cmd := a.handleMouse(r)
				if closeModal && a.standalone {
					return a, tea.Quit
				}
				return a, cmd
			}
		}
		return a, nil
	case accessLoadedMsg, accessMutatedMsg, accessCopiedMsg, accessDirBrowseMsg:
		return a, a.handleMsg(v)
	}
	return a, nil
}

func (a *AccessModel) View() string {
	return terminal.FrameView(a.scene().lines, a.w, a.h)
}

func (a *AccessModel) scene() *canvas {
	c := &canvas{
		auto:   a.theme == "auto",
		motion: a.motion,
		w:      a.w,
		h:      a.h,
		lines:  make([]string, a.h),
		p:      theme.All[a.theme],
	}
	if a.w == 0 || a.h == 0 {
		return c
	}
	a.draw(c)
	return c
}

func (a *AccessModel) loadGrants() tea.Cmd {
	a.loadSeq++
	seq := a.loadSeq
	srv := a.currentServer()
	a.loading = true
	a.err = ""
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		grants, err := nodeclient.For(srv).ListGrants(ctx)
		return accessLoadedMsg{host: srv.Host, seq: seq, grants: grants, err: err}
	}
}

func (a *AccessModel) switchNode(delta int) tea.Cmd {
	return a.selectNodeIndex(cycle(a.nodeIndex, delta, len(a.nodes)))
}

func (a *AccessModel) selectNodeIndex(idx int) tea.Cmd {
	if len(a.nodes) <= 1 || idx < 0 || idx >= len(a.nodes) || idx == a.nodeIndex || a.busy {
		return nil
	}
	a.nodeIndex = idx
	a.grants = nil
	a.index = 0
	a.status = ""
	a.err = ""
	return a.loadGrants()
}

func (a *AccessModel) move(d int) {
	if a.mode != accessModeList || len(a.grants) == 0 {
		return
	}
	a.index = cycle(a.index, d, len(a.grants))
	a.motion.cursor = time.Now()
}

func (a *AccessModel) selectByID(id string) {
	for i, g := range a.grants {
		if g.ID == id {
			a.index = i
			a.motion.cursor = time.Now()
			return
		}
	}
	a.index = max(0, min(a.index, len(a.grants)-1))
}

func (a *AccessModel) upsertGrant(g nodeclient.GrantView) {
	for i := range a.grants {
		if a.grants[i].ID == g.ID {
			a.grants[i] = g
			a.index = i
			return
		}
	}
	a.grants = append(a.grants, g)
	a.index = len(a.grants) - 1
}

func (a *AccessModel) removeGrant(id string) {
	for i := range a.grants {
		if a.grants[i].ID == id {
			a.grants = append(a.grants[:i], a.grants[i+1:]...)
			break
		}
	}
	a.index = max(0, min(a.index, len(a.grants)-1))
}

func grantJoinCmd(g nodeclient.GrantView) string {
	if g.JoinCmd != "" {
		return g.JoinCmd
	}
	if g.WebURL != "" {
		return "srv join '" + g.WebURL + "'"
	}
	return ""
}

func (a *AccessModel) copyFunc() func(string) error {
	if a.copyFn != nil {
		return a.copyFn
	}
	return launcher.Copy
}

func (a *AccessModel) copyGrantCmd(g nodeclient.GrantView) tea.Cmd {
	joinCmd := grantJoinCmd(g)
	if joinCmd == "" {
		a.status = "Команда srv join недоступна для этого доступа"
		a.setToast(a.status, true)
		return nil
	}
	fn := a.copyFunc()
	return func() tea.Msg {
		return accessCopiedMsg{label: "srv join", text: joinCmd, err: fn(joinCmd)}
	}
}

func (a *AccessModel) copyGrantWebURL(g nodeclient.GrantView) tea.Cmd {
	if g.WebURL == "" {
		a.status = "Web URL недоступен для этого доступа"
		a.setToast(a.status, true)
		return nil
	}
	fn := a.copyFunc()
	webURL := g.WebURL
	return func() tea.Msg {
		return accessCopiedMsg{label: "Web URL", text: webURL, err: fn(webURL)}
	}
}

func (a *AccessModel) copySelected() tea.Cmd {
	if len(a.grants) == 0 {
		return nil
	}
	return a.copyGrantCmd(a.grants[a.index])
}

func (a *AccessModel) openQR() {
	if a.busy || len(a.grants) == 0 {
		return
	}
	a.invite = a.grants[a.index]
	a.inviteCopyNote = ""
	a.inviteShowQR = true
	a.mode = accessModeQR
}

func (a *AccessModel) openEdit() {
	if a.busy || len(a.grants) == 0 {
		return
	}
	a.editForm = newAccessEditForm(a.grants[a.index])
	a.mode = accessModeEdit
}

func (a *AccessModel) grantActionCmd(op, id, status string, fn func(context.Context, *nodeclient.Client) (nodeclient.GrantView, error), copyInvite bool) tea.Cmd {
	a.busy = true
	a.err = ""
	a.status = status
	srv := a.currentServer()
	copyFn := a.copyFunc()
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		g, err := fn(ctx, nodeclient.For(srv))
		msg := accessMutatedMsg{host: srv.Host, op: op, id: id, grant: g, hasGrant: err == nil && g.ID != "", err: err}
		if err == nil && copyInvite {
			if joinCmd := grantJoinCmd(g); joinCmd != "" {
				msg.copyAttempted = true
				msg.copyErr = copyFn(joinCmd)
			}
		}
		return msg
	}
}

func (a *AccessModel) submitCreate() tea.Cmd {
	if a.busy {
		return nil
	}
	req, err := a.form.toRequest()
	if err != nil {
		a.form.err = err.Error()
		return nil
	}
	a.form.err = ""
	return a.grantActionCmd("create", req.ID, "Создание доступа…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return c.CreateGrant(ctx, req)
	}, true)
}

func (a *AccessModel) submitEdit() tea.Cmd {
	if a.busy || a.editForm.id == "" {
		return nil
	}
	req, err := a.editForm.toRequest()
	if err != nil {
		a.editForm.err = err.Error()
		return nil
	}
	a.editForm.err = ""
	id := a.editForm.id
	return a.grantActionCmd("edit", id, "Сохранение настроек…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return c.UpdateGrant(ctx, id, req)
	}, false)
}

func (a *AccessModel) togglePause() tea.Cmd {
	if a.busy || len(a.grants) == 0 {
		return nil
	}
	g := a.grants[a.index]
	nextStatus := "paused"
	if g.Status != "active" {
		nextStatus = "active"
	}
	return a.grantActionCmd("toggle", g.ID, "Обновление статуса…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return c.UpdateGrant(ctx, g.ID, nodeclient.UpdateGrantRequest{Status: &nextStatus})
	}, false)
}

func (a *AccessModel) kickSelected() tea.Cmd {
	if a.busy || len(a.grants) == 0 {
		return nil
	}
	g := a.grants[a.index]
	return a.grantActionCmd("kick", g.ID, "Отключение сессий…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return nodeclient.GrantView{}, c.KickGrant(ctx, g.ID)
	}, false)
}

func (a *AccessModel) rotateSelected() tea.Cmd {
	if a.busy || len(a.grants) == 0 {
		return nil
	}
	g := a.grants[a.index]
	return a.grantActionCmd("rotate", g.ID, "Перевыпуск токена…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return c.RotateGrant(ctx, g.ID)
	}, true)
}

func (a *AccessModel) openDeleteConfirm() {
	if a.busy || len(a.grants) == 0 {
		return
	}
	g := a.grants[a.index]
	a.confirmID = g.ID
	a.confirmLabel = g.Label
	a.confirmPurge = false
	a.mode = accessModeConfirmDelete
}

func (a *AccessModel) submitDelete() tea.Cmd {
	if a.busy || a.confirmID == "" {
		return nil
	}
	id, purge := a.confirmID, a.confirmPurge
	return a.grantActionCmd("delete", id, "Удаление доступа…", func(ctx context.Context, c *nodeclient.Client) (nodeclient.GrantView, error) {
		return nodeclient.GrantView{}, c.DeleteGrant(ctx, id, purge)
	}, false)
}

func (a *AccessModel) handleMsg(msg tea.Msg) tea.Cmd {
	switch v := msg.(type) {
	case accessLoadedMsg:
		if v.host != a.currentHost() || v.seq != a.loadSeq {
			return nil
		}
		a.loading = false
		if v.err != nil {
			var apiErr *nodeclient.APIError
			if errors.As(v.err, &apiErr) && apiErr.StatusCode == 404 {
				a.err = "Доступы доступны только владельцу сервера (нужен owner-токен)"
			} else {
				a.err = command.Clean(v.err.Error())
			}
			a.setToast("✕ "+a.err, true)
			return nil
		}
		a.err = ""
		selectedID := ""
		if len(a.grants) > 0 && a.index >= 0 && a.index < len(a.grants) {
			selectedID = a.grants[a.index].ID
		}
		a.grants = v.grants
		if selectedID != "" {
			a.selectByID(selectedID)
		} else {
			a.index = 0
		}
	case accessMutatedMsg:
		a.busy = false
		if v.err != nil {
			errMsg := command.Clean(v.err.Error())
			switch a.mode {
			case accessModeCreate:
				a.form.err = errMsg
			case accessModeEdit:
				a.editForm.err = errMsg
			default:
				a.err = errMsg
				a.mode = accessModeList
			}
			a.status = ""
			a.setToast("✕ "+errMsg, true)
			return nil
		}
		if v.host != a.currentHost() {
			return nil
		}
		a.err = ""
		a.mutated = true
		if v.hasGrant {
			a.upsertGrant(v.grant)
		}
		switch v.op {
		case "create", "rotate":
			a.invite = v.grant
			a.inviteShowQR = false
			a.mode = accessModeInvite
			if v.copyAttempted && v.copyErr == nil {
				a.inviteCopyNote = "✓ Команда srv join скопирована в буфер"
			} else if v.copyAttempted {
				a.inviteCopyNote = "Нажмите c чтобы скопировать команду srv join"
			} else {
				a.inviteCopyNote = ""
			}
			if v.op == "create" {
				a.status = fmt.Sprintf("✓ Доступ «%s» создан", v.grant.ID)
			} else {
				a.status = fmt.Sprintf("✓ Токен «%s» перевыпущен", v.grant.ID)
			}
			a.setToast(a.status, false)
		case "edit":
			a.mode = accessModeList
			a.status = fmt.Sprintf("✓ Настройки «%s» сохранены", v.grant.ID)
			a.setToast(a.status, false)
		case "toggle":
			if v.grant.Status == "active" {
				a.status = fmt.Sprintf("✓ Доступ «%s» включён", v.grant.ID)
			} else {
				a.status = fmt.Sprintf("⏸ Доступ «%s» на паузе", v.grant.ID)
			}
			a.setToast(a.status, false)
		case "kick":
			a.status = fmt.Sprintf("✓ Сессии «%s» отключены", v.id)
			a.setToast(a.status, false)
			return a.loadGrants()
		case "delete":
			a.removeGrant(v.id)
			a.mode = accessModeList
			a.status = fmt.Sprintf("✓ Доступ «%s» удалён", v.id)
			a.setToast(a.status, false)
		}
	case accessCopiedMsg:
		if v.err != nil {
			a.status = "Буфер недоступен · " + command.Clean(v.err.Error())
			a.setToast(a.status, true)
			if a.mode == accessModeInvite || a.mode == accessModeQR {
				a.inviteCopyNote = "Буфер недоступен — скопируйте вручную"
			}
			return nil
		}
		a.status = "✓ Скопировано: " + v.text
		a.setToast("✓ Скопировано ("+v.label+")", false)
		if a.mode == accessModeInvite || a.mode == accessModeQR {
			a.inviteCopyNote = "✓ " + v.label + " скопировано в буфер"
		}
	case accessDirBrowseMsg:
		a.browseLoading = false
		if v.host != a.currentHost() {
			return nil
		}
		if v.err != nil {
			a.err = command.Clean(v.err.Error())
			a.setToast("Ошибка каталога: "+a.err, true)
			return nil
		}
		a.err = ""
		a.browsePath = v.listing.Path
		a.browseParent = v.listing.Parent
		a.browseDirs = v.listing.Dirs
		a.browseIndex = 0
	}
	return nil
}

func (a *AccessModel) openAccessDirBrowse(ret accessMode, startPath string) tea.Cmd {
	a.browseReturn = ret
	a.mode = accessModeBrowseDir
	if strings.TrimSpace(startPath) == "" {
		startPath = "/"
	}
	a.browsePath = startPath
	a.browseParent = ""
	a.browseDirs = nil
	a.browseIndex = 0
	a.browseLoading = true
	a.err = ""
	srv := a.currentServer()
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		listing, err := nodeclient.For(srv).ListDirs(ctx, startPath)
		return accessDirBrowseMsg{host: srv.Host, listing: listing, err: err}
	}
}

func (a *AccessModel) appendBrowsedDir(dir string) {
	dir = strings.TrimSpace(dir)
	if dir == "" {
		return
	}
	target := &a.form.dirs
	if a.browseReturn == accessModeEdit {
		target = &a.editForm.dirs
	}
	parts := strings.Split(*target, ",")
	var kept []string
	for _, p := range parts {
		p = strings.TrimSpace(p)
		if p == "" {
			continue
		}
		if p == dir {
			return
		}
		kept = append(kept, p)
	}
	kept = append(kept, dir)
	*target = strings.Join(kept, ", ")
}

func (a *AccessModel) browseDirKey(e tea.KeyMsg) tea.Cmd {
	k := e.String()
	hasParent := a.browseParent != "" && a.browseParent != a.browsePath
	total := len(a.browseDirs)
	if hasParent {
		total++
	}
	switch k {
	case "esc", "q":
		a.mode = a.browseReturn
		return nil
	case "up", "k":
		if total > 0 {
			a.browseIndex = cycle(a.browseIndex, -1, total)
		}
	case "down", "j":
		if total > 0 {
			a.browseIndex = cycle(a.browseIndex, 1, total)
		}
	case "backspace", "left", "h":
		if hasParent {
			return a.openAccessDirBrowse(a.browseReturn, a.browseParent)
		}
	case " ", "ctrl+s":
		a.appendBrowsedDir(a.browsePath)
		a.setToast("✓ Добавлена папка "+a.browsePath, false)
		a.mode = a.browseReturn
		return nil
	case "enter", "right", "l":
		if total == 0 {
			a.appendBrowsedDir(a.browsePath)
			a.mode = a.browseReturn
			return nil
		}
		idx := a.browseIndex
		if hasParent {
			if idx == 0 {
				return a.openAccessDirBrowse(a.browseReturn, a.browseParent)
			}
			idx--
		}
		if idx >= 0 && idx < len(a.browseDirs) {
			next := strings.TrimRight(a.browsePath, "/") + "/" + a.browseDirs[idx]
			if a.browsePath == "/" {
				next = "/" + a.browseDirs[idx]
			}
			return a.openAccessDirBrowse(a.browseReturn, next)
		}
	}
	return nil
}

func (a *AccessModel) drawBrowseDir(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2
	row := top

	c.put(left, row, theme.Bold(ansi.Truncate("📂 Выбор папки · "+a.browsePath, inner, "…"), c.p.Accent))
	row += 2

	listBottom := bottom - 2
	if a.browseLoading {
		if row < listBottom {
			c.put(left, row, theme.Paint(BrailleSpinner(c.motion.ambient)+" Загрузка каталогов…", c.p.Muted))
		}
	} else {
		hasParent := a.browseParent != "" && a.browseParent != a.browsePath
		var entries []string
		if hasParent {
			entries = append(entries, "↑ .. ("+a.browseParent+")")
		}
		for _, d := range a.browseDirs {
			entries = append(entries, "▸ "+d)
		}
		if len(entries) == 0 && row < listBottom {
			c.put(left, row, theme.Paint("Подпапок нет — нажмите Space чтобы выбрать "+a.browsePath, c.p.Muted))
		} else {
			capRows := max(1, listBottom-row)
			start := offset(a.browseIndex, len(entries), capRows)
			for i := start; i < min(len(entries), start+capRows); i++ {
				line := ansi.Truncate(entries[i], inner-2, "…")
				if i == a.browseIndex {
					c.put(box.x+1, row, theme.Selected(fit("▸ "+line, box.w-2), c.p))
				} else {
					c.put(box.x+1, row, theme.Paint(fit("  "+line, box.w-2), c.p.Text))
				}
				row++
			}
		}
	}

	fy := bottom - 1
	c.put(left, fy, theme.Paint(ansi.Truncate("Enter открыть  Space выбрать текущую ("+a.browsePath+")  ← вверх  Esc назад", end-left, "…"), c.p.Muted))
}

func (a *AccessModel) handleKey(e tea.KeyMsg) (closeModal bool, cmd tea.Cmd) {
	k := e.String()
	switch a.mode {
	case accessModeCreate:
		return false, a.createKey(e)
	case accessModeEdit:
		return false, a.editKey(e)
	case accessModeBrowseDir:
		return false, a.browseDirKey(e)
	case accessModeInvite, accessModeQR:
		switch k {
		case "esc", "enter":
			a.mode = accessModeList
		case "q", "Q":
			if a.mode == accessModeQR && !a.inviteShowQR {
				a.inviteShowQR = true
			} else if a.mode == accessModeInvite {
				a.inviteShowQR = !a.inviteShowQR
			} else {
				a.mode = accessModeList
			}
		case "1", "i", "I":
			return false, a.copyTextCmd(grantInstallCmd(a.invite), "Установка (Linux/macOS)")
		case "2", "w", "W":
			return false, a.copyTextCmd(grantInstallWinCmd(a.invite), "Установка (Windows)")
		case "3", "c", "C":
			return false, a.copyGrantCmd(a.invite)
		case "4", "u", "U":
			return false, a.copyGrantWebURL(a.invite)
		case "s", "S":
			if a.standalone {
				a.printOnExit = formatPlainInvite(a.invite)
				return true, tea.Quit
			}
		}
		return false, nil
	case accessModeConfirmDelete:
		switch k {
		case "esc", "n", "N":
			a.mode = accessModeList
		case " ":
			a.confirmPurge = !a.confirmPurge
		case "y", "Y", "enter":
			return false, a.submitDelete()
		}
		return false, nil
	}

	switch k {
	case "esc", "Q":
		return true, nil
	case "q":
		if len(a.grants) > 0 {
			a.openQR()
			return false, nil
		}
		return true, nil
	case "up", "k":
		if k == "k" {
			return false, a.kickSelected()
		}
		a.move(-1)
	case "down", "j":
		a.move(1)
	case "pgup", "home":
		a.index = 0
	case "pgdown", "end":
		if len(a.grants) > 0 {
			a.index = len(a.grants) - 1
		}
	case "tab", "right":
		return false, a.switchNode(1)
	case "shift+tab", "left":
		return false, a.switchNode(-1)
	case "n", "N":
		if !a.busy {
			a.mode = accessModeCreate
			a.form = newAccessForm()
		}
	case "e", "E":
		a.openEdit()
	case "p", "P":
		return false, a.togglePause()
	case "K":
		return false, a.kickSelected()
	case "r":
		return false, a.rotateSelected()
	case "R":
		return false, a.loadGrants()
	case "c", "C":
		return false, a.copySelected()
	case "x", "X", "delete":
		a.openDeleteConfirm()
	}
	return false, nil
}

func (a *AccessModel) createKey(e tea.KeyMsg) tea.Cmd {
	k := e.String()
	if k == "esc" {
		a.mode = accessModeList
		a.form.err = ""
		return nil
	}
	if a.busy {
		return nil
	}
	switch k {
	case "tab", "down":
		a.form.field = cycle(a.form.field, 1, 4)
	case "shift+tab", "up":
		a.form.field = cycle(a.form.field, -1, 4)
	case "ctrl+b":
		return a.openAccessDirBrowse(accessModeCreate, "/")
	case "ctrl+s":
		return a.submitCreate()
	case "enter":
		if a.form.field < 3 {
			a.form.field++
			return nil
		}
		return a.submitCreate()
	default:
		if a.form.field == 1 {
			switch k {
			case "left", "h":
				a.form.setPreset(a.form.preset - 1)
			case "right", "l", " ":
				a.form.setPreset(a.form.preset + 1)
			case "1", "2", "3":
				a.form.setPreset(int(k[0] - '1'))
			}
			return nil
		}
		var target *string
		switch a.form.field {
		case 0:
			target = &a.form.id
		case 2:
			target = &a.form.dirs
		case 3:
			target = &a.form.ram
		}
		if target != nil && edit(target, e) {
			if a.form.field == 0 {
				a.form.id = strings.ToLower(a.form.id)
			} else if a.form.field == 3 {
				a.form.ramEdited = true
			}
			a.form.err = ""
		}
	}
	return nil
}

func (a *AccessModel) editKey(e tea.KeyMsg) tea.Cmd {
	k := e.String()
	if k == "esc" {
		a.mode = accessModeList
		a.editForm.err = ""
		return nil
	}
	if a.busy {
		return nil
	}
	switch k {
	case "tab", "down":
		a.editForm.field = cycle(a.editForm.field, 1, accessEditFieldCount)
	case "shift+tab", "up":
		a.editForm.field = cycle(a.editForm.field, -1, accessEditFieldCount)
	case "ctrl+b":
		return a.openAccessDirBrowse(accessModeEdit, "/")
	case "ctrl+s":
		return a.submitEdit()
	case "enter":
		if a.editForm.field < accessEditFieldCount-1 {
			a.editForm.field++
			return nil
		}
		return a.submitEdit()
	default:
		if a.editForm.field < 4 {
			switch k {
			case " ", "left", "right", "h", "l":
				a.editForm.toggleField(a.editForm.field)
			}
			return nil
		}
		var target *string
		switch a.editForm.field {
		case 4:
			target = &a.editForm.agents
		case 5:
			target = &a.editForm.isolatedAgents
		case 6:
			target = &a.editForm.dirs
		case 7:
			target = &a.editForm.memoryMB
		case 8:
			target = &a.editForm.cpuPercent
		case 9:
			target = &a.editForm.maxSessions
		}
		if target != nil && edit(target, e) {
			a.editForm.err = ""
		}
	}
	return nil
}

func (a *AccessModel) handleMouse(r Ref) (closeModal bool, cmd tea.Cmd) {
	switch r.Area {
	case "access-node":
		idx, err := strconv.Atoi(r.Key)
		if err == nil {
			return false, a.selectNodeIndex(idx)
		}
	case "access-row":
		a.selectByID(r.Key)
	case "access-act":
		switch r.Key {
		case "n":
			if !a.busy {
				a.mode = accessModeCreate
				a.form = newAccessForm()
			}
		case "e":
			a.openEdit()
		case "p":
			return false, a.togglePause()
		case "k":
			return false, a.kickSelected()
		case "r":
			return false, a.rotateSelected()
		case "q":
			a.openQR()
		case "c":
			return false, a.copySelected()
		case "x":
			a.openDeleteConfirm()
		case "R":
			return false, a.loadGrants()
		case "esc":
			return true, nil
		}
	case "access-field":
		f, _ := strconv.Atoi(r.Key)
		a.form.field = max(0, min(3, f))
	case "access-preset":
		idx, _ := strconv.Atoi(r.Key)
		a.form.field = 1
		a.form.setPreset(idx)
	case "access-submit":
		return false, a.submitCreate()
	case "access-cancel":
		a.mode = accessModeList
		a.form.err = ""
	case "access-edit-field":
		f, _ := strconv.Atoi(r.Key)
		a.editForm.field = max(0, min(accessEditFieldCount-1, f))
		if a.editForm.field < 4 {
			a.editForm.toggleField(a.editForm.field)
		}
	case "access-edit-submit":
		return false, a.submitEdit()
	case "access-edit-cancel":
		a.mode = accessModeList
		a.editForm.err = ""
	case "access-invite-copy":
		return false, a.copyGrantCmd(a.invite)
	case "access-invite-url":
		return false, a.copyGrantWebURL(a.invite)
	case "access-invite-install":
		return false, a.copyTextCmd(grantInstallCmd(a.invite), "Установка (Linux/macOS)")
	case "access-invite-win":
		return false, a.copyTextCmd(grantInstallWinCmd(a.invite), "Установка (Windows)")
	case "access-invite-qr":
		a.inviteShowQR = !a.inviteShowQR
	case "access-invite-stdout":
		if a.standalone {
			a.printOnExit = formatPlainInvite(a.invite)
			return true, tea.Quit
		}
	case "access-invite-done":
		a.mode = accessModeList
	case "access-purge":
		a.confirmPurge = !a.confirmPurge
	case "access-confirm-del":
		return false, a.submitDelete()
	case "access-confirm-cancel":
		a.mode = accessModeList
	}
	return false, nil
}

func isGrantActive(g nodeclient.GrantView) bool {
	if g.Status != "active" {
		return false
	}
	return g.ExpiresAt == 0 || time.Now().Unix() < g.ExpiresAt
}

func dangerColor(p theme.Palette) string {
	if p.Danger != "" {
		return p.Danger
	}
	return p.Warn
}

func grantBadge(g nodeclient.GrantView, p theme.Palette) (text, color string) {
	switch g.Status {
	case "paused":
		return "⏸ Пауза", p.Warn
	case "revoked":
		return "✕ Отозван", dangerColor(p)
	}
	if g.ExpiresAt > 0 && time.Now().Unix() >= g.ExpiresAt {
		return "✕ Истёк", p.Warn
	}
	return "● Активен", p.Good
}

func grantStatusOrb(g nodeclient.GrantView, tick int, p theme.Palette) (glyph, color string) {
	switch g.Status {
	case "paused":
		return "⏸", p.Warn
	case "revoked":
		return "✕", dangerColor(p)
	}
	if g.ExpiresAt > 0 && time.Now().Unix() >= g.ExpiresAt {
		return "✕", p.Warn
	}
	if !AnimDisabled() && g.Sessions > 0 && (tick/3)%2 == 1 {
		return "◉", p.Good
	}
	return "●", p.Good
}

func formatBytes(b uint64) string {
	if b == 0 {
		return "0 МБ"
	}
	mb := float64(b) / (1024 * 1024)
	if mb >= 1024 {
		return fmt.Sprintf("%.1f ГБ", mb/1024)
	}
	if mb >= 10 {
		return fmt.Sprintf("%d МБ", int(math.Round(mb)))
	}
	return fmt.Sprintf("%.1f МБ", mb)
}

func formatLimitMB(mb int) string {
	if mb <= 0 {
		return ""
	}
	if mb >= 1024 && mb%1024 == 0 {
		return fmt.Sprintf("%d ГБ", mb/1024)
	}
	if mb >= 1024 {
		return fmt.Sprintf("%.1f ГБ", float64(mb)/1024)
	}
	return fmt.Sprintf("%d МБ", mb)
}

func formatCPUTime(usec uint64) string {
	if usec == 0 {
		return "0с"
	}
	sec := float64(usec) / 1e6
	if sec < 10 {
		return fmt.Sprintf("%.1fс", sec)
	}
	if sec < 60 {
		return fmt.Sprintf("%dс", int(math.Round(sec)))
	}
	min := int(sec) / 60
	rem := int(math.Round(sec)) % 60
	if min < 60 {
		return fmt.Sprintf("%dм %dс", min, rem)
	}
	return fmt.Sprintf("%dч %dм", min/60, min%60)
}

func grantRAMUsedMB(g nodeclient.GrantView) float64 {
	if g.Stats == nil {
		return 0
	}
	return float64(g.Stats.MemoryBytes) / (1024 * 1024)
}

func formatGrantRAM(g nodeclient.GrantView) string {
	if g.Stats != nil {
		used := formatBytes(g.Stats.MemoryBytes)
		if g.MemoryMB > 0 {
			return "RAM " + used + "/" + formatLimitMB(g.MemoryMB)
		}
		return "RAM " + used
	}
	if g.MemoryMB > 0 {
		return "RAM лим." + formatLimitMB(g.MemoryMB)
	}
	return "RAM —"
}

func formatGrantRAMShort(g nodeclient.GrantView) string {
	if g.Stats != nil {
		used := formatBytes(g.Stats.MemoryBytes)
		if g.MemoryMB > 0 {
			return used + "/" + formatLimitMB(g.MemoryMB)
		}
		return used
	}
	if g.MemoryMB > 0 {
		return "лим." + formatLimitMB(g.MemoryMB)
	}
	return "—"
}

func formatGrantCPU(g nodeclient.GrantView) string {
	if g.Stats != nil {
		s := "CPU " + formatCPUTime(g.Stats.CPUUsec)
		if g.CPUPercent > 0 {
			s += fmt.Sprintf(" (%d%%)", g.CPUPercent)
		}
		return s
	}
	if g.CPUPercent > 0 {
		return fmt.Sprintf("CPU %d%%", g.CPUPercent)
	}
	return "CPU —"
}

func formatGrantAgents(g nodeclient.GrantView) string {
	var base string
	if g.AllowedAgents == nil {
		base = "все"
	} else if len(g.AllowedAgents) == 0 {
		base = "нет"
	} else {
		base = strings.Join(g.AllowedAgents, ",")
	}
	if g.ReadOnly {
		base = "[просмотр] " + base
	}
	if g.AllowShell {
		base += "+shell"
	}
	return base
}

func formatGrantDirs(g nodeclient.GrantView) string {
	if len(g.AllowedDirs) == 0 {
		return "~"
	}
	return strings.Join(g.AllowedDirs, ",")
}

func grantDisplayName(id, label string) string {
	if label != "" {
		return id + " (" + label + ")"
	}
	return id
}

func (a *AccessModel) frameTitle() string {
	title := "Доступы · " + a.currentHost()
	if a.mode == accessModeList && len(a.grants) > 0 {
		title += fmt.Sprintf("   %d/%d", a.index+1, len(a.grants))
	}
	return title
}

func (a *AccessModel) draw(c *canvas) {
	width := min(c.w-2, 144)
	height := min(c.h-2, 38)
	if a.standalone {
		width = min(c.w-2, 156)
		height = min(c.h-2, 42)
	}
	if width < 24 || height < 8 {
		c.put(0, 0, theme.Paint("Увеличьте окно для управления доступами", c.p.Muted))
		return
	}
	x := (c.w - width) / 2
	y := (c.h - height) / 2
	box := rect{x, y, width, height}
	c.frame(box, a.frameTitle(), true)
	c.target(box, Ref{Area: "modal-bg"})

	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2
	tick := c.motion.ambient

	activeCount, totalSessions, totalLimitMB := 0, 0, 0
	var totalRAMBytes uint64
	for _, g := range a.grants {
		if isGrantActive(g) {
			activeCount++
		}
		totalSessions += g.Sessions
		totalLimitMB += g.MemoryMB
		if g.Stats != nil {
			totalRAMBytes += g.Stats.MemoryBytes
		}
	}

	ramSummary := formatBytes(totalRAMBytes)
	if totalLimitMB > 0 {
		ramSummary += "/" + formatLimitMB(totalLimitMB)
	}
	summary := fmt.Sprintf("%d/%d акт. · %d сес. · RAM %s", activeCount, len(a.grants), totalSessions, ramSummary)

	// Row 1 inside frame: AnimatedCrest + server pills + summary.
	crest := AnimatedCrest("SRV · ДОСТУПЫ", float64(tick)*0.18, c.p)
	crestW := ansi.StringWidth(crest)
	nx := left
	if crestW+14 <= inner {
		c.put(nx, box.y+1, crest)
		nx += crestW + 2
	}
	for i, n := range a.nodes {
		lbl := "[" + n.Host + "]"
		rendered := theme.Paint(lbl, c.p.Muted)
		if i == a.nodeIndex {
			lbl = "[" + n.Host + " ●]"
			rendered = theme.Bold(lbl, c.p.Accent)
		}
		pw := ansi.StringWidth(lbl)
		if nx+pw > end {
			break
		}
		c.put(nx, box.y+1, rendered)
		c.target(rect{nx, box.y + 1, pw, 1}, Ref{Area: "access-node", Key: strconv.Itoa(i)})
		nx += pw + 1
	}
	sumW := ansi.StringWidth(summary)
	summaryPlaced := false
	if end-nx >= sumW+1 {
		c.put(end-sumW, box.y+1, theme.Paint(summary, c.p.Muted))
		summaryPlaced = true
	}

	// Row 2 inside frame: loading/busy spinner, error, overflow summary, or divider.
	statusY := box.y + 2
	switch {
	case a.err != "":
		c.put(left, statusY, theme.Paint(ansi.Truncate("✕ "+a.err, inner, "…"), dangerColor(c.p)))
	case a.busy:
		c.put(left, statusY, theme.Paint(ansi.Truncate(BrailleSpinner(tick)+" "+a.status, inner, "…"), c.p.Accent))
	case a.loading:
		c.put(left, statusY, theme.Paint(ansi.Truncate(BrailleSpinner(tick)+" Загрузка доступов…", inner, "…"), c.p.Muted))
	case !summaryPlaced:
		c.put(left, statusY, theme.Paint(ansi.Truncate(summary, inner, "…"), c.p.Muted))
	default:
		c.put(left, statusY, theme.Paint(strings.Repeat("─", inner), c.p.Line))
	}

	contentTop := box.y + 3
	contentBottom := box.y + box.h - 1

	// Reserve bottom row for decaying ToastBar when active.
	if prog := a.toastProgress(); prog > 0 && contentBottom-contentTop > 4 {
		toastText := ansi.Truncate(a.toastMsg, max(12, inner-12), "…")
		c.put(left, contentBottom-1, ToastBar(toastText, prog, a.toastIsErr, c.p))
		contentBottom--
	}

	switch a.mode {
	case accessModeCreate:
		a.drawCreate(c, box, contentTop, contentBottom)
	case accessModeEdit:
		a.drawEdit(c, box, contentTop, contentBottom)
	case accessModeInvite, accessModeQR:
		a.drawInvite(c, box, contentTop, contentBottom)
	case accessModeConfirmDelete:
		a.drawConfirmDelete(c, box, contentTop, contentBottom)
	case accessModeBrowseDir:
		a.drawBrowseDir(c, box, contentTop, contentBottom)
	default:
		a.drawList(c, box, contentTop, contentBottom)
	}
}

func (a *AccessModel) drawList(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2

	footerRows := 1
	if inner < 96 {
		footerRows = 2
	}
	listBottom := bottom - footerRows
	listH := max(0, listBottom-top)

	if len(a.grants) == 0 {
		if listH > 0 {
			if a.loading {
				c.put(left, top, theme.Paint(BrailleSpinner(c.motion.ambient)+" Загрузка списка воркеров…", c.p.Muted))
			} else if a.err != "" {
				c.put(left, top, theme.Paint("Нажмите R чтобы повторить запрос", c.p.Muted))
			} else {
				c.put(left, top, theme.Paint("Доступы пока не выданы", c.p.Muted))
				if listH > 2 {
					c.button(left, top+2, end, "[n] Создать первый доступ", Ref{Area: "access-act", Key: "n"})
				}
			}
		}
	} else if c.w >= 92 && inner >= 80 && listH >= 6 {
		a.drawMasterDetail(c, left, top, inner, listBottom)
	} else {
		a.drawNarrowList(c, box, top, listBottom)
	}

	a.drawListFooter(c, left, end, bottom-footerRows, bottom)
}

func (a *AccessModel) drawMasterDetail(c *canvas, left, top, inner, listBottom int) {
	tick := c.motion.ambient
	listH := max(0, listBottom-top)
	leftW := max(32, min(44, inner*40/100))
	divX := left + leftW + 1
	rightX := divX + 2
	rightW := max(20, (left+inner)-rightX)

	// Vertical divider between roster and inspector.
	for ry := top; ry < listBottom; ry++ {
		c.put(divX, ry, theme.Paint("│", c.p.Line))
	}

	// Left pane: worker roster.
	rowH := 2
	if listH < 3 {
		rowH = 1
	}
	capRows := max(1, listH/rowH)
	start := offset(a.index, len(a.grants), capRows)
	for idx := start; idx < min(len(a.grants), start+capRows); idx++ {
		g := a.grants[idx]
		ry := top + (idx-start)*rowH
		sel := idx == a.index
		orb, orbColor := grantStatusOrb(g, tick, c.p)
		sessText := fmt.Sprintf("%d сес.", g.Sessions)
		sessW := ansi.StringWidth(sessText)
		nameMax := max(8, leftW-sessW-6)
		name := ansi.Truncate(command.Clean(grantDisplayName(g.ID, g.Label)), nameMax, "…")

		if sel {
			p := c.p
			if !a.motion.cursor.IsZero() && time.Since(a.motion.cursor) < 150*time.Millisecond && !c.auto {
				p.Surface = blend(0x28283a, 0x45475a, float64(time.Since(a.motion.cursor))/float64(150*time.Millisecond))
			}
			line := fmt.Sprintf("▸ %s %s %s", orb, fit(name, nameMax), sessText)
			c.put(left, ry, theme.Selected(fit(line, leftW), p))
		} else {
			prefix := "  " + theme.Paint(orb, orbColor) + " "
			c.put(left, ry, prefix+theme.Paint(fit(name, nameMax), c.p.Text)+" "+theme.Paint(sessText, c.p.Muted))
		}

		if rowH == 2 && ry+1 < listBottom {
			ramShort := formatGrantRAMShort(g)
			barW := max(6, min(14, leftW-ansi.StringWidth(ramShort)-6))
			var sub string
			if g.MemoryMB > 0 {
				sub = "    " + MeterBar(grantRAMUsedMB(g), float64(g.MemoryMB), barW, c.p) + " " + theme.Paint(ramShort, c.p.Muted)
			} else {
				badgeText, badgeColor := grantBadge(g, c.p)
				sub = "    " + theme.Paint(badgeText, badgeColor) + theme.Paint(" · "+ramShort, c.p.Muted)
			}
			c.put(left, ry+1, ansi.Truncate(sub, leftW, "…"))
		}
		c.target(rect{left, ry, leftW, rowH}, Ref{Area: "access-row", Key: g.ID})
	}

	// Right pane: Inspector for selected worker.
	if a.index < 0 || a.index >= len(a.grants) {
		return
	}
	g := a.grants[a.index]
	iy := top
	badgeText, badgeColor := grantBadge(g, c.p)
	badge := theme.Badge(badgeText, badgeColor, c.p.Dim)
	badgeW := ansi.StringWidth(badge)
	headerName := ansi.Truncate(command.Clean(grantDisplayName(g.ID, g.Label)), max(8, rightW-badgeW-2), "…")
	c.put(rightX, iy, theme.Bold(headerName, c.p.Text))
	if rightX+rightW-badgeW >= rightX+ansi.StringWidth(headerName)+1 {
		c.put(rightX+rightW-badgeW, iy, badge)
	}
	iy++

	if iy < listBottom {
		var metaParts []string
		if g.Stats != nil && g.Stats.UID > 0 {
			metaParts = append(metaParts, fmt.Sprintf("UID %d", g.Stats.UID))
		} else {
			metaParts = append(metaParts, "ID "+g.ID)
		}
		if g.TokenVersion > 0 {
			metaParts = append(metaParts, fmt.Sprintf("v%d", g.TokenVersion))
		}
		sessLabel := fmt.Sprintf("%d сес.", g.Sessions)
		if g.MaxSessions > 0 {
			sessLabel = fmt.Sprintf("%d/%d сес.", g.Sessions, g.MaxSessions)
		}
		bars := ActivityBars(a.index, tick, g.Sessions > 0 && isGrantActive(g), c.p)
		line := theme.Paint(strings.Join(metaParts, " · ")+" · ", c.p.Muted) + bars + " " + theme.Paint(sessLabel, c.p.Text)
		c.put(rightX, iy, ansi.Truncate(line, rightW, "…"))
		iy++
	}

	if iy < listBottom {
		c.put(rightX, iy, theme.Paint(strings.Repeat("─", rightW), c.p.Line))
		iy++
	}

	// RAM MeterBar.
	if iy < listBottom {
		ramStr := formatGrantRAM(g)
		if g.MemoryMB > 0 {
			barW := max(10, min(22, rightW-ansi.StringWidth(ramStr)-6))
			line := theme.Paint("RAM ", c.p.Muted) +
				MeterBar(grantRAMUsedMB(g), float64(g.MemoryMB), barW, c.p) +
				" " + theme.Paint(formatGrantRAMShort(g), c.p.Text)
			c.put(rightX, iy, ansi.Truncate(line, rightW, "…"))
		} else {
			c.put(rightX, iy, theme.Paint(ansi.Truncate(ramStr, rightW, "…"), c.p.Text))
		}
		iy++
	}

	// CPU quota.
	if iy < listBottom {
		cpuLine := formatGrantCPU(g)
		if g.MaxSessions > 0 {
			cpuLine += fmt.Sprintf("  ·  Лимит: %d сес.", g.MaxSessions)
		}
		c.put(rightX, iy, theme.Paint(ansi.Truncate(cpuLine, rightW, "…"), c.p.Muted))
		iy++
	}

	// Capability pills.
	if iy < listBottom {
		capPill := func(ok bool, name string) string {
			if ok {
				return theme.Paint("[✓ "+name+"]", c.p.Good)
			}
			return theme.Paint("[✕ "+name+"]", c.p.Muted)
		}
		pills := []string{
			capPill(g.AllowDesktop, "ПК"),
			capPill(g.AllowWeb, "Веб"),
			capPill(g.AllowShell, "Shell"),
		}
		if g.ReadOnly {
			pills = append(pills, theme.Badge("RO", c.p.Warn, c.p.Dim))
		}
		c.put(rightX, iy, ansi.Truncate(strings.Join(pills, " "), rightW, "…"))
		iy++
	}

	// Agent chips.
	if iy < listBottom {
		var chips []string
		if g.AllowedAgents == nil {
			chips = append(chips, theme.Badge("все", c.p.Good, c.p.Dim))
		} else if len(g.AllowedAgents) == 0 {
			chips = append(chips, theme.Badge("нет", c.p.Muted, c.p.Dim))
		} else {
			for _, ag := range g.AllowedAgents {
				chips = append(chips, theme.Badge(ag, c.p.Secondary, c.p.Dim))
			}
		}
		for _, ag := range g.IsolatedAgents {
			chips = append(chips, theme.Badge("отд:"+ag, c.p.Warn, c.p.Dim))
		}
		line := theme.Paint("Агенты: ", c.p.Muted) + strings.Join(chips, " ")
		c.put(rightX, iy, ansi.Truncate(line, rightW, "…"))
		iy++
	}

	// Folder tree (reserve bottom line of inspector for quick hint).
	hintRow := listBottom - 1
	if iy < hintRow {
		c.put(rightX, iy, theme.Paint("Папки:", c.p.Muted))
		iy++
		dirs := g.AllowedDirs
		if len(dirs) == 0 {
			dirs = []string{"~"}
		}
		for i, dir := range dirs {
			if iy >= hintRow {
				break
			}
			branch := "├─ "
			if i == len(dirs)-1 {
				branch = "└─ "
			}
			line := theme.Paint(branch, c.p.Line) + theme.Paint(compactPath(dir, max(8, rightW-4)), c.p.Text)
			c.put(rightX, iy, ansi.Truncate(line, rightW, "…"))
			iy++
		}
	}

	// Quick hint bar at bottom of Inspector.
	if hintRow >= top {
		endRight := rightX + rightW
		hx := c.button(rightX, hintRow, endRight, "[q] QR", Ref{Area: "access-act", Key: "q"})
		if hx+3 < endRight {
			c.put(hx, hintRow, theme.Paint(" · ", c.p.Muted))
			hx += 3
			hx = c.button(hx, hintRow, endRight, "[c] Copy srv join", Ref{Area: "access-act", Key: "c"})
		}
		if hx+3 < endRight {
			c.put(hx, hintRow, theme.Paint(" · ", c.p.Muted))
			hx += 3
			c.button(hx, hintRow, endRight, "[e] Изменить", Ref{Area: "access-act", Key: "e"})
		}
	}
}

func (a *AccessModel) drawNarrowList(c *canvas, box rect, top, listBottom int) {
	inner := box.w - 4
	listH := max(0, listBottom-top)
	tick := c.motion.ambient

	rowH := 2
	if listH == 1 {
		rowH = 1
	}
	capRows := max(1, listH/rowH)
	start := offset(a.index, len(a.grants), capRows)
	for idx := start; idx < min(len(a.grants), start+capRows); idx++ {
		g := a.grants[idx]
		ry := top + (idx-start)*rowH
		sel := idx == a.index
		badgeText, badgeColor := grantBadge(g, c.p)
		sessText := fmt.Sprintf("%d сес.", g.Sessions)
		ramText := formatGrantRAM(g)
		cpuText := formatGrantCPU(g)
		metricsSuffix := sessText + "  " + ramText + "  " + cpuText
		metricsPlain := badgeText + "  " + metricsSuffix
		metricsW := ansi.StringWidth(metricsPlain)
		titleMax := max(10, inner-metricsW-2)
		title := command.Clean(grantDisplayName(g.ID, g.Label))
		title = fit(ansi.Truncate(title, titleMax, "…"), titleMax)

		if sel {
			plain := fit(title+"  "+metricsPlain, inner)
			c.put(box.x+1, ry, theme.Selected(fit("▸ "+plain, box.w-2), c.p))
		} else {
			orb, orbColor := grantStatusOrb(g, tick, c.p)
			availSuffix := max(0, inner-titleMax-2-ansi.StringWidth(badgeText)-2)
			c.put(box.x+1, ry, theme.Paint(" ", c.p.Text)+theme.Paint(orb, orbColor)+theme.Paint(" "+title+"  ", c.p.Text)+theme.Paint(badgeText, badgeColor)+theme.Paint("  "+ansi.Truncate(metricsSuffix, availSuffix, "…"), c.p.Muted))
		}
		if rowH == 2 && ry+1 < listBottom {
			sub := "    Агенты: " + formatGrantAgents(g) + "  ·  Папки: " + formatGrantDirs(g)
			subColor := c.p.Muted
			if sel {
				subColor = c.p.Secondary
			}
			c.put(box.x+1, ry+1, theme.Paint(fit(sub, box.w-2), subColor))
		}
		c.target(rect{box.x + 1, ry, box.w - 2, rowH}, Ref{Area: "access-row", Key: g.ID})
	}
}

func (a *AccessModel) drawListFooter(c *canvas, left, end, fy, bottom int) {
	pauseLabel := "p Пауза"
	if len(a.grants) > 0 && a.index >= 0 && a.index < len(a.grants) && a.grants[a.index].Status != "active" {
		pauseLabel = "p Включить"
	}
	actions := []struct{ label, key string }{
		{"n Новый", "n"},
		{"e Изменить", "e"},
		{pauseLabel, "p"},
		{"k Кик", "k"},
		{"r Токен", "r"},
		{"q QR", "q"},
		{"c Копировать", "c"},
		{"x Удалить", "x"},
		{"R Обновить", "R"},
		{"Esc", "esc"},
	}
	fx := left
	for _, act := range actions {
		w := ansi.StringWidth(act.label)
		if fx+w > end {
			if fy+1 < bottom {
				fy++
				fx = left
			} else {
				break
			}
		}
		fx = c.button(fx, fy, end, act.label, Ref{Area: "access-act", Key: act.key}) + 2
	}
	if len(a.nodes) > 1 && fy < bottom {
		tabHint := "Tab Сервер"
		if fx+ansi.StringWidth(tabHint) <= end {
			c.put(fx, fy, theme.Paint(tabHint, c.p.Muted))
		}
	}
}

func (a *AccessModel) drawCreate(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2

	row := top
	c.put(left, row, theme.Bold("+ Новый доступ · "+a.currentHost(), c.p.Accent))
	row += 2

	drawField := func(idx int, label, value, placeholder string) {
		if row >= bottom-2 {
			return
		}
		focused := a.form.field == idx
		text := value
		if focused {
			text += "▏"
		} else if text == "" && placeholder != "" {
			text = placeholder
		}
		line := fmt.Sprintf("%-9s %s", label, text)
		if focused {
			c.put(box.x+1, row, theme.Selected(fit("▸ "+line, box.w-2), c.p))
		} else {
			color := c.p.Text
			if value == "" && placeholder != "" {
				color = c.p.Muted
			}
			c.put(box.x+1, row, theme.Paint(fit("  "+line, box.w-2), color))
		}
		c.target(rect{box.x + 1, row, box.w - 2, 1}, Ref{Area: "access-field", Key: strconv.Itoa(idx)})
		row++
	}

	drawField(0, "ID", a.form.id, "vasya (a-z, 0-9, -, _)")

	// Field 1: Preset selector pills.
	if row < bottom-2 {
		focused := a.form.field == 1
		prefix := "  Пресет    "
		if focused {
			prefix = "▸ Пресет    "
		}
		px := box.x + 1
		if focused {
			c.put(px, row, theme.Bold(prefix, c.p.Accent))
		} else {
			c.put(px, row, theme.Paint(prefix, c.p.Text))
		}
		px += ansi.StringWidth(prefix)
		for i, preset := range accessPresets {
			lbl := preset.name
			if i == a.form.preset {
				lbl = "[" + lbl + "]"
			}
			w := ansi.StringWidth(lbl)
			if px+w > end {
				break
			}
			if i == a.form.preset {
				c.put(px, row, theme.Selected(lbl, c.p))
			} else {
				c.put(px, row, theme.Paint(lbl, c.p.Muted))
			}
			c.target(rect{px, row, w, 1}, Ref{Area: "access-preset", Key: strconv.Itoa(i)})
			px += w + 2
		}
		row++
	}

	drawField(2, "Папки", a.form.dirs, "/srv/app, ~ (пусто = только ~)")
	drawField(3, "RAM MB", a.form.ram, "0 = без лимита")

	if row < bottom-1 {
		row++
	}
	if row < bottom-1 {
		c.put(left, row, theme.Paint(ansi.Truncate("Профиль: "+accessPresets[a.form.preset].summary, inner, "…"), c.p.Muted))
		row++
	}
	if a.form.err != "" && row < bottom-1 {
		c.put(left, row, theme.Paint(ansi.Truncate("✕ "+a.form.err, inner, "…"), dangerColor(c.p)))
	}

	fy := bottom - 1
	nx := c.button(left, fy, end, "[ Создать ]", Ref{Area: "access-submit"}) + 3
	nx = c.button(nx, fy, end, "[ Esc Отмена ]", Ref{Area: "access-cancel"}) + 3
	if nx+12 <= end {
		c.put(nx, fy, theme.Paint(ansi.Truncate("Tab поле  ←/→ пресет  Ctrl+B папки  Enter далее", end-nx, "…"), c.p.Muted))
	}
}

func (a *AccessModel) drawEdit(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2

	row := top
	c.put(left, row, theme.Bold("✎ Редактирование · "+grantDisplayName(a.editForm.id, a.editForm.label), c.p.Accent))
	row += 2

	drawToggle := func(idx int, label string, val bool, hint string) {
		if row >= bottom-2 {
			return
		}
		focused := a.editForm.field == idx
		mark := "[ ]"
		if val {
			mark = "[✓]"
		}
		line := fmt.Sprintf("%-14s %s  %s", label, mark, hint)
		if focused {
			c.put(box.x+1, row, theme.Selected(fit("▸ "+line, box.w-2), c.p))
		} else {
			color := c.p.Text
			if !val {
				color = c.p.Muted
			}
			c.put(box.x+1, row, theme.Paint(fit("  "+line, box.w-2), color))
		}
		c.target(rect{box.x + 1, row, box.w - 2, 1}, Ref{Area: "access-edit-field", Key: strconv.Itoa(idx)})
		row++
	}

	drawText := func(idx int, label, value, placeholder string) {
		if row >= bottom-2 {
			return
		}
		focused := a.editForm.field == idx
		text := value
		if focused {
			text += "▏"
		} else if text == "" && placeholder != "" {
			text = placeholder
		}
		line := fmt.Sprintf("%-14s %s", label, text)
		if focused {
			c.put(box.x+1, row, theme.Selected(fit("▸ "+line, box.w-2), c.p))
		} else {
			color := c.p.Text
			if value == "" && placeholder != "" {
				color = c.p.Muted
			}
			c.put(box.x+1, row, theme.Paint(fit("  "+line, box.w-2), color))
		}
		c.target(rect{box.x + 1, row, box.w - 2, 1}, Ref{Area: "access-edit-field", Key: strconv.Itoa(idx)})
		row++
	}

	drawToggle(0, "ПК (Desktop)", a.editForm.allowDesktop, "Space переключить")
	drawToggle(1, "Веб (Web)", a.editForm.allowWeb, "Space переключить")
	drawToggle(2, "Shell", a.editForm.allowShell, "Space переключить")
	drawToggle(3, "ReadOnly", a.editForm.readOnly, "Space переключить")
	drawText(4, "Агенты", a.editForm.agents, "пусто = все, - = нет, claude,codex")
	drawText(5, "Отд. тулы", a.editForm.isolatedAgents, "пусто = всё твоё, напр. agy")
	drawText(6, "Папки", a.editForm.dirs, "/srv/app, ~ (пусто = только ~)")
	drawText(7, "RAM MB", a.editForm.memoryMB, "0 = без лимита")
	drawText(8, "CPU %", a.editForm.cpuPercent, "0 = без лимита")
	drawText(9, "Макс. сессий", a.editForm.maxSessions, "0 = без лимита")

	if a.editForm.err != "" && row < bottom-1 {
		c.put(left, row, theme.Paint(ansi.Truncate("✕ "+a.editForm.err, inner, "…"), dangerColor(c.p)))
	}

	fy := bottom - 1
	nx := c.button(left, fy, end, "[ Сохранить ]", Ref{Area: "access-edit-submit"}) + 3
	nx = c.button(nx, fy, end, "[ Esc Отмена ]", Ref{Area: "access-edit-cancel"}) + 3
	if nx+12 <= end {
		c.put(nx, fy, theme.Paint(ansi.Truncate("Tab поле  Space вкл/выкл  Ctrl+B папки  Ctrl+S сохр.", end-nx, "…"), c.p.Muted))
	}
}

func formatPlainInvite(g nodeclient.GrantView) string {
	var b strings.Builder
	fmt.Fprintf(&b, "\n◆ Подключение: %s\n", grantDisplayName(g.ID, g.Label))
	if s := grantInstallCmd(g); s != "" {
		fmt.Fprintf(&b, "\n# Linux / macOS (установка + вход):\n%s\n", s)
	}
	if s := grantInstallWinCmd(g); s != "" {
		fmt.Fprintf(&b, "\n# Windows PowerShell (установка + вход):\n%s\n", s)
	}
	if s := grantJoinCmd(g); s != "" {
		fmt.Fprintf(&b, "\n# Если srv уже установлен:\n%s\n", s)
	}
	if g.WebURL != "" {
		fmt.Fprintf(&b, "\n# Телефон / браузер:\n%s\n", g.WebURL)
	}
	b.WriteByte('\n')
	return b.String()
}

func (a *AccessModel) drawInvite(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2

	row := top
	titlePrefix := "Подключение · "
	if a.mode == accessModeQR || a.inviteShowQR {
		titlePrefix = "QR и подключение · "
	}
	c.put(left, row, theme.Bold(ansi.Truncate(titlePrefix+grantDisplayName(a.invite.ID, a.invite.Label), inner, "…"), c.p.Accent))
	row += 2

	if a.invite.Status != "active" && row < bottom-2 {
		c.put(left, row, theme.Paint(ansi.Truncate("⏸ Доступ сейчас на паузе — нажмите p в списке, чтобы включить", inner, "…"), c.p.Warn))
		row += 2
	}

	var qrLines []string
	if a.invite.WebURL != "" && a.inviteShowQR {
		qrLines = renderQRForAspect(a.invite.WebURL, terminalCellAspect(), inner)
	}
	qrH := len(qrLines)
	qrW := 0
	if qrH > 0 {
		qrW = ansi.StringWidth(qrLines[0])
	}
	// Gracefully omit QR if terminal height < QR height + 8 or doesn't fit cleanly.
	showQR := a.inviteShowQR && qrH > 0 && c.h >= qrH+8 && (bottom-3-row) >= qrH

	drawCard := func(keyHint, title, value, area string) {
		if value == "" || row >= bottom-2 {
			return
		}
		startY := row
		headLeft := theme.Bold("["+keyHint+"] ", c.p.Accent) + theme.Paint(title, c.p.Muted)
		copyTag := "[Копировать]"
		c.put(left, row, headLeft)
		if inner >= ansi.StringWidth(title)+len(copyTag)+8 {
			c.put(end-len(copyTag), row, theme.Paint(copyTag, c.p.Secondary))
		}
		row++
		lines := wrap(value, max(20, inner-4))
		for _, line := range lines {
			if row >= bottom-2 {
				break
			}
			c.put(left+4, row, theme.Paint(line, c.p.Text))
			row++
		}
		c.target(rect{left, startY, inner, max(1, row-startY)}, Ref{Area: area})
		if row < bottom-2 {
			row++
		}
	}

	if showQR {
		qx := left + max(0, (inner-qrW)/2)
		for i, line := range qrLines {
			if row+i >= bottom-5 {
				break
			}
			c.put(qx, row+i, line)
		}
		row += min(qrH, max(0, bottom-5-row)) + 1
		drawCard("3 / c", "Команда srv join", grantJoinCmd(a.invite), "access-invite-copy")
		drawCard("4 / u", "Телефон / браузер", a.invite.WebURL, "access-invite-url")
	} else {
		drawCard("1 / i", "Linux / macOS (установка + вход в 1 команду)", grantInstallCmd(a.invite), "access-invite-install")
		drawCard("2 / w", "Windows PowerShell (установка + вход)", grantInstallWinCmd(a.invite), "access-invite-win")
		drawCard("3 / c", "Уже есть srv", grantJoinCmd(a.invite), "access-invite-copy")
		drawCard("4 / u", "Телефон / браузер", a.invite.WebURL, "access-invite-url")
	}

	if a.inviteCopyNote != "" && row < bottom-1 {
		color := c.p.Good
		if strings.Contains(a.inviteCopyNote, "недоступен") || strings.Contains(a.inviteCopyNote, "Нажмите") {
			color = c.p.Muted
		}
		c.put(left, row, theme.Paint(ansi.Truncate(a.inviteCopyNote, inner, "…"), color))
	}

	fy := bottom - 1
	nx := c.button(left, fy, end, "[1] Linux", Ref{Area: "access-invite-install"}) + 2
	nx = c.button(nx, fy, end, "[2] Win", Ref{Area: "access-invite-win"}) + 2
	nx = c.button(nx, fy, end, "[3] srv join", Ref{Area: "access-invite-copy"}) + 2
	nx = c.button(nx, fy, end, "[4] Web", Ref{Area: "access-invite-url"}) + 2
	qrBtn := "[q] QR"
	if a.inviteShowQR {
		qrBtn = "[q] Команды"
	}
	nx = c.button(nx, fy, end, qrBtn, Ref{Area: "access-invite-qr"}) + 2
	if a.standalone {
		nx = c.button(nx, fy, end, "[s] В консоль", Ref{Area: "access-invite-stdout"}) + 2
	}
	c.button(nx, fy, end, "[Esc] Готово", Ref{Area: "access-invite-done"})
}

func grantInstallCmd(g nodeclient.GrantView) string {
	if g.InstallCmd != "" {
		return g.InstallCmd
	}
	if g.WebURL == "" {
		return ""
	}
	return "curl -fsSL https://get.95.133.236.222.sslip.io/install.sh | SRV_JOIN_URL='" + g.WebURL + "' sh"
}

func grantInstallWinCmd(g nodeclient.GrantView) string {
	if g.InstallWinCmd != "" {
		return g.InstallWinCmd
	}
	if g.WebURL == "" {
		return ""
	}
	return "$env:SRV_JOIN_URL='" + g.WebURL + "'; irm https://get.95.133.236.222.sslip.io/install.ps1 | iex"
}

func (a *AccessModel) copyTextCmd(text, label string) tea.Cmd {
	if text == "" {
		return nil
	}
	copyFn := a.copyFn
	if copyFn == nil {
		copyFn = launcher.Copy
	}
	return func() tea.Msg {
		err := copyFn(text)
		return accessCopiedMsg{text: text, label: label, err: err}
	}
}

func (a *AccessModel) drawConfirmDelete(c *canvas, box rect, top, bottom int) {
	left := box.x + 2
	inner := box.w - 4
	end := box.x + box.w - 2

	row := top
	c.put(left, row, theme.Bold(ansi.Truncate("Удалить доступ «"+grantDisplayName(a.confirmID, a.confirmLabel)+"»?", inner, "…"), dangerColor(c.p)))
	row += 2
	if row < bottom-2 {
		c.put(left, row, theme.Paint(ansi.Truncate("Активные сессии воркера будут закрыты, токен перестанет работать.", inner, "…"), c.p.Muted))
		row += 2
	}
	if row < bottom-1 {
		mark := "[ ] "
		if a.confirmPurge {
			mark = "[✓] "
		}
		lbl := mark + "Space — также удалить файлы воркера (purge=1)"
		c.put(left, row, theme.Paint(ansi.Truncate(lbl, inner, "…"), c.p.Text))
		c.target(rect{left, row, min(inner, ansi.StringWidth(lbl)), 1}, Ref{Area: "access-purge"})
	}

	fy := bottom - 1
	nx := c.button(left, fy, end, "[y / Enter] Удалить", Ref{Area: "access-confirm-del"}) + 3
	c.button(nx, fy, end, "[n / Esc] Отмена", Ref{Area: "access-confirm-cancel"})
}
