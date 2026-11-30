package ui

import (
	"context"
	"slices"
	"sort"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/nodeclient"
	"srv.local/launcher/internal/ssh"
)

type pathEditor struct {
	text []rune
	pos  int
}

func (p *pathEditor) set(s string) { p.text = []rune(s); p.pos = len(p.text) }

func (p pathEditor) view(width int) string {
	left := string(p.text[:p.pos])
	right := string(p.text[p.pos:])
	if ansi.StringWidth(left) >= width-1 {
		left = "…" + ansi.Cut(left, ansi.StringWidth(left)-width+3, ansi.StringWidth(left))
	}
	return ansi.Truncate(left+"▏"+right, width, "…")
}

func (m *Model) pathKey(e tea.KeyMsg) tea.Cmd {
	p := m.pathInput
	switch e.Type {
	case tea.KeyEsc:
		m.pathInput = nil
	case tea.KeyEnter:
		return m.storeFolder(string(p.text), false)
	case tea.KeyLeft:
		p.pos = max(0, p.pos-1)
	case tea.KeyRight:
		p.pos = min(len(p.text), p.pos+1)
	case tea.KeyHome, tea.KeyCtrlA:
		p.pos = 0
	case tea.KeyEnd, tea.KeyCtrlE:
		p.pos = len(p.text)
	case tea.KeyBackspace, tea.KeyCtrlH:
		if p.pos > 0 {
			p.text = append(p.text[:p.pos-1], p.text[p.pos:]...)
			p.pos--
		}
	case tea.KeyDelete:
		if p.pos < len(p.text) {
			p.text = append(p.text[:p.pos], p.text[p.pos+1:]...)
		}
	case tea.KeyCtrlU:
		p.text = p.text[p.pos:]
		p.pos = 0
	case tea.KeySpace, tea.KeyRunes:
		runes := e.Runes
		if e.Type == tea.KeySpace {
			runes = []rune{' '}
		}
		if !config.Valid(string(runes)) {
			m.status = "Введите путь одной строкой"
			return nil
		}
		tail := append([]rune{}, p.text[p.pos:]...)
		p.text = append(append(p.text[:p.pos], runes...), tail...)
		p.pos += len(runes)
	}
	return nil
}

type folderStored struct {
	cfg           config.Config
	host, dir     string
	hide          bool
	err, cacheErr error
}

type folderMissing struct {
	host       string
	path       string
	suggestion string
	canCreate  bool
}

type browseDirMsg struct {
	host    string
	reqDir  string
	listing nodeclient.FolderListing
	err     error
}

func (m *Model) openBrowseDir(dir string) tea.Cmd {
	srv := m.server()
	if !srv.IsNode() {
		m.status = "Обзор подпапок доступен для HTTPS-узлов"
		return nil
	}
	host := m.host
	body := dir
	if body == "" {
		body = "Загрузка…"
	}
	m.modal = &modal{
		kind:  "browse-dir",
		title: "Подпапки · " + host,
		body:  body,
		x:     -1,
	}
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
		defer cancel()
		listing, err := nodeclient.For(srv).ListDirs(ctx, dir)
		return browseDirMsg{host: host, reqDir: dir, listing: listing, err: err}
	}
}

func (m *Model) handleBrowseDir(v browseDirMsg) {
	if m.modal == nil || m.modal.kind != "browse-dir" || m.host != v.host {
		return
	}
	if v.err != nil {
		m.status = command.Clean(v.err.Error())
		m.modal = nil
		return
	}
	if v.listing.Missing {
		m.promptMissingFolder(folderMissing{
			host:       v.host,
			path:       v.listing.Path,
			suggestion: v.listing.Suggestion,
			canCreate:  v.listing.CanCreate,
		})
		return
	}
	p := m.modal
	p.body = v.listing.Path
	p.index = 0
	p.scroll = 0
	opts := []Option{{
		Label:  "✓ Выбрать эту папку",
		Hint:   "Space",
		Target: Ref{Area: "use-folder", Host: v.host, Key: v.listing.Path},
	}}
	if v.listing.Parent != "" && v.listing.Parent != v.listing.Path {
		opts = append(opts, Option{
			Label:  "↑ ..",
			Hint:   v.listing.Parent,
			Target: Ref{Area: "browse-dir", Host: v.host, Key: v.listing.Parent},
		})
	}
	dirs := append([]string(nil), v.listing.Dirs...)
	sort.Strings(dirs)
	for _, name := range dirs {
		if name == "" || !config.Valid(name) {
			continue
		}
		opts = append(opts, Option{
			Label:  "▸ " + name,
			Target: Ref{Area: "browse-dir", Host: v.host, Key: joinRemotePath(v.listing.Path, name)},
		})
	}
	p.options = opts
}

