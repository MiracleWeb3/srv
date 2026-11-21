package workspace

import (
	"strings"
	"testing"

	"github.com/charmbracelet/x/vt"
)

func TestWizardVisible(t *testing.T) {
	m := &engine{width: 100, height: 28, showWizard: true}
	w := &pane{id: 9, vt: vt.NewEmulator(80, 20), modes: map[int]bool{}, stopped: true, file: nil}
	m.wizard = w
	m.layout()
	w.vt.WriteString("HELLOMARK")
	view := m.View()
	if !strings.Contains(view, "HELLOMARK") {
		for i, l := range strings.Split(view, "\n") {
			t.Logf("%02d %q", i, l)
		}
		t.Fatalf("wizard not painted, area=%+v", w.area)
	}
}

func TestWizardToggleLive(t *testing.T) {
	m := &engine{width: 100, height: 28, dirty: true, events: make(chan any, 8)}
	m.layout()
	w := &pane{id: 9, vt: vt.NewEmulator(80, 20), modes: map[int]bool{}, stopped: true, area: rect{0, 1, 100, 27}}
	m.wizard = w
	m.showWizard = true
	m.wizard.resize(m.wizardArea())
	w.vt.WriteString("HELLOMARK")
	t.Logf("area=%+v", w.area)
	if !strings.Contains(m.View(), "HELLOMARK") {
		t.Fatal("not painted")
	}
}
