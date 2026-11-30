package config

import (
	"bytes"
	"errors"
	"fmt"
	"gopkg.in/yaml.v3"
	"io"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"srv.local/launcher/internal/agents"
	"strings"
	"unicode"
)

type Project struct {
	Name string `yaml:"name"`
	Dir  string `yaml:"dir"`
}
type Server struct {
	WebSessions bool      `yaml:"web_sessions,omitempty"`
	Host        string    `yaml:"host"`
	URL         string    `yaml:"url,omitempty"`
	Token       string    `yaml:"token,omitempty"`
	Mode        string    `yaml:"mode,omitempty"`
	OS          string    `yaml:"os,omitempty"`
	Arch        string    `yaml:"arch,omitempty"`
	Group       string    `yaml:"group,omitempty"`
	Color       string    `yaml:"color"`
	Dir         string    `yaml:"dir,omitempty"`
	Projects    []Project `yaml:"projects,omitempty"`
	Pinned      []string  `yaml:"pinned_dirs,omitempty"`
	Hidden      []string  `yaml:"hidden_dirs,omitempty"`
	Roots       []string  `yaml:"scan_roots,omitempty"`
	Ports       []int     `yaml:"ports,omitempty"`
}

func (h Server) IsNode() bool {
	return strings.TrimSpace(h.URL) != "" && strings.TrimSpace(h.Token) != ""
}

func validNodeURL(raw string) bool {
	if !Valid(raw) {
		return false
	}
	u, err := url.Parse(raw)
	if err != nil || u.Host == "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" {
		return false
	}
	return u.Scheme == "http" || u.Scheme == "https"
}
type Preset struct {
	Agent   string   `yaml:"agent,omitempty"`
	Name    string   `yaml:"name"`
	Command []string `yaml:"command,omitempty"`
	Dir     string   `yaml:"dir,omitempty"`
}

// Persistence accepts the original YAML booleans as well as the displayed modes.
type Persistence bool

func (p *Persistence) UnmarshalYAML(n *yaml.Node) error {
	if n.Kind == yaml.ScalarNode {
		switch strings.ToLower(n.Value) {
		case "auto", "true", "on":
			*p = true
			return nil
		case "off", "false":
			*p = false
			return nil
		}
	}
	return fmt.Errorf("persistent: ожидается auto или off, получено %q", n.Value)
}
func (p Persistence) String() string {
	if p {
		return "Auto"
	}
	return "ВЫКЛ"
}
func (p Persistence) MarshalYAML() (any, error) {
	if p {
		return "auto", nil
	}
	return "off", nil
}

type Config struct {
	CopyOnSelect bool        `yaml:"copy_on_select"`
	FullAccess   bool        `yaml:"full_access,omitempty"`
	Theme        string      `yaml:"theme,omitempty"`
	Persistent   Persistence `yaml:"persistent"`
	Servers      []Server    `yaml:"servers"`
	Presets      []Preset    `yaml:"presets"`
}

var Alias = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_.-]{0,100}$`)
var rgb = regexp.MustCompile(`^#[0-9a-fA-F]{6}$`)
var Themes = []string{"auto", "catppuccin-mocha", "tokyo-night", "rose-pine", "gruvbox"}

func Valid(s string) bool { return strings.IndexFunc(s, unicode.IsControl) < 0 }

// Relative remote paths start at HOME. Keep ".." intact because a preceding
// component can be a symlink on the remote filesystem.
func DirKey(dir string) string {
	base := "~"
	if strings.HasPrefix(dir, "/") {
		base = "/"
	} else if dir == "~" {
		return "~"
	} else {
		dir = strings.TrimPrefix(dir, "~/")
	}
	var parts []string
	for _, part := range strings.Split(dir, "/") {
		if part != "" && part != "." {
			parts = append(parts, part)
		}
	}
	if len(parts) == 0 {
		return base
	}
	return strings.TrimSuffix(base, "/") + "/" + strings.Join(parts, "/")
}
func (h Server) IsPinned(dir string) bool {
	return slices.ContainsFunc(h.Pinned, func(p string) bool { return DirKey(p) == DirKey(dir) })
}

