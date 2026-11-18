package setup

import (
	"bytes"
	_ "embed"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

//go:embed alacritty.toml
var alacritty []byte

//go:embed ghostty.conf
var ghostty []byte

func profile(path string, data []byte) (string, error) {
	if e := os.MkdirAll(filepath.Dir(path), 0700); e != nil {
		return "", e
	}
	existing, e := os.ReadFile(path)
	if e == nil {
		if bytes.Equal(existing, data) {
			return path, nil
		}
		ext := filepath.Ext(path)
		path = filepath.Join(filepath.Dir(path), "srv"+ext)
		existing, e = os.ReadFile(path)
		if e == nil && bytes.Equal(existing, data) {
			return path, nil
		}
	}
	if e != nil && !os.IsNotExist(e) {
		return "", e
	}
	f, e := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if e != nil {
		return "", e
	}
	_, e = f.Write(data)
	if err := f.Close(); e == nil {
		e = err
	}
	return path, e
}
func Run(name string) error {
	home, e := os.UserHomeDir()
	if e != nil {
		return e
	}
	conf := os.Getenv("XDG_CONFIG_HOME")
	if conf == "" {
		conf = filepath.Join(home, ".config")
	}
	var path string
	var data []byte
	switch name {
	case "alacritty":
		path = filepath.Join(conf, name, "alacritty.toml")
		data = alacritty
		// 0.13 accepts OSC 52 writes but predates [terminal].osc52.
		if out, _ := exec.Command("alacritty", "--version").Output(); strings.HasPrefix(string(out), "alacritty 0.13.") {
			data = bytes.ReplaceAll(data, []byte("[terminal]\nosc52 = \"CopyPaste\"\n"), nil)
		}
	case "ghostty":
		path = filepath.Join(conf, name, "config")
		data = ghostty
	default:
		return errors.New("srv setup alacritty | ghostty")
	}
	written, e := profile(path, data)
	if e != nil {
		return e
	}
	fmt.Println(written)
	if runtime.GOOS == "linux" && name == "alacritty" {
		dir := os.Getenv("XDG_DATA_HOME")
		if dir == "" {
			dir = filepath.Join(home, ".local", "share")
		}
		bin, _ := os.Executable()
		quote := func(s string) string {
			return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`, "$", "\\$", "%", "%%").Replace(s) + `"`
		}
		desktop := "[Desktop Entry]\nType=Application\nName=SRV Workspace\nTerminal=false\nExec=alacritty --config-file " + quote(written) + " -e " + quote(bin) + "\nCategories=System;TerminalEmulator;\n"
		_, e = profile(filepath.Join(dir, "applications", "srv-workspace.desktop"), []byte(desktop))
	}
	return e
}