func (m *Model) storeFolder(dir string, hide bool) tea.Cmd {
	if m.savingFolder {
		return nil
	}
	if dir == "" || !config.Valid(dir) {
		m.status = "Введите путь к папке"
		return nil
	}
	srv := m.server()
	if !hide && srv.IsNode() {
		host, cfgPath := m.host, m.path
		m.savingFolder = true
		return func() tea.Msg {
			ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
			defer cancel()
			listing, err := nodeclient.For(srv).ListDirs(ctx, dir)
			if err != nil {
				return folderStored{host: host, dir: dir, err: err}
			}
			if listing.Missing {
				return folderMissing{
					host:       host,
					path:       listing.Path,
					suggestion: listing.Suggestion,
					canCreate:  listing.CanCreate,
				}
			}
			resolved := dir
			if listing.Path != "" && dir != "~" {
				resolved = listing.Path
			}
			v := folderStored{host: host, dir: resolved}
			v.cfg, v.err = config.SetFolder(cfgPath, host, resolved, ssh.CachedHome(host), false)
			return v
		}
	}
	return m.saveFolderDirect(dir, hide)
}

func (m *Model) saveFolderDirect(dir string, hide bool) tea.Cmd {
	if m.savingFolder {
		return nil
	}
	if dir == "" || !config.Valid(dir) {
		m.status = "Введите путь к папке"
		return nil
	}
	host, path := m.host, m.path
	m.savingFolder = true
	return func() tea.Msg {
		v := folderStored{host: host, dir: dir, hide: hide}
		v.cfg, v.err = config.SetFolder(path, host, dir, ssh.CachedHome(host), hide)
		if hide && v.err == nil {
			v.cacheErr = ssh.PruneCache(path, host)
		}
		return v
	}
}

func (m *Model) createAndStoreFolder(dir string) tea.Cmd {
	if m.savingFolder {
		return nil
	}
	srv := m.server()
	host, cfgPath := m.host, m.path
	m.savingFolder = true
	return func() tea.Msg {
		ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
		defer cancel()
		created, err := nodeclient.For(srv).CreateDir(ctx, dir)
		if err != nil {
			return folderStored{host: host, dir: dir, err: err}
		}
		target := dir
		if created.Path != "" {
			target = created.Path
		}
		v := folderStored{host: host, dir: target}
		v.cfg, v.err = config.SetFolder(cfgPath, host, target, ssh.CachedHome(host), false)
		return v
	}
}

func (m *Model) promptMissingFolder(v folderMissing) {
	m.savingFolder = false
	m.pathInput = nil
	if m.host != v.host {
		return
	}
	var opts []Option
	if v.suggestion != "" {
		opts = append(opts, Option{
			Label:  "Возможно, вы имели в виду: " + v.suggestion,
			Target: Ref{Area: "use-folder", Host: v.host, Key: v.suggestion},
		})
	}
	if v.canCreate {
		opts = append(opts, Option{
			Label:  "+ Создать папку",
			Hint:   v.path,
			Target: Ref{Area: "create-folder", Host: v.host, Key: v.path},
		})
	}
	opts = append(opts, Option{Label: "Отмена", Target: Ref{Area: "cancel"}})
	m.modal = &modal{
		kind:    "missing-dir",
		title:   "Папка не найдена",
		body:    v.path,
		options: opts,
		x:       -1,
	}
}

func (m *Model) applyConfig(cfg config.Config) {
	// A scan, a YAML edit and another cockpit's update may finish out of order.
	if latest, e := config.Load(m.path); e == nil {
		cfg = latest
	}
	m.cfg = cfg
	for _, h := range cfg.Servers {
		m.catalog[h.Host] = ssh.Projects(h)
	}
	kept := m.marked[:0]
	for _, dir := range m.marked {
		for _, p := range m.catalog[m.host] {
			if dir == p.Dir {
				kept = append(kept, dir)
				break
			}
		}
	}
	m.marked = kept
	m.agent = min(m.agent, len(cfg.Presets)-1)
	if _, ok := cfg.Host(m.host); !ok {
		m.selectHost(cfg.Servers[0].Host)
		m.step = serverStep
	}
}

func (m *Model) folderSaved(v folderStored) tea.Cmd {
	m.savingFolder = false
	if v.err != nil {
		m.status = v.err.Error()
		return nil
	}
	list := m.items()
	index := m.cursor(list)
	m.applyConfig(v.cfg)
	m.pathInput = nil
	if m.host != v.host {
		return m.refresh()
	}
	if v.hide {
		m.status = "Скрыта папка " + v.dir
		if v.cacheErr != nil {
			m.status += " · ошибка обновления кэша: " + v.cacheErr.Error()
		}
		list = m.items()
		next := list[min(index, len(list)-1)].Target
		m.action(next)
		if m.project == v.dir {
			m.project = m.repo().Dir
		}
	} else {
		if len(m.marked) > 0 && !slices.Contains(m.marked, v.dir) {
			m.marked = append(m.marked, v.dir)
		}
		m.project = v.dir
		m.folder = Ref{"project", v.host, v.dir}
		m.step = agentStep
		m.syncAgentSelection()
		m.status = "Сохранено в " + v.host + " · " + v.dir
	}
	return m.refresh()
}

func (m Model) pathMatches(dir, name string) bool {
	if m.pathInput == nil {
		return true
	}
	query := strings.ToLower(string(m.pathInput.text))
	return strings.Contains(strings.ToLower(dir), query) || strings.Contains(strings.ToLower(name), query)
}