// RemoteHomeKey also identifies absolute paths inside the scanned user's HOME.
func RemoteHomeKey(dir, home string) string {
	key := DirKey(dir)
	if home != "" && path.IsAbs(home) {
		if key == home {
			return "~"
		}
		if rel, ok := strings.CutPrefix(key, strings.TrimSuffix(home, "/")+"/"); ok {
			return "~/" + rel
		}
	}
	return key
}
func DefaultPath() string {
	d := os.Getenv("XDG_CONFIG_HOME")
	if d == "" && runtime.GOOS == "windows" {
		d, _ = os.UserConfigDir()
	}
	if d == "" {
		home, _ := os.UserHomeDir()
		d = filepath.Join(home, ".config")
	}
	return filepath.Join(d, "srv", "config.yaml")
}
func (h Server) Repos() []Project {
	if len(h.Projects) > 0 {
		return h.Projects
	}
	dir := h.Dir
	if dir == "" {
		dir = "~"
	}
	return []Project{{Name: path.Base(dir), Dir: dir}}
}
func (c Config) Host(alias string) (Server, bool) {
	for _, h := range c.Servers {
		if h.Host == alias {
			return h, true
		}
	}
	return Server{}, false
}
func decode(b []byte) (Config, error) {
	c := Config{Persistent: true, CopyOnSelect: true}
	d := yaml.NewDecoder(bytes.NewReader(b))
	d.KnownFields(true)
	if e := d.Decode(&c); e != nil {
		return c, e
	}
	if e := d.Decode(new(any)); e != io.EOF {
		return c, errors.New("нужен один документ YAML")
	}
	if len(c.Presets) == 0 {
		for _, a := range agents.Defaults() {
			c.Presets = append(c.Presets, Preset{Name: a.Name, Command: a.Command})
		}
	}
	for i := range c.Presets {
		p := &c.Presets[i]
		if p.Agent != "" {
			a, ok := agents.Lookup(p.Agent)
			if !ok {
				return c, fmt.Errorf("неизвестный агент %s", p.Agent)
			}
			if p.Name == "" {
				p.Name = a.Name
			}
			if len(p.Command) == 0 {
				p.Command = a.Command
			}
		}
	}
	if len(c.Servers) == 0 || len(c.Presets) == 0 {
		return c, errors.New("нужны servers и presets")
	}
	if c.Theme == "" {
		c.Theme = Themes[0]
	}
	ok := false
	for _, v := range Themes {
		ok = ok || v == c.Theme
	}
	if !ok {
		return c, fmt.Errorf("неизвестная тема %q", c.Theme)
	}
	seen := map[string]bool{}
	for i := range c.Servers {
		h := &c.Servers[i]
		if !Alias.MatchString(h.Host) || seen[strings.ToLower(h.Host)] || !rgb.MatchString(h.Color) || !Valid(h.Dir) || !Valid(h.Group) || !Valid(h.Mode) || !Valid(h.OS) || !Valid(h.Arch) {
			return c, fmt.Errorf("проверьте алиас, цвет, группу и уникальность %q", h.Host)
		}
		if h.URL != "" && !validNodeURL(h.URL) {
			return c, fmt.Errorf("некорректный URL узла %q", h.Host)
		}
		if h.Token != "" && !Valid(h.Token) {
			return c, fmt.Errorf("некорректный токен узла %q", h.Host)
		}
		seen[strings.ToLower(h.Host)] = true
		if h.Group == "" {
			h.Group = "FLEET"
		}
		if h.Ports == nil {
			h.Ports = []int{3000, 8080, 5173}
		}
		if h.Roots == nil {
			h.Roots = []string{"~/projects", "~/src"}
		}
		ports := map[int]bool{}
		for _, port := range h.Ports {
			if port < 1 || port > 65535 || ports[port] {
				return c, fmt.Errorf("порт %d у %s", port, h.Host)
			}
			ports[port] = true
		}
		dirs := map[string]bool{}
		for _, group := range [][]string{h.Pinned, h.Hidden} {
			for _, dir := range group {
				if dir == "" || !Valid(dir) {
					return c, fmt.Errorf("недопустимый путь у %s", h.Host)
				}
			}
		}
		for _, p := range h.Projects {
			if p.Dir == "" || p.Name == "" || !Valid(p.Dir) || !Valid(p.Name) || dirs[p.Dir] {
				return c, fmt.Errorf("проект %q", p.Dir)
			}
			dirs[p.Dir] = true
		}
		for _, p := range h.Roots {
			if p == "" || !Valid(p) {
				return c, errors.New("пустой или ошибочный scan_root")
			}
		}
	}
	seen = map[string]bool{}
	for _, p := range c.Presets {
		if p.Name == "" || !Valid(p.Name) || seen[p.Name] || !Valid(p.Dir) {
			return c, errors.New("проверьте имя и путь пресета")
		}
		seen[p.Name] = true
		for i, a := range p.Command {
			if !Valid(a) || (i == 0 && (a == "" || strings.HasPrefix(a, "-"))) {
				return c, errors.New("неверный argv")
			}
		}
	}
	// Keep paths from legacy presets available in the folder picker. The
	// folder confirmed in the wizard is authoritative for every launch.
	for i := range c.Servers {
		h := &c.Servers[i]
		projects := h.Repos()
		seenDirs := make(map[string]bool, len(projects))
		for _, p := range projects {
			seenDirs[p.Dir] = true
		}
		for _, preset := range c.Presets {
			if preset.Dir != "" && !seenDirs[preset.Dir] {
				projects = append(projects, Project{Name: path.Base(preset.Dir), Dir: preset.Dir})
				seenDirs[preset.Dir] = true
			}
		}
		h.Projects = projects
	}
	return c, nil
}
func Load(path string) (Config, error) {
	b, e := os.ReadFile(path)
	if e != nil {
		return Config{}, e
	}
	return decode(b)
}

