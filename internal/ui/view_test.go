package ui

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"srv.local/launcher/internal/config"
	"srv.local/launcher/internal/launcher"
	"srv.local/launcher/internal/sessionwire"
)

func fixture(t *testing.T) Model {
	t.Helper()
	cfg, e := config.Load("../../config.yaml")
	if e != nil {
		t.Fatal(e)
	}
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	return New(cfg, "")
}

func TestWizard(t *testing.T) {
	m := fixture(t)
	m.w, m.h = 128, 36
	enter := tea.KeyMsg{Type: tea.KeyEnter}
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("1")})
	if m.busy || m.step != serverStep {
		t.Fatal("digit bypassed server choice")
	}
	m.key(enter)
	if m.step != folderStep || m.busy || m.selected().Area != "manual-row" {
		t.Fatal("server launched instead of advancing")
	}
	m.wins = []launcher.Window{{ID: 8, Tab: 2, Host: m.host, Title: "session"}}
	m.move(1)
	if m.selected().Key != "~" {
		t.Fatal("home must follow manual entry")
	}
	m.move(1)
	if m.selected().Area != "scan-row" {
		t.Fatal("scan not selectable")
	}
	m.move(1)
	if m.selected().Area != "live-select" {
		t.Fatal("session not selectable")
	}
	m.move(1)
	m.move(1) // manual entry, then home
	m.key(enter)
	if m.step != agentStep || m.busy {
		t.Fatal("expected agent choice")
	}
	for _, k := range "dsw" {
		m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{k}})
		if m.step != agentStep {
			t.Fatalf("%c moved focus", k)
		}
	}
	for range m.cfg.Presets {
		m.move(1)
		if m.selected().Area != "agent" {
			t.Fatal("option entered the list")
		}
	}
	m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("p")})
	if m.modal == nil || m.modal.kind != "ports" {
		t.Fatal("no port picker")
	}
	m.key(tea.KeyMsg{Type: tea.KeyEsc})
	m.key(tea.KeyMsg{Type: tea.KeyBackspace})
	if m.step != folderStep {
		t.Fatal("back did not restore folders")
	}
	m.key(tea.KeyMsg{Type: tea.KeyLeft})
	if m.step != serverStep {
		t.Fatal("back did not restore fleet")
	}
	if _, ok := m.key(tea.KeyMsg{Type: tea.KeyEsc})().(tea.QuitMsg); !ok {
		t.Fatal("Esc should exit")
	}
}

func TestManualPathPersistence(t *testing.T) {
	m := fixture(t)
	m.path = filepath.Join(t.TempDir(), "config.yaml")
	b, e := os.ReadFile("../../config.yaml")
	if e != nil {
		t.Fatal(e)
	}
	if e = os.WriteFile(m.path, b, 0600); e != nil {
		t.Fatal(e)
	}
	m.step = folderStep
	text := func(s string) { m.key(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(s)}) }
	press := func(k tea.KeyType) {
		cmd := m.key(tea.KeyMsg{Type: k})
		if cmd != nil {
			m.Update(cmd())
		}
	}
	const dir = "~/apps/café's folder"
	text("/")
	text(dir)
	if len(m.items()) != 0 {
		t.Fatal("unexpected substring match")
	}
	press(tea.KeyEnter)
	if m.step != agentStep || m.repo().Dir != dir || !m.plan().Job.CreateDir {
		t.Fatal("manual launch did not retain typed path")
	}
	press(tea.KeyBackspace)
	if m.items()[2].Target.Key != dir {
		t.Fatal("manual path not pinned after Home")
	}
	if _, e = config.Load(m.path); e != nil {
		t.Fatal(e)
	}
	text("i")
	text("CAFÉ")
	if found := m.items(); len(found) != 1 || found[0].Target.Key != dir {
		t.Fatal(found)
	}
	press(tea.KeyEsc)
	press(tea.KeyDelete)
	if m.server().IsPinned(dir) || len(m.items()) != 3 {
		t.Fatal("folder not hidden")
	}
	text("/")
	text(dir)
	press(tea.KeyEnter)
	if len(m.server().Hidden) != 0 || !m.server().IsPinned(dir) {
		t.Fatal("typing the path did not restore it")
	}
}

func TestWizardMouseAndGeometry(t *testing.T) {
	for _, size := range [][2]int{{40, 16}, {60, 18}, {96, 26}, {160, 48}} {
		m := fixture(t)
		m.w, m.h = size[0], size[1]
		for step := serverStep; step <= agentStep; step++ {
			m.step = step
			c := m.scene()
			view := ansi.Strip(m.View())
			if strings.Count(view, "▸") != 1 {
				t.Fatalf("%v step %d cursor count", size, step)
			}
			left, right := (m.w-min(96, m.w))/2, (m.w+min(96, m.w))/2
			top := (m.h - min(20, m.h)) / 2
			for y, line := range c.lines {
				if strings.TrimSpace(ansi.Strip(line)) == "" {
					continue
				}
				if y < top || y >= top+min(20, m.h) || ansi.StringWidth(line) > right || strings.TrimSpace(ansi.Strip(ansi.Cut(line, 0, left))) != "" {
					t.Fatalf("%v out of bounds: %q", size, line)
				}
			}
			areas := map[string]hit{}
			for _, h := range c.hits {
				if h.ref.Area != "list" {
					if got, ok := c.at(h.x, h.y); !ok || got != h.ref {
						t.Fatalf("target %v hidden by %v", h, got)
					}
				}
				areas[h.ref.Area] = h
			}
			required := []string{"persist", "cycle-layout", "tree", "ports", "tunnel"}
			if step == serverStep {
				required = []string{"new-session"}
			}
			for _, a := range required {
				if _, ok := areas[a]; !ok {
					t.Fatalf("%v missing option %s", size, a)
				}
			}
			if step == agentStep {
				h := areas["agent"]
				m.mouse(tea.MouseMsg{X: h.x, Y: h.y, Action: tea.MouseActionPress, Button: tea.MouseButtonLeft})
				if !m.busy || strconv.Itoa(m.agent) != h.ref.Key {
					t.Fatal("single click must launch the clicked agent")
				}
			}
		}
	}
}

