package ssh

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"srv.local/launcher/internal/config"
	"strconv"
	"strings"
)

type Project struct {
	config.Project
	Branch string
}
type Session struct{ Kind, ID, Name, Dir, Repo, Identity string }
type Receipt struct{ ID, Text string }
type Inventory struct {
	Projects []Project
	Sessions []Session
	Done     []Receipt
}

var webID = regexp.MustCompile(`^[a-f0-9]{32}$`)
var SocketID = regexp.MustCompile(`^s-[a-f0-9]{20}$`)
var WTPath = regexp.MustCompile(`^/tmp/wt-[A-Za-z0-9_.-]+$`)
var receiptID = regexp.MustCompile(`^done-[A-Za-z0-9.-]+$`)

func cachePath(host string) string {
	d, _ := os.UserCacheDir()
	return filepath.Join(d, "srv", "projects", host+".json")
}

var ignoredDirs = []string{"Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos", "Public", "Templates", "snap", ".cache", ".local", "node_modules", "vendor"}

func discoverable(dir string) bool {
	if !(path.IsAbs(dir) || strings.HasPrefix(dir, "~/")) || !config.Valid(dir) {
		return false
	}
	for _, part := range strings.Split(dir, "/") {
		if strings.HasPrefix(part, ".") || slices.Contains(ignoredDirs, part) {
			return false
		}
	}
	return true
}

type projectCache struct {
	Home string   `json:"home,omitempty"`
	Dirs []string `json:"dirs"`
}

func readCache(host string) (projectCache, error) {
	var cache projectCache
	data, e := os.ReadFile(cachePath(host))
	if os.IsNotExist(e) {
		return cache, nil
	}
	if e != nil {
		return cache, e
	}
	if bytes.HasPrefix(bytes.TrimSpace(data), []byte("[")) {
		e = json.Unmarshal(data, &cache.Dirs)
	} else {
		e = json.Unmarshal(data, &cache)
	}
	return cache, e
}
func CachedHome(host string) string { cache, _ := readCache(host); return cache.Home }

func Projects(h config.Server) []config.Project {
	cache, _ := readCache(h.Host)
	seen := map[string]bool{}
	for _, dir := range h.Hidden {
		seen[config.RemoteHomeKey(dir, cache.Home)] = true
	}
	var result []config.Project
	add := func(p config.Project) {
		key := config.RemoteHomeKey(p.Dir, cache.Home)
		if !seen[key] {
			result = append(result, p)
			seen[key] = true
		}
	}
	add(config.Project{Name: "Home directory", Dir: "~"})
	for _, dir := range h.Pinned {
		add(config.Project{Name: path.Base(dir), Dir: dir})
	}
	for _, p := range h.Repos() {
		add(p)
	}
	for _, dir := range cache.Dirs {
		if discoverable(dir) {
			add(config.Project{Name: path.Base(dir), Dir: dir})
		}
	}
	return result
}

// Serialize publication with pin/hide edits, including scans from another
// cockpit. Re-read preferences after the potentially slow remote find.
func saveCache(configPath, host string, fresh *projectCache) error {
	return config.WithLock(configPath, func() error {
		cfg, e := config.Load(configPath)
		if e != nil {
			return e
		}
		h, ok := cfg.Host(host)
		if !ok {
			return fmt.Errorf("server %s is not in config", host)
		}
		var cache projectCache
		if fresh == nil {
			cache, e = readCache(host)
			if e != nil || len(cache.Dirs) == 0 {
				return e
			}
		} else {
			cache = *fresh
		}
		hidden := map[string]bool{}
		for _, d := range h.Hidden {
			hidden[config.RemoteHomeKey(d, cache.Home)] = true
		}
		cache.Dirs = slices.DeleteFunc(cache.Dirs, func(d string) bool { return !discoverable(d) || hidden[config.RemoteHomeKey(d, cache.Home)] })
		b, e := json.Marshal(cache)
		if e != nil {
			return e
		}
		return config.Atomic(cachePath(host), b)
	})
}

