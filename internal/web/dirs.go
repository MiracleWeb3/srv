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
	Path       string   `json:"path"`
	Parent     string   `json:"parent"`
	Dirs       []string `json:"dirs"`
	Missing    bool     `json:"missing,omitempty"`
	Suggestion string   `json:"suggestion,omitempty"`
	CanCreate  bool     `json:"can_create,omitempty"`
}

func (h *hub) folders(w http.ResponseWriter, r *http.Request, v viewer) {
	host, path := r.URL.Query().Get("host"), r.URL.Query().Get("path")
	if host == "" {
		host = "local"
	}
	if v.policy != nil && host != "local" {
		http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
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
		http.Error(w, "Directory unavailable", 400)
		return
	}
	var home string
	if host == "local" || v.policy != nil {
		var err error
		home, err = os.UserHomeDir()
		if v.policy != nil {
			var ok bool
			resolved, allowed := resolveAllowedPath(home, path, v.policy.AllowedDirs)
			if err != nil || !allowed {
				if err == nil {
					if sug := suggestWithinAllowed(home, path, v.policy.AllowedDirs); sug != "" {
						jsonOut(w, folderListing{
							Path:       path,
							Parent:     "",
							Dirs:       []string{},
							Missing:    true,
							Suggestion: sug,
							CanCreate:  false,
						})
						return
					}
				}
				http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
				return
			}
			path, ok = resolved, allowed
			_ = ok
		}
	}
	list, err := listFolders(host, path)
	if err != nil {
		if host == "local" && errors.Is(err, os.ErrNotExist) && home != "" {
			abs := filepath.Clean(absoluteFolder(home, path))
			sug := suggestSimilarPath(abs)
			if v.policy != nil && sug != "" && !pathAllowed(home, sug, v.policy.AllowedDirs) {
				sug = ""
			}
			parent := filepath.Dir(abs)
			if v.policy != nil && !pathAllowed(home, parent, v.policy.AllowedDirs) {
				parent = abs
			}
			jsonOut(w, folderListing{
				Path:       abs,
				Parent:     parent,
				Dirs:       []string{},
				Missing:    true,
				Suggestion: sug,
				CanCreate:  v.policy == nil || !v.policy.ReadOnly,
			})
			return
		}
		http.Error(w, "Failed to read directory", 404)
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

func (h *hub) createFolder(w http.ResponseWriter, r *http.Request, v viewer) {
	var req struct {
		Host string `json:"host"`
		Path string `json:"path"`
	}
	if !decode(w, r, &req) {
		return
	}
	if req.Host == "" {
		req.Host = "local"
	}
	if v.policy != nil && v.policy.ReadOnly {
		http.Error(w, "Read-only access", http.StatusForbidden)
		return
	}
	if v.policy != nil && req.Host != "local" {
		http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
		return
	}
	req.Path = strings.TrimSpace(req.Path)
	if _, ok := h.hosts[req.Host]; !ok || req.Path == "" || len(req.Path) > 4096 || !config.Valid(req.Path) {
		http.Error(w, "Invalid directory path", 400)
		return
	}
	var home string
	if req.Host == "local" {
		var err error
		home, err = os.UserHomeDir()
		if err != nil {
			http.Error(w, "Failed to resolve home directory", 500)
			return
		}
		target := filepath.Clean(absoluteFolder(home, req.Path))
		if v.policy != nil {
			resolved, ok := resolveAllowedPath(home, req.Path, v.policy.AllowedDirs)
			if !ok {
				http.Error(w, "Directory forbidden by access policy", http.StatusForbidden)
				return
			}
			target = resolved
		}
		if err := os.MkdirAll(target, 0o755); err != nil {
			http.Error(w, "Failed to create directory", 400)
			return
		}
		req.Path = target
	} else {
		program := `case "$1" in '~') p=$HOME;; '~/'*) p=$HOME/${1#??};; /*) p=$1;; *) p=$HOME/$1;; esac
mkdir -p -- "$p"`
		if _, err := command.Run(5*time.Second, nil, "ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oClearAllForwardings=yes", "--", req.Host, "sh -c "+command.Quote(program)+" srv "+command.Quote(req.Path)); err != nil {
			http.Error(w, "Failed to create directory", 400)
			return
		}
	}
	list, err := listFolders(req.Host, req.Path)
	if err != nil {
		http.Error(w, "Directory created, but failed to read it", 500)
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

func suggestWithinAllowed(home, rawPath string, allowed []string) string {
	if strings.Contains(rawPath, "..") {
		return ""
	}
	abs := filepath.Clean(rawAbsoluteFolder(home, rawPath))
	roots := allowed
	if len(roots) == 0 {
		roots = []string{home}
	}
	for _, root := range roots {
		if root == "" || !config.Valid(root) {
			continue
		}
		resolvedRoot, ok := resolveWalk(rawAbsoluteFolder(home, root), 0, nil)
		if !ok {
			continue
		}
		// Never bypass symlink/traversal rejections when the root prefix already matches exact case.
		if abs == resolvedRoot || strings.HasPrefix(abs, resolvedRoot+"/") {
			continue
		}
		if strings.EqualFold(abs, resolvedRoot) {
			if st, err := os.Stat(resolvedRoot); err == nil && st.IsDir() {
				return resolvedRoot
			}
		}
		prefix := resolvedRoot + "/"
		if len(abs) > len(prefix) && strings.EqualFold(abs[:len(prefix)], prefix) {
			cand := resolvedRoot + abs[len(resolvedRoot):]
			if resolved, ok := resolveAllowedPath(home, cand, allowed); ok {
				if st, err := os.Stat(resolved); err == nil && st.IsDir() {
					return resolved
				}
				if sug := suggestSimilarPath(resolved); sug != "" && pathAllowed(home, sug, allowed) {
					return sug
				}
			}
		}
	}
	// Workers often type "/" or "/project" thinking "/" is their own sandbox root.
	// If their home directory is allowed, suggest it (or an existing subdir inside it)
	// without ever granting access to host "/".
	if strings.HasPrefix(rawPath, "/") && pathAllowed(home, home, allowed) {
		if abs == "/" {
			if resolvedHome, ok := resolveAllowedPath(home, home, allowed); ok {
				if st, err := os.Stat(resolvedHome); err == nil && st.IsDir() {
					return resolvedHome
				}
			}
		} else {
			cand := filepath.Join(home, strings.TrimPrefix(abs, "/"))
			if resolved, ok := resolveAllowedPath(home, cand, allowed); ok {
				if st, err := os.Stat(resolved); err == nil && st.IsDir() {
					return resolved
				}
				if sug := suggestSimilarPath(resolved); sug != "" && pathAllowed(home, sug, allowed) {
					if st, err := os.Stat(sug); err == nil && st.IsDir() {
						return sug
					}
				}
			}
		}
	}
	return ""
}

func suggestSimilarPath(abs string) string {
	if !filepath.IsAbs(abs) {
		return ""
	}
	parts := strings.Split(strings.TrimPrefix(filepath.Clean(abs), "/"), "/")
	cur := "/"
	changed := false
	for i, part := range parts {
		if part == "" || part == "." {
			continue
		}
		exact := filepath.Join(cur, part)
		if st, err := os.Stat(exact); err == nil && st.IsDir() {
			cur = exact
			continue
		}
		best := matchSimilarSubdir(cur, part)
		if best == "" {
			if !changed {
				return ""
			}
			return filepath.Join(append([]string{cur}, parts[i:]...)...)
		}
		cur = filepath.Join(cur, best)
		changed = true
	}
	if !changed {
		return ""
	}
	return cur
}

func matchSimilarSubdir(parent, want string) string {
	entries, err := os.ReadDir(parent)
	if err != nil {
		return ""
	}
	wantLower := strings.ToLower(want)
	wantHidden := strings.HasPrefix(want, ".")
	maxDist := 0
	if len([]rune(wantLower)) >= 5 {
		maxDist = 2
	} else if len([]rune(wantLower)) >= 3 {
		maxDist = 1
	}
	bestName := ""
	bestDist := maxDist + 1
	for _, e := range entries {
		name := e.Name()
		if strings.HasPrefix(name, ".") && !wantHidden {
			continue
		}
		isDir := e.IsDir()
		if !isDir && e.Type()&os.ModeSymlink != 0 {
			if st, err := os.Stat(filepath.Join(parent, name)); err == nil && st.IsDir() {
				isDir = true
			}
		}
		if !isDir {
			continue
		}
		if strings.EqualFold(name, want) {
			return name
		}
		if maxDist == 0 {
			continue
		}
		d := editDistance(strings.ToLower(name), wantLower)
		if d > 0 && d < bestDist {
			bestDist = d
			bestName = name
		}
	}
	return bestName
}

func editDistance(a, b string) int {
	ra, rb := []rune(a), []rune(b)
	if len(ra) == 0 {
		return len(rb)
	}
	if len(rb) == 0 {
		return len(ra)
	}
	prev := make([]int, len(rb)+1)
	curr := make([]int, len(rb)+1)
	for j := range prev {
		prev[j] = j
	}
	for i := 1; i <= len(ra); i++ {
		curr[0] = i
		for j := 1; j <= len(rb); j++ {
			cost := 0
			if ra[i-1] != rb[j-1] {
				cost = 1
			}
			curr[j] = min(prev[j]+1, min(curr[j-1]+1, prev[j-1]+cost))
		}
		prev, curr = curr, prev
	}
	return prev[len(rb)]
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
			return out, errors.New("invalid server response")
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