func TestProjectGridSelection(t *testing.T) {
	m := fixture(t)
	m.step = folderStep
	m.catalog[m.host] = []config.Project{{Name: "Home", Dir: "~"}, {Name: "First", Dir: "~/a"}, {Name: "Second", Dir: "~/b"}}
	m.w, m.h = 41, 15
	m.action(Ref{"project", m.host, "~/b"})
	m.key(tea.KeyMsg{Type: tea.KeySpace})
	var checkbox *hit
	for _, h := range m.scene().hits {
		if h.ref.Area == "mark-folder" && h.ref.Key == "~/a" {
			checkbox = &h
			break
		}
	}
	if checkbox == nil {
		t.Fatal("missing checkbox in grid-sized overlay")
	}
	m.mouse(tea.MouseMsg{X: checkbox.x, Y: checkbox.y, Button: tea.MouseButtonLeft, Action: tea.MouseActionPress})
	if !strings.Contains(ansi.Strip(m.View()), "[✓] ~/a") {
		t.Fatal("checkbox click failed")
	}
	m.layout = "Current"
	m.tree = true
	m.key(tea.KeyMsg{Type: tea.KeyEnter})
	p := m.launchPlan()
	if m.step != agentStep || p.Placement != "tab" || p.Repo != "~/b" || len(p.Extra) != 1 || p.Extra[0].Repo != "~/a" || p.Job.Dir == p.Extra[0].Job.Dir {
		t.Fatalf("grid lost project order, placement or worktree identity: %+v", p)
	}
	m.back()
	m.toggleFolder("~/b")
	if p := m.launchPlan(); p.Placement != "split" || p.Repo != "~/a" || len(p.Extra) != 0 {
		t.Fatal("single selected folder must follow S")
	}
	m.selectHost(m.cfg.Servers[1].Host)
	if len(m.marked) != 0 {
		t.Fatal("selection leaked across hosts")
	}
}

func TestAnimatedStepNeverConsumesNextKey(t *testing.T) {
	m := fixture(t)
	m.w, m.h = 96, 28
	m.Update(tea.KeyMsg{Type: tea.KeyEnter})
	if m.step != folderStep || m.motion.transition.IsZero() {
		t.Fatal("forward transition did not start")
	}
	start := m.motion.transition
	m.Update(frameMsg{at: start.Add(33 * time.Millisecond)})
	if m.motion.pos <= 0 || m.motion.pos >= 1 {
		t.Fatal("no intermediate spring frame")
	}
	m.Update(tea.KeyMsg{Type: tea.KeyDown})
	if !m.motion.transition.IsZero() || m.selected().Key != "~" {
		t.Fatal("key did not skip the animation and change selection")
	}
	m.Update(tea.KeyMsg{Type: tea.KeyEnter})
	m.Update(tea.KeyMsg{Type: tea.KeyBackspace})
	if m.step != folderStep || m.motion.direction != -1 {
		t.Fatal("quick back lost during forward transition")
	}
	m.Update(frameMsg{at: m.motion.transition.Add(151 * time.Millisecond)})
	if !m.motion.transition.IsZero() {
		t.Fatal("transition exceeded its duration")
	}
}

func TestNewTabWizardUsesTabPlacement(t *testing.T) {
	m := fixture(t)
	m.newTab = true
	m.layout = "Current"
	m.action(Ref{Area: "cycle-layout"})
	if m.layout != "Split 65/35" {
		t.Fatalf("cycle-layout in newTab mode = %q, want Split 65/35", m.layout)
	}
	m.action(Ref{Area: "cycle-layout"})
	if m.layout != "Single" {
		t.Fatalf("cycle-layout must skip Current in newTab mode, got %q", m.layout)
	}

	m.step = serverStep
	sess := Ref{Area: "managed", Host: m.host, Key: "sess-1"}
	m.sessions[m.host] = serverSessions{rows: []sessionwire.Info{{ID: "sess-1", Dir: "~", Agent: "Agy"}}}
	m.serverSelection = sess
	if m.selected() != sess {
		t.Fatalf("selected = %+v, want %+v", m.selected(), sess)
	}
	if cmd := m.advance(); cmd == nil || !m.busy {
		t.Fatalf("expected managed advance to start attach job, got cmd=%v busy=%v", cmd != nil, m.busy)
	}
	// Context menu in newTab mode must offer opening in a new tab without
	// current-tab/split choices.
	m.context(sess, 10, 5)
	if m.modal == nil || len(m.modal.options) != 3 || m.modal.options[0].Target.Area != "attach-tab" || m.modal.options[1].Target.Area != "rename-session" {
		t.Fatalf("unexpected managed context options in newTab mode: %+v", m.modal)
	}
}