func PruneCache(configPath, host string) error { return saveCache(configPath, host, nil) }
func SaveProjectCache(configPath, host, home string, dirs []string) error {
	return saveCache(configPath, host, &projectCache{Home: home, Dirs: dirs})
}
func Scan(h config.Server, configPath string) error {
	projects := h.Repos()
	args := []string{strconv.Itoa(len(projects))}
	for _, p := range projects {
		args = append(args, p.Dir)
	}
	args = append(args, strconv.Itoa(len(ignoredDirs)))
	args = append(args, ignoredDirs...)
	args = append(args, "~", "/var/www")
	args = append(args, h.Roots...)
	s, e := Script(h.Host, resolve+`set -eu
printf '%s\0' "$HOME"
declare -A seen roots; count=$1; shift
seen["$HOME"]=1
for ((i=0; i<count; i++)); do seen["$(realpath -m -- "$(resolve "$1")")"]=1; shift; done
skip=(-name '.*'); count=$1; shift
for ((i=0; i<count; i++)); do skip+=(-o -name "$1"); shift; done
for r; do
 d=$(resolve "$r"); [[ -d "$d" && -r "$d" && -x "$d" ]] || continue
 d=$(realpath -- "$d"); [[ -z ${roots["$d"]+x} ]] || continue; roots["$d"]=1
 while IFS= read -r -d '' dir; do
   dir=$(realpath -- "$dir") || continue
   [[ -z ${seen["$dir"]+x} ]] || continue
   seen["$dir"]=1
   if [[ "$dir" == "$HOME/"* ]]; then dir="~/${dir#"$HOME/"}"; fi
   printf '%s\0' "$dir"
 done < <(
   find "$d" -mindepth 1 -maxdepth 1 \( "${skip[@]}" \) -prune -o -type d -print0
   find "$d" -mindepth 1 -maxdepth 4 -name .git -printf '%h\0' -prune -o \( "${skip[@]}" \) -prune
 )
done`, args...)
	if e != nil {
		return e
	}
	home, paths, ok := strings.Cut(s, "\x00")
	if !ok || !path.IsAbs(home) || !config.Valid(home) {
		return errors.New("invalid folder scan response")
	}
	var dirs []string
	for _, d := range strings.Split(paths, "\x00") {
		if (path.IsAbs(d) || strings.HasPrefix(d, "~/")) && config.Valid(d) {
			dirs = append(dirs, d)
		}
	}
	sort.Strings(dirs)
	return saveCache(configPath, h.Host, &projectCache{Home: home, Dirs: dirs})
}

const inventoryScript = resolve + `set -eu
emit(){ printf '%s\0' "$@"; }
for raw; do
 dir=$(resolve "$raw"); branch='—'
 if git -C "$dir" rev-parse --git-dir >/dev/null 2>&1; then
   branch=$(git -C "$dir" symbolic-ref -q --short HEAD || git -C "$dir" rev-parse --short HEAD)
   if [[ -n $(git --no-optional-locks -C "$dir" status --porcelain -unormal 2>/dev/null | head -c 1) ]]; then branch+='*'; fi
   wt=''; ref=''
   while IFS= read -r -d '' field; do
     case "$field" in 'worktree '*) wt=${field#worktree };; 'branch refs/heads/'*) ref=${field#branch refs/heads/};;
       '') if [[ "$wt" == /tmp/wt-* && -d "$wt" && -O "$wt" && -f "$wt/.git" ]]; then emit W "$wt" "$ref" "$raw" "$(stat -c %d:%i -- "$wt")"; fi; wt='';ref='';;
     esac
   done < <(git -C "$dir" worktree list --porcelain -z)
 fi
 emit P "$raw" "$branch" '' ''
done
d="$HOME/.srv-dtach"
if [[ -d "$d" && ! -L "$d" && -O "$d" && $(stat -c %a "$d") == 700 ]]; then
 for f in "$d"/s-*; do
   [[ -S "$f" && -O "$f" ]] || continue
   socket=${f##*/}; label="$socket"; dir=''
   if [[ -f "$f.info" ]]; then { IFS= read -r label; IFS= read -r dir; } < "$f.info" || :; fi
   emit D "$socket" "$label" "$dir" "$(stat -c %d:%i -- "$f")"
 done
 for f in "$d"/done-*; do [[ -f "$f" && -O "$f" && ! -L "$f" ]] || continue; emit N "${f##*/}" "$(head -c 512 "$f")" '' ''; done
fi`