// DefaultPresets returns the built-in agent preset list plus a clean shell.
func DefaultPresets() []Preset {
	out := make([]Preset, 0, len(agents.Defaults())+1)
	for _, a := range agents.Defaults() {
		out = append(out, Preset{Name: a.Name, Command: a.Command})
	}
	return append(out, Preset{Name: "Shell"})
}

// LoadOrEmpty loads config.yaml or returns a valid empty-fleet Config when the
// file does not exist yet (for first-run desktop/panel onboarding).
func LoadOrEmpty(path string) (Config, error) {
	c, err := Load(path)
	if os.IsNotExist(err) {
		return Config{
			CopyOnSelect: true,
			Persistent:   true,
			Theme:        Themes[0],
			Presets:      DefaultPresets(),
		}, nil
	}
	return c, err
}

// UpsertServer adds or updates any server entry (HTTPS node, user-node, or SSH host)
// in config.yaml, creating the file with 0600 permissions if it does not exist yet.
func UpsertServer(path string, srv Server) error {
	srv.Host = strings.TrimSpace(srv.Host)
	srv.URL = strings.TrimRight(strings.TrimSpace(srv.URL), "/")
	srv.Token = strings.TrimSpace(srv.Token)
	srv.Mode = strings.TrimSpace(srv.Mode)
	srv.OS = strings.TrimSpace(srv.OS)
	srv.Arch = strings.TrimSpace(srv.Arch)
	if !Alias.MatchString(srv.Host) {
		return fmt.Errorf("некорректный алиас %q", srv.Host)
	}
	if srv.URL != "" && !validNodeURL(srv.URL) {
		return fmt.Errorf("некорректный URL узла %q", srv.Host)
	}
	if !Valid(srv.Token) || !Valid(srv.Mode) || !Valid(srv.OS) || !Valid(srv.Arch) || !Valid(srv.Group) || !Valid(srv.Dir) {
		return fmt.Errorf("недопустимые символы в параметрах сервера %q", srv.Host)
	}
	if srv.Color != "" && !rgb.MatchString(srv.Color) {
		return fmt.Errorf("некорректный цвет %q", srv.Color)
	}
	return WithLock(path, func() error {
		b, err := os.ReadFile(path)
		if os.IsNotExist(err) {
			if srv.Color == "" {
				srv.Color = nodePalette[0]
			}
			if srv.Group == "" {
				srv.Group = "PROD"
			}
			fresh := Config{
				CopyOnSelect: true,
				Persistent:   true,
				Theme:        Themes[0],
				Servers:      []Server{srv},
				Presets:      DefaultPresets(),
			}
			out, err := yaml.Marshal(&fresh)
			if err != nil {
				return err
			}
			if _, err := decode(out); err != nil {
				return err
			}
			return Atomic(path, out)
		}
		if err != nil {
			return err
		}
		if _, err := decode(b); err != nil {
			return err
		}
		var doc yaml.Node
		if err := yaml.Unmarshal(b, &doc); err != nil {
			return err
		}
		if len(doc.Content) == 0 {
			return errors.New("пустой конфиг")
		}
		list := field(doc.Content[0], "servers")
		updated := false
		for _, node := range list.Content {
			if node.Kind != yaml.MappingNode {
				continue
			}
			hostNode := lookupField(node, "host")
			if hostNode == nil || !strings.EqualFold(hostNode.Value, srv.Host) {
				continue
			}
			for _, kv := range [][2]string{
				{"host", srv.Host},
				{"url", srv.URL},
				{"token", srv.Token},
				{"mode", srv.Mode},
				{"os", srv.OS},
				{"arch", srv.Arch},
				{"group", srv.Group},
				{"color", srv.Color},
			} {
				if kv[1] != "" {
					if err := field(node, kv[0]).Encode(kv[1]); err != nil {
						return err
					}
				}
			}
			if srv.WebSessions {
				if err := field(node, "web_sessions").Encode(true); err != nil {
					return err
				}
			}
			updated = true
			break
		}
		if !updated {
			if srv.Color == "" {
				srv.Color = nodePalette[len(list.Content)%len(nodePalette)]
			}
			if srv.Group == "" {
				srv.Group = "PROD"
			}
			var n yaml.Node
			if err := n.Encode(srv); err != nil {
				return err
			}
			list.Content = append(list.Content, &n)
		}
		out, err := yaml.Marshal(&doc)
		if err != nil {
			return err
		}
		if _, err := decode(out); err != nil {
			return err
		}
		return Atomic(path, out)
	})
}

