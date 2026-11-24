package ui

import (
	"fmt"
	"math"
	"strings"
	"time"
	"unicode"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/harmonica"
	"srv.local/launcher/internal/ui/theme"
)

const (
	frameTime           = time.Second / 60
	ambientTickInterval = 125 * time.Millisecond
)

type frameMsg struct {
	at         time.Time
	generation uint64
}

type ambientTickMsg struct{ at time.Time }

func nextFrame(generation uint64) tea.Cmd {
	delay := time.Until(time.Now().Truncate(frameTime).Add(frameTime))
	return tea.Tick(delay, func(t time.Time) tea.Msg { return frameMsg{t, generation} })
}

func nextAmbientTick() tea.Cmd {
	if AnimDisabled() {
		return nil
	}
	return tea.Tick(ambientTickInterval, func(t time.Time) tea.Msg { return ambientTickMsg{at: t} })
}

var stepSpring = harmonica.NewSpring(harmonica.FPS(60), 8.0, 0.75)

type motion struct {
	generation                            uint64
	paused, pending                       bool
	now, start, transition, cursor, flash time.Time
	pos, vel                              float64
	direction                             int
	ambient                               int
	oldRow                                Ref
	button                                string
}

func (a *motion) stepAmbient(t time.Time) {
	if AnimDisabled() {
		return
	}
	a.ambient++
	if a.start.IsZero() && !t.IsZero() {
		a.start = t
	}
}

func (a *motion) schedule() tea.Cmd {
	if AnimDisabled() || a.paused || a.pending || (a.transition.IsZero() && a.cursor.IsZero() && a.flash.IsZero()) {
		return nil
	}
	a.pending = true
	return nextFrame(a.generation)
}

func (a *motion) frame(t time.Time) {
	if a.start.IsZero() {
		a.start = t
	}
	a.now = t
	if !a.cursor.IsZero() && t.Sub(a.cursor) >= 125*time.Millisecond {
		a.cursor = time.Time{}
	}
	if !a.flash.IsZero() && t.Sub(a.flash) >= 200*time.Millisecond {
		a.flash = time.Time{}
	}
	if !a.transition.IsZero() && t.Sub(a.transition) >= 150*time.Millisecond {
		a.skip()
	}
	if a.transition.IsZero() {
		if a.cursor.IsZero() && a.flash.IsZero() {
			a.now = time.Time{}
		}
		return
	}
	age := t.Sub(a.transition)
	// Sample a spring on a compressed timeline so it settles in a nine-frame gesture.
	a.pos, a.vel = 0, 0
	for n := 0; n < int(age/frameTime)*4; n++ {
		a.pos, a.vel = stepSpring.Update(a.pos, a.vel, 1)
	}
}
func (a *motion) skip() { a.transition = time.Time{}; a.pos = 1; a.vel = 0 }
func (a motion) wave(phase float64) string {
	colors := [...]uint32{0x89b4fa, 0xcba6f7, 0xf5c2e7, 0x89dceb}
	f := math.Mod(a.now.Sub(a.start).Seconds()*0.65+phase, 4)
	if f < 0 {
		f += 4
	}
	i := int(f)
	return blend(colors[i], colors[(i+1)%4], f-float64(i))
}
func blend(a, b uint32, t float64) string {
	mix := func(n uint) int {
		x, y := float64((a>>n)&255), float64((b>>n)&255)
		return int(math.Round(x + (y-x)*t))
	}
	return fmt.Sprintf("#%02x%02x%02x", mix(16), mix(8), mix(0))
}
func (a motion) header(p theme.Palette) string {
	if AnimDisabled() || a.now.IsZero() || p.Accent == "" {
		return theme.Bold("SRV", p.Accent)
	}
	var s strings.Builder
	for i, r := range "╴ SRV ╶" {
		s.WriteString(theme.Bold(string(r), a.wave(float64(i)*0.25)))
	}
	return s.String()
}
func (a motion) morph(s string, row int) string {
	if AnimDisabled() || a.transition.IsZero() {
		return s
	}
	t := math.Max(0, float64(a.now.Sub(a.transition))/float64(120*time.Millisecond))
	if t >= 1 {
		return s
	}
	glyphs := []rune("░▒▓█")
	runes := []rune(s)
	for i, r := range runes {
		if unicode.IsLetter(r) && float64((i*19+row*11)%31)/31 >= t {
			runes[i] = glyphs[(i+row+int(t*9))%4]
		}
	}
	return string(runes)
}
