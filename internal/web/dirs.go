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

func (h *hub) folders(w http.ResponseWriter, r *http.Request) {
	host, path := r.URL.Query().Get("host"), r.URL.Query().Get("path")
	if host == "" {
		host = "local"
	}
	if path == "" {
		path = "~"
	}
	if _, ok := h.hosts[host]; !ok || len(path) > 4096 || !config.Valid(path) {
		http.Error(w, "Папка недоступна", 400)
		return
	}
	list, err := listFolders(host, path)
	if err != nil {
		http.Error(w, "Не удалось прочитать папку", 404)
		return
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
