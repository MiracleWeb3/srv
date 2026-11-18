package kitty

import (
	"os"
	"path/filepath"
	"regexp"
	"srv.local/launcher/internal/config"
	"strings"
)

var ID = regexp.MustCompile(`^[1-9][0-9]*$`)

type winJSON struct {
	ID         int
	Title      string
	Cmdline    []string
	Vars       map[string]string            `json:"user_vars"`
	Foreground []struct{ Cmdline []string } `json:"foreground_processes"`
}

// Read a local process's destination. Refuse command-line route and login
// overrides because scp must resolve to exactly the same configured account.
func peerAlias(a []string, c config.Config) string {
	if len(a) < 2 {
		return ""
	}
	switch filepath.Base(a[0]) {
	case "srv":
		// The proxy owns the Kitty window. Its SSH destination is fixed at startup.
		exe, e := os.Executable()
		if e != nil || filepath.Clean(a[0]) != exe || len(a) < 4 || a[1] != "run" {
			return ""
		}
		host := ""
		for i := 2; i < len(a); i++ {
			switch a[i] {
			case "--":
				if h, ok := c.Host(host); ok {
					return h.Host
				}
				return ""
			case "-persistent", "-persistent=false", "-persistent=true", "-mkdir":
			case "-host", "-dir", "-name", "-attach":
				if i+1 >= len(a) {
					return ""
				}
				if a[i] == "-host" {
					host = a[i+1]
				}
				i++
			default:
				return ""
			}
		}
		if h, ok := c.Host(host); ok {
			return h.Host
		}
		return ""

	case "ssh":
		a = a[1:]
	case "kitten":
		if len(a) < 3 || a[1] != "ssh" {
			return ""
		}
		a = a[2:]
	default:
		return ""
	}
	for i := 0; i < len(a); i++ {
		v := a[i]
		if v == "-oIPQoS=lowdelay" || v == "-oTCPKeepAlive=yes" || v == "-oServerAliveInterval=3" || v == "-oServerAliveCountMax=2" || v == "-oCompression=no" || v == "-oConnectTimeout=6" || v == "-oEscapeChar=none" {
			continue
		}
		if v == "--kitten" {
			i++
			continue
		}
		if v == "-t" || v == "-tt" || v == "-q" || v == "--" {
			continue
		}
		if h, ok := c.Host(v); ok {
			return h.Host
		}
		break
	}
	return ""
}
func peer(w winJSON, c config.Config) string {
	if h := peerAlias(w.Cmdline, c); h != "" {
		return h
	}
	if len(w.Cmdline) == 0 {
		return ""
	}
	switch strings.TrimLeft(filepath.Base(w.Cmdline[0]), "-") {
	case "sh", "bash", "zsh", "fish", "dash", "nu":
		for _, p := range w.Foreground {
			if h := peerAlias(p.Cmdline, c); h != "" {
				return h
			}
		}
	}
	return ""
}