func Inspect(h config.Server) (Inventory, error) {
	var r Inventory
	if h.WebSessions {
		var sessions []struct {
			ID, Agent, Dir string
			Exited         bool
		}
		raw, err := Script(h.Host, `exec "$HOME/.local/bin/srv" web ls`)
		if err != nil {
			return r, err
		}
		if err = json.Unmarshal([]byte(raw), &sessions); err != nil {
			return r, err
		}
		for _, s := range sessions {
			if !s.Exited && webID.MatchString(s.ID) {
				r.Sessions = append(r.Sessions, Session{Kind: "web", ID: s.ID, Name: s.Agent, Dir: s.Dir})
			}
		}
	}
	paths := Projects(h)
	names := map[string]string{}
	args := []string{}
	for _, p := range paths {
		args = append(args, p.Dir)
		names[p.Dir] = p.Name
	}
	data, e := Script(h.Host, inventoryScript, args...)
	if e != nil {
		return r, e
	}
	fields := strings.Split(data, "\x00")
	if len(fields)%5 != 1 || fields[len(fields)-1] != "" {
		return r, errors.New("invalid inventory response; check output from SSH startup files")
	}
	seen := map[string]bool{}
	for i := 0; i+4 < len(fields); i += 5 {
		kind, id, label, dir, ident := fields[i], fields[i+1], fields[i+2], fields[i+3], fields[i+4]
		if !config.Valid(id) || !config.Valid(label) || !config.Valid(dir) || seen[kind+id] {
			continue
		}
		seen[kind+id] = true
		switch kind {
		case "P":
			r.Projects = append(r.Projects, Project{config.Project{Name: names[id], Dir: id}, label})
		case "W":
			if WTPath.MatchString(id) {
				r.Sessions = append(r.Sessions, Session{"worktree", id, label, id, dir, ident})
			}
		case "D":
			if SocketID.MatchString(id) {
				r.Sessions = append(r.Sessions, Session{"dtach", id, label, dir, "", ident})
			}
		case "N":
			if receiptID.MatchString(id) {
				r.Done = append(r.Done, Receipt{id, label})
			}
		}
	}
	return r, nil
}
func Ack(h string, ids []string) error {
	for _, id := range ids {
		if !receiptID.MatchString(id) {
			return errors.New("receipt id")
		}
	}
	_, e := Script(h, `for id; do rm -f -- "$HOME/.srv-dtach/$id" || exit 1; done`, ids...)
	return e
}
func CreateTree(h, repo, dir, branch string, createBase bool) error {
	if !WTPath.MatchString(dir) || !strings.HasPrefix(branch, "wt-") {
		return errors.New("worktree path")
	}
	_, e := Script(h, resolve+`set -eu; umask 077
base=$(resolve "$1")
if [[ "$4" == true ]]; then mkdir -p -- "$base"; fi
git -C "$base" rev-parse --verify HEAD >/dev/null || { echo 'Worktree requires a Git repository with at least one commit. Toggle W off for a normal launch.' >&2; exit 1; }
mkdir -m700 -- "$2"
if ! git -C "$base" worktree add -b "$3" "$2" HEAD; then rmdir -- "$2" 2>/dev/null || :; exit 1; fi`, repo, dir, branch, strconv.FormatBool(createBase))
	return e
}
func Delete(h string, s Session) (string, error) {
	if s.Kind == "web" && webID.MatchString(s.ID) {
		return Script(h, `exec "$HOME/.local/bin/srv" web close "$1"`, s.ID)
	}
	if s.Kind == "worktree" && WTPath.MatchString(s.ID) {
		return Script(h, resolve+`set -eu
base=$(resolve "$1"); target=$2; branch=$3
[[ -O "$target" && ! -L "$target" && -f "$target/.git" && $(stat -c %d:%i "$target") == "$4" ]] || { echo 'Worktree changed' >&2; exit 1; }
[[ $(git -C "$target" rev-parse --show-toplevel) == "$target" && $(git -C "$target" rev-parse --path-format=absolute --git-common-dir) == "$(git -C "$base" rev-parse --path-format=absolute --git-common-dir)" ]] || exit 1
actual=$(git -C "$target" symbolic-ref -q --short HEAD || :); [[ "$actual" == "$branch" ]] || exit 1
changes=$(git -C "$target" status --porcelain --ignored)
[[ -z "$changes" ]] || { echo 'Save or commit changes first, including untracked/ignored files.' >&2; exit 1; }
for info in "$HOME"/.srv-dtach/s-*.info; do [[ -f "$info" && -S "${info%.info}" ]] || continue; [[ $(sed -n '2p' "$info") != "$target" ]] || { echo 'Stop the worktree dtach session first.' >&2; exit 1; }; done
git -C "$base" worktree remove -- "$target"
if [[ "$branch" == wt-* ]]; then git -C "$base" branch -d -- "$branch" || echo "Branch kept: $branch"; fi`, s.Repo, s.ID, s.Name, s.Identity)
	}
	if s.Kind == "dtach" && SocketID.MatchString(s.ID) {
		return Script(h, `set -eu
d="$HOME/.srv-dtach"; f="$d/$1"
[[ ! -L "$d" && -O "$d" && $(stat -c %a "$d") == 700 && -S "$f" && -O "$f" && $(stat -c %d:%i "$f") == "$2" ]] || exit 1
while read -r num ref protocol flags type state inode path; do
 [[ "$path" == "$f" && "$flags" == 00010000 ]] || continue
 for pid in $(pgrep -u "$(id -u)" -x dtach); do
  for fd in /proc/"$pid"/fd/*; do
   if [[ $(readlink "$fd" || :) == "socket:[$inode]" ]]; then kill -TERM "$pid" && { [[ -S "$f" && $(stat -c %d:%i "$f") != "$2" ]] || rm -f -- "$f.info"; }; exit; fi
  done
 done
done < /proc/net/unix
echo 'Socket no longer belongs to a running dtach session.' >&2; exit 1`, s.ID, s.Identity)
	}
	return "", fmt.Errorf("unsupported target %s", s.Kind)
}
