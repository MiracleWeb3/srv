package workspace

import (
	"io"
	"sync"
	"testing"
	"time"

	"github.com/charmbracelet/x/vt"
	"srv.local/launcher/internal/ptyio"
	"srv.local/launcher/internal/terminal"
)

type lingeringPane struct {
	closed chan struct{}
	once   sync.Once
}

func (p *lingeringPane) Read([]byte) (int, error)    { <-p.closed; return 0, io.EOF }
func (p *lingeringPane) Write(b []byte) (int, error) { return len(b), nil }
func (p *lingeringPane) Wait() error                 { return nil }
func (p *lingeringPane) PID() int                    { return 1 }
func (p *lingeringPane) Resize(ptyio.Size) error     { return nil }
func (p *lingeringPane) Close() error                { p.once.Do(func() { close(p.closed) }); return nil }

func TestPaneExitDoesNotWaitForInheritedOutput(t *testing.T) {
	process := &lingeringPane{closed: make(chan struct{})}
	defer process.Close()
	p := &pane{file: process}
	events := make(chan any, 1)
	p.watchProcess(func(v any) { events <- v })
	select {
	case event := <-events:
		if out, ok := event.(output); !ok || !out.exit || out.p != p {
			t.Fatalf("wrong event: %+v", event)
		}
	case <-time.After(time.Second):
		t.Fatal("process exited but output was still open")
	}
}

func TestQueriesStayResponsiveWhenPaneInputIsFull(t *testing.T) {
	p := &pane{vt: vt.NewEmulator(40, 12), input: make(chan []byte, 1)}
	p.modes = map[int]bool{}
	p.configureVT(func(any) {})
	p.input <- []byte("fill")
	draining := make(chan struct{})
	go func() {
		defer close(draining)
		p.drainReplies()
	}()
	defer func() {
		if pipe, ok := p.vt.InputPipe().(io.Closer); ok {
			_ = pipe.Close()
		}
		<-draining
		_ = p.vt.Close()
	}()
	done := make(chan struct{})
	go func() {
		p.vt.WriteString("\x1b[?u\x1b[?u\x1b[?uDONE")
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(time.Second):
		t.Fatal("a full input queue blocked VT replies")
	}
}

func TestStoppedPaneHandsFocusToLiveSplit(t *testing.T) {
	process := &lingeringPane{closed: make(chan struct{})}
	p := &pane{id: 1, vt: vt.NewEmulator(20, 5), file: process, halted: make(chan struct{}), spec: terminal.Spec{SessionID: "test"}}
	next := &pane{id: 2}
	m := &engine{tabs: []*tab{{panes: []*pane{p, next}}}}
	m.paneExited(output{p: p, exit: true})
	if m.visible() != next || !p.stopped || len(m.activeTab().panes) != 1 {
		t.Fatal("exit did not collapse the dead split and move focus")
	}
}
