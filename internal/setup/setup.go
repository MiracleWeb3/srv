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

//go:embed wezterm.lua
var wezterm []byte

// A generated profile can be refreshed atomically. A hand-written primary
// profile is preserved and the desktop entry points to the companion profile.
func profile(path string, data []byte) (string, error) {
	header := "# Managed by srv setup\n"
	if filepath.Ext(path) == ".lua" {
		header = "-- Managed by srv setup\n"
	}
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0700); err != nil {
		return "", err
	}
	payload := append([]byte(header), data...)
	for _, candidate := range []string{path, filepath.Join(dir, "srv"+filepath.Ext(path))} {
		existing, err := os.ReadFile(candidate)
		if err != nil && !os.IsNotExist(err) {
			return "", err
		}
		if bytes.Equal(existing, payload) {
			return candidate, nil
		}
		if err == nil && !bytes.HasPrefix(existing, []byte(header)) && !bytes.Equal(bytes.TrimSpace(existing), bytes.TrimSpace(data)) {
			continue
		}
		tmp, err := os.CreateTemp(dir, ".srv-profile-*")
		if err != nil {
			return "", err
		}
		defer os.Remove(tmp.Name())
		if _, err = tmp.Write(payload); err != nil {
			tmp.Close()
			return "", err
		}
		if err = tmp.Close(); err != nil {
			return "", err
		}
		if existing == nil {
			err = os.Link(tmp.Name(), candidate)
		} else {
			err = os.Rename(tmp.Name(), candidate)
		}
		if err != nil {
			return "", err
		}
		return candidate, nil
	}
	return "", fmt.Errorf("оба пути заняты пользовательскими профилями в %s", dir)
}
func Run(name string) error {
	home, e := os.UserHomeDir()
	if e != nil {
		return e
	}
	conf := os.Getenv("XDG_CONFIG_HOME")
	if conf == "" && runtime.GOOS == "windows" {
		conf, _ = os.UserConfigDir()
	}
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
	case "wezterm":
		path = filepath.Join(conf, name, "wezterm.lua")
		data = wezterm
	case "ghostty":
		path = filepath.Join(conf, name, "config")
		data = ghostty
	default:
		return errors.New("srv setup wezterm | ghostty | alacritty")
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
