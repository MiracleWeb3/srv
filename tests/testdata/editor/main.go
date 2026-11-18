// Interactive Bubble Tea scratchpad for the graphical workspace regression.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
)

type tick time.Time
type editor struct {
	label, dir, buffer string
	frame, height      int
	pasted             bool
}

func clock() tea.Cmd {
	return tea.Tick(250*time.Millisecond, func(t time.Time) tea.Msg { return tick(t) })
}
func (m editor) Init() tea.Cmd { return clock() }
func (m editor) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch v := msg.(type) {
	case tea.WindowSizeMsg:
		m.height = v.Height
	case tick:
		m.frame++
		return m, clock()
	case tea.KeyMsg:
		switch {
		case v.Paste:
			m.buffer += string(v.Runes)
			m.pasted = true
		case v.Type == tea.KeyCtrlQ:
			return m, tea.Quit
		case v.Type == tea.KeyBackspace:
			r := []rune(m.buffer)
			if len(r) > 0 {
				m.buffer = string(r[:len(r)-1])
			}
		case v.Type == tea.KeyRunes:
			m.buffer += string(v.Runes)
		case v.Type == tea.KeyEnter:
			m.buffer += "\n"
		}
		if m.pasted {
			os.WriteFile(filepath.Join(m.dir, m.label+".paste"), []byte(m.buffer), 0600)
		}
	}
	return m, nil
}
func (m editor) View() string {
	// The left/right pixels of this strip are also visible outside the modal.
	strip := "\x1b[48;2;84;132;172m    \x1b[0m  " + m.label
	footer := fmt.Sprintf("\x1b[48;2;84;132;172m    \x1b[0m  Editing  ·  %03d", m.frame%1000)
	body := strings.Split(m.buffer, "\n")
	if m.buffer == "" {
		body = []string{"Scratchpad", "Type or paste a note…"}
	}
	lines := []string{strip, ""}
	lines = append(lines, body...)
	rows := max(1, m.height-1)
	for len(lines) < rows {
		lines = append(lines, "")
	}
	return strings.Join(append(lines[:min(len(lines), rows)], footer), "\n")
}
func main() {
	dir := os.Getenv("QA_DIR")
	label := os.Args[1]
	if label == "Alpha" {
		if e := os.WriteFile(filepath.Join(dir, "socket"), []byte(os.Getenv("SRV_WORKSPACE_SOCKET")), 0600); e != nil {
			panic(e)
		}
	}
	fmt.Printf("PRIMARY %s\r\n", label)
	_, e := tea.NewProgram(editor{label: label, dir: dir}, tea.WithAltScreen(), tea.WithMouseCellMotion()).Run()
	if e != nil {
		fmt.Fprintln(os.Stderr, e)
		os.Exit(1)
	}
	fmt.Printf("PRIMARY RESTORED %s\r\n", label)
}
