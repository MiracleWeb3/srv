// Package terminal is the host-independent workspace control protocol. Only
// local clients inheriting a private workspace socket can address its panes.
package terminal

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"strconv"
	"time"
)

type Pane struct {
	Peer                            string
	ID, PID, X, Y, Width, Height    int
	Title, Host, Dir, Agent, Socket string
}
type Tab struct {
	ID                      int
	Title                   string
	Active, Highlight, Zoom bool
	Panes                   []Pane
}
type Spec struct {
	Color, Placement                string
	Ratio                           float64
	Title, Host, Dir, Agent, Socket string
	Args                            []string
}
type Request struct {
	Op      string
	ID, Tab int
	Text    string
	Specs   []Spec
	Split   bool
	Ratio   float64
}
type Reply struct {
	Tabs        []Tab
	ID          int
	Text, Error string
}
type Features struct{ Tabs, Splits, Move, Mouse, Keyboard, Clipboard bool }
type Driver interface {
	Name() string
	Capabilities() Features
	ListTabs() ([]Tab, error)
	LaunchTab(...Spec) (int, error)
	LaunchSplit(...Spec) (int, error)
	FocusTab(int) error
	FocusPane(int) error
	ClosePane(int) error
	DetachToNewTab(int) error
	MergeIntoTab(int, int) error
	HighlightTab(int) error
	SendText(int, string) error
	SetTabTitle(int, string) error
}
type BuiltinMuxDriver struct{}

var _ Driver = BuiltinMuxDriver{}

func Socket() string { return os.Getenv("SRV_WORKSPACE_SOCKET") }
func PaneID() int    { n, _ := strconv.Atoi(os.Getenv("SRV_PANE_ID")); return n }
func Call(r Request) (Reply, error) {
	var reply Reply
	if Socket() == "" {
		return reply, errors.New("команда доступна внутри рабочего пространства srv")
	}
	conn, e := net.DialTimeout("unix", Socket(), time.Second)
	if e != nil {
		return reply, e
	}
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(8 * time.Second))
	if e = json.NewEncoder(conn).Encode(r); e == nil {
		e = json.NewDecoder(conn).Decode(&reply)
	}
	if e == nil && reply.Error != "" {
		e = errors.New(reply.Error)
	}
	return reply, e
}
func action(op string, id, tab int, text string) error {
	_, e := Call(Request{Op: op, ID: id, Tab: tab, Text: text})
	return e
}
func (BuiltinMuxDriver) Name() string           { return "Built-in Mux" }
func (BuiltinMuxDriver) Capabilities() Features { return Features{true, true, true, true, true, true} }
func (BuiltinMuxDriver) ListTabs() ([]Tab, error) {
	r, e := Call(Request{Op: "list"})
	return r.Tabs, e
}
func (BuiltinMuxDriver) LaunchTab(s ...Spec) (int, error) {
	var ratio float64
	if len(s) > 0 {
		ratio = s[0].Ratio
	}
	r, e := Call(Request{Op: "launch", Specs: s, Ratio: ratio})
	return r.ID, e
}
func (BuiltinMuxDriver) LaunchSplit(s ...Spec) (int, error) {
	r, e := Call(Request{Op: "launch", Specs: s, Split: true})
	return r.ID, e
}
func (BuiltinMuxDriver) FocusTab(t int) error              { return action("focus", 0, t, "") }
func (BuiltinMuxDriver) DetachToNewTab(i int) error        { return action("detach", i, 0, "") }
func (BuiltinMuxDriver) MergeIntoTab(i, t int) error       { return action("merge", i, t, "") }
func (BuiltinMuxDriver) HighlightTab(t int) error          { return action("highlight", 0, t, "") }
func (BuiltinMuxDriver) SendText(i int, s string) error    { return action("paste", i, 0, s) }
func (BuiltinMuxDriver) SetTabTitle(t int, s string) error { return action("title", 0, t, s) }
func Host() string {
	for _, v := range [][2]string{{"KITTY_PID", "Kitty"}, {"KITTY_WINDOW_ID", "Kitty"}, {"WEZTERM_PANE", "WezTerm"}, {"WT_SESSION", "Windows Terminal"}, {"GHOSTTY_RESOURCES_DIR", "Ghostty"}, {"ITERM_SESSION_ID", "iTerm2"}, {"ALACRITTY_WINDOW_ID", "Alacritty"}, {"KONSOLE_VERSION", "Konsole"}, {"VTE_VERSION", "VTE"}, {"FOOT_CLIENT_PID", "Foot"}} {
		if os.Getenv(v[0]) != "" {
			return v[1]
		}
	}
	for _, k := range []string{"TERM_PROGRAM", "TERM"} {
		if s := os.Getenv(k); s != "" {
			return s
		}
	}
	return "TTY"
}
func Label() string { return fmt.Sprintf("Built-in Mux · %s", Host()) }

func (BuiltinMuxDriver) FocusPane(i int) error { return action("focus", i, 0, "") }
func (BuiltinMuxDriver) ClosePane(i int) error { return action("close", i, 0, "") }