// Edit mutates the latest syntax tree under a lock so parallel cockpit windows preserve
// each other's additions, unrelated fields and hand-written YAML comments.
func Edit(path string, server *Server, theme string) (Config, error) {
	return mutate(path, func(root *yaml.Node) error {
		if server != nil {
			var n yaml.Node
			if e := n.Encode(server); e != nil {
				return e
			}
			list := field(root, "servers")
			list.Content = append(list.Content, &n)
		}
		if theme != "" {
			return field(root, "theme").Encode(theme)
		}
		return nil
	})
}

// RemoveServer deletes a server entry by alias while keeping at least one server.
func RemoveServer(path, host string) (Config, error) {
	host = strings.TrimSpace(host)
	if host == "" {
		return Config{}, errors.New("не указан алиас сервера")
	}
	return mutate(path, func(root *yaml.Node) error {
		list := field(root, "servers")
		idx := -1
		for i, node := range list.Content {
			if node.Kind != yaml.MappingNode {
				continue
			}
			if hn := lookupField(node, "host"); hn != nil && hn.Value == host {
				idx = i
				break
			}
		}
		if idx < 0 {
			return fmt.Errorf("сервер %s отсутствует в конфиге", host)
		}
		if len(list.Content) <= 1 {
			return errors.New("нельзя удалить последний сервер — сначала добавьте другой")
		}
		list.Content = slices.Delete(list.Content, idx, idx+1)
		return nil
	})
}

