//go:build !windows

package web

import (
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"srv.local/launcher/internal/command"
	"srv.local/launcher/internal/config"
)

type folderListing struct {
	Path   string   `json:"path"`
	Parent string   `json:"parent"`
	Dirs   []string `json:"dirs"`
}

func (h *hub) folders(w http.ResponseWriter, r *http.Request, v viewer) {
	host, path := r.URL.Query().Get("host"), r.URL.Query().Get("path")
	if host == "" {
		host = "local"
	}
	if v.policy != nil && host != "local" {
		http.Error(w, "Папка запрещена политикой доступа", http.StatusForbidden)
		return
	}
	if path == "" {
		if v.policy != nil && len(v.policy.AllowedDirs) > 0 {
			path = v.policy.AllowedDirs[0]
		} else {
			path = "~"
		}
	}
	if _, ok := h.hosts[host]; !ok || len(path) > 4096 || !config.Valid(path) {
		http.Error(w, "Папка недоступна", 400)
		return
	}
	var home string
	if v.policy != nil {
		var err error
		home, err = os.UserHomeDir()
		var ok bool
		path, ok = resolveAllowedPath(home, path, v.policy.AllowedDirs)
		if err != nil || !ok {
			http.Error(w, "Папка запрещена политикой доступа", http.StatusForbidden)
			return
		}
	}
	list, err := listFolders(host, path)
	if err != nil {
		http.Error(w, "Не удалось прочитать папку", 404)
		return
	}
	if v.policy != nil {
		filtered := make([]string, 0, len(list.Dirs))
		for _, name := range list.Dirs {
			if pathAllowed(home, filepath.Join(list.Path, name), v.policy.AllowedDirs) {
				filtered = append(filtered, name)
			}
		}
		list.Dirs = filtered
		if !pathAllowed(home, list.Parent, v.policy.AllowedDirs) {
			list.Parent = list.Path
		}
	}
	jsonOut(w, list)
}
func listFolders(host, path string) (folderListing, error) {
	out := folderListing{Dirs: []string{}}
	if host == "local" {
		home, e := os.UserHomeDir()
		if e != nil {
			return out, e
		}
		path = filepath.Clean(absoluteFolder(home, path))
		items, e := os.ReadDir(path)
		if e != nil {
			return out, e
		}
		for _, d := range items {
			if len(out.Dirs) >= 300 {
				break
			}
			if strings.HasPrefix(d.Name(), ".") {
				continue
			}
			if d.IsDir() {
				out.Dirs = append(out.Dirs, d.Name())
				continue
			}
			if d.Type()&os.ModeSymlink != 0 {
				if st, e := os.Stat(filepath.Join(path, d.Name())); e == nil && st.IsDir() {
					out.Dirs = append(out.Dirs, d.Name())
				}
			}
		}
	} else {
		program := `case "$1" in '~') p=$HOME;; '~/'*) p=$HOME/${1#??};; /*) p=$1;; *) p=$HOME/$1;; esac
cd -- "$p" || exit
printf '%s\000' "$PWD"
for d in */; do
  [ -d "$d" ] || continue
  printf '%s\000' "${d%/}"
done`
		text, e := command.Run(5*time.Second, nil, "ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oClearAllForwardings=yes", "--", host, "sh -c "+command.Quote(program)+" srv "+command.Quote(path))
		if e != nil {
			return out, e
		}
		parts := strings.Split(text, "\x00")
		if len(parts) < 2 || !strings.HasPrefix(parts[0], "/") {
			return out, errors.New("неверный ответ сервера")
		}
		path = parts[0]
		for _, name := range parts[1:] {
			if len(out.Dirs) >= 300 {
				break
			}
			if name != "" && config.Valid(name) {
				out.Dirs = append(out.Dirs, name)
			}
		}
	}
	out.Path, out.Parent = path, filepath.Dir(path)
	return out, nil
}
func absoluteFolder(home, path string) string {
	switch {
	case path == "~":
		return home
	case strings.HasPrefix(path, "~/"):
		return filepath.Join(home, path[2:])
	case filepath.IsAbs(path):
		return path
	default:
		return filepath.Join(home, path)
	}
}

func rawAbsoluteFolder(home, path string) string {
	home = strings.TrimRight(home, "/")
	if home == "" {
		home = "/"
	}
	switch {
	case path == "~":
		return home
	case strings.HasPrefix(path, "~/"):
		return home + "/" + path[2:]
	case filepath.IsAbs(path):
		return path
	default:
		return home + "/" + path
	}
}

const maxResolveSteps = 512

func resolveWalk(abs string, depth int, steps *int) (string, bool) {
	if depth > 40 || !filepath.IsAbs(abs) {
		return "", false
	}
	if steps == nil {
		n := 0
		steps = &n
	}
	cur := "/"
	for _, part := range strings.Split(abs, "/") {
		switch part {
		case "", ".":
			continue
		case "..":
			cur = filepath.Dir(cur)
			continue
		}
		*steps++
		if *steps > maxResolveSteps {
			return "", false
		}
		next := filepath.Join(cur, part)
		fi, err := os.Lstat(next)
		if err != nil {
			if os.IsNotExist(err) {
				cur = next
				continue
			}
			return "", false
		}
		if fi.Mode()&os.ModeSymlink != 0 {
			link, err := os.Readlink(next)
			if err != nil {
				return "", false
			}
			if !filepath.IsAbs(link) {
				if cur == "/" {
					link = "/" + link
				} else {
					link = cur + "/" + link
				}
			}
			resolved, ok := resolveWalk(link, depth+1, steps)
			if !ok {
				return "", false
			}
			cur = resolved
			continue
		}
		cur = next
	}
	return filepath.Clean(cur), true
}

func isWithin(target, root string) bool {
	if target == root {
		return true
	}
	if root == "/" {
		return strings.HasPrefix(target, "/")
	}
	return strings.HasPrefix(target, root+string(os.PathSeparator))
}

func resolveAllowedPath(home, target string, allowed []string) (string, bool) {
	if target == "" || len(target) > 4096 || !config.Valid(target) || !filepath.IsAbs(home) {
		return "", false
	}
	resolvedTarget, ok := resolveWalk(rawAbsoluteFolder(home, target), 0, nil)
	if !ok {
		return "", false
	}
	roots := allowed
	if len(roots) == 0 {
		roots = []string{home}
	}
	for _, root := range roots {
		if root == "" || !config.Valid(root) {
			continue
		}
		resolvedRoot, ok := resolveWalk(rawAbsoluteFolder(home, root), 0, nil)
		if ok && isWithin(resolvedTarget, resolvedRoot) {
			return resolvedTarget, true
		}
	}
	return "", false
}

func pathAllowed(home, target string, allowed []string) bool {
	_, ok := resolveAllowedPath(home, target, allowed)
	return ok
}