func field(parent *yaml.Node, key string) *yaml.Node {
	for i := 0; i < len(parent.Content); i += 2 {
		if parent.Content[i].Value == key {
			return parent.Content[i+1]
		}
	}
	v := &yaml.Node{}
	parent.Content = append(parent.Content, &yaml.Node{Kind: yaml.ScalarNode, Value: key}, v)
	return v
}

// SetFolder records a user selection for just this alias. The most recently
// entered folder comes first. Typing a hidden folder again restores it.
func SetFolder(path, host, dir, home string, hide bool) (Config, error) {
	if dir == "" || !Valid(dir) {
		return Config{}, errors.New("Введите путь без управляющих символов")
	}
	return mutate(path, func(root *yaml.Node) error {
		for _, node := range field(root, "servers").Content {
			if node.Kind != yaml.MappingNode || field(node, "host").Value != host {
				continue
			}
			for _, key := range []string{"pinned_dirs", "hidden_dirs"} {
				list := field(node, key)
				var dirs []string
				if list.Kind != 0 {
					if e := list.Decode(&dirs); e != nil {
						return e
					}
				}
				target := RemoteHomeKey(dir, home)
				dirs = slices.DeleteFunc(dirs, func(v string) bool { return RemoteHomeKey(v, home) == target })
				if (key == "hidden_dirs") == hide {
					dirs = append([]string{dir}, dirs...)
				}
				if e := list.Encode(dirs); e != nil {
					return e
				}
			}
			return nil
		}
		return fmt.Errorf("сервер %s отсутствует в конфиге", host)
	})
}

// EnableWebSessions opts an existing desktop alias into its newly deployed service.
func EnableWebSessions(path, host string) error {
	c, e := Load(path)
	if os.IsNotExist(e) {
		return nil
	}
	if e != nil {
		return e
	}
	h, ok := c.Host(host)
	if !ok || h.WebSessions {
		return nil
	}
	_, e = mutate(path, func(root *yaml.Node) error {
		for _, node := range field(root, "servers").Content {
			if field(node, "host").Value == host {
				return field(node, "web_sessions").Encode(true)
			}
		}
		return nil
	})
	return e
}

func lookupField(parent *yaml.Node, key string) *yaml.Node {
	for i := 0; i < len(parent.Content); i += 2 {
		if parent.Content[i].Value == key {
			return parent.Content[i+1]
		}
	}
	return nil
}

var nodePalette = []string{"#89b4fa", "#a6e3a1", "#cba6f7", "#f9e2af", "#f38ba8", "#94e2d5"}

// UpsertNode adds or updates an HTTPS/WS node entry in config.yaml, preserving
// existing servers, presets, and unrelated YAML fields, and writes mode 0600.
func UpsertNode(path string, srv Server) error {
	srv.Host = strings.TrimSpace(srv.Host)
	srv.URL = strings.TrimRight(strings.TrimSpace(srv.URL), "/")
	srv.Token = strings.TrimSpace(srv.Token)
	if !Alias.MatchString(srv.Host) {
		return fmt.Errorf("некорректный алиас %q", srv.Host)
	}
	if !srv.IsNode() || !validNodeURL(srv.URL) || !Valid(srv.Token) {
		return fmt.Errorf("для узла %q требуются корректные url и token", srv.Host)
	}
	if srv.Color != "" && !rgb.MatchString(srv.Color) {
		return fmt.Errorf("некорректный цвет %q", srv.Color)
	}
	return WithLock(path, func() error {
		b, err := os.ReadFile(path)
		if os.IsNotExist(err) {
			if srv.Color == "" {
				srv.Color = nodePalette[0]
			}
			fresh := Config{
				CopyOnSelect: true,
				Persistent:   true,
				Theme:        Themes[0],
				Servers:      []Server{srv},
			}
			for _, a := range agents.Defaults() {
				fresh.Presets = append(fresh.Presets, Preset{Name: a.Name, Command: a.Command})
			}
			fresh.Presets = append(fresh.Presets, Preset{Name: "Shell"})
			out, err := yaml.Marshal(&fresh)
			if err != nil {
				return err
			}
			if _, err := decode(out); err != nil {
				return err
			}
			return Atomic(path, out)
		}
		if err != nil {
			return err
		}
		if _, err := decode(b); err != nil {
			return err
		}
		var doc yaml.Node
		if err := yaml.Unmarshal(b, &doc); err != nil {
			return err
		}
		if len(doc.Content) == 0 {
			return errors.New("пустой конфиг")
		}
		list := field(doc.Content[0], "servers")
		updated := false
		for _, node := range list.Content {
			if node.Kind != yaml.MappingNode {
				continue
			}
			hostNode := lookupField(node, "host")
			if hostNode == nil || !strings.EqualFold(hostNode.Value, srv.Host) {
				continue
			}
			if err := field(node, "host").Encode(srv.Host); err != nil {
				return err
			}
			if err := field(node, "url").Encode(srv.URL); err != nil {
				return err
			}
			if err := field(node, "token").Encode(srv.Token); err != nil {
				return err
			}
			if srv.Color != "" {
				if err := field(node, "color").Encode(srv.Color); err != nil {
					return err
				}
			} else if lookupField(node, "color") == nil {
				if err := field(node, "color").Encode(nodePalette[0]); err != nil {
					return err
				}
			}
			if srv.Group != "" {
				if err := field(node, "group").Encode(srv.Group); err != nil {
					return err
				}
			}
			updated = true
			break
		}
		if !updated {
			if srv.Color == "" {
				srv.Color = nodePalette[len(list.Content)%len(nodePalette)]
			}
			var n yaml.Node
			if err := n.Encode(srv); err != nil {
				return err
			}
			list.Content = append(list.Content, &n)
		}
		out, err := yaml.Marshal(&doc)
		if err != nil {
			return err
		}
		if _, err := decode(out); err != nil {
			return err
		}
		return Atomic(path, out)
	})
}

func WithLock(path string, fn func() error) error {
	if e := os.MkdirAll(filepath.Dir(path), 0700); e != nil {
		return e
	}
	lock, e := os.OpenFile(path+".lock", os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lock.Close()
	if e = lockFile(lock); e != nil {
		return e
	}
	return fn()
}

func mutate(path string, change func(*yaml.Node) error) (Config, error) {
	var next Config
	err := WithLock(path, func() error { var e error; next, e = updateLocked(path, change); return e })
	return next, err
}
func updateLocked(path string, change func(*yaml.Node) error) (Config, error) {
	b, e := os.ReadFile(path)
	if e != nil {
		return Config{}, e
	}
	if _, e = decode(b); e != nil {
		return Config{}, e
	}
	var doc yaml.Node
	if e = yaml.Unmarshal(b, &doc); e != nil {
		return Config{}, e
	}
	if e = change(doc.Content[0]); e != nil {
		return Config{}, e
	}
	b, e = yaml.Marshal(&doc)
	if e != nil {
		return Config{}, e
	}
	next, e := decode(b)
	if e != nil {
		return Config{}, e
	}
	if e = Atomic(path, b); e != nil {
		return Config{}, e
	}
	return next, nil
}
func Atomic(path string, b []byte) error {
	if e := os.MkdirAll(filepath.Dir(path), 0700); e != nil {
		return e
	}
	f, e := os.CreateTemp(filepath.Dir(path), ".srv-*")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	if e = f.Chmod(0600); e == nil {
		if _, e = f.Write(b); e == nil {
			e = f.Sync()
		}
	}
	ce := f.Close()
	if e != nil {
		return e
	}
	if ce != nil {
		return ce
	}
	return os.Rename(f.Name(), path)
}
