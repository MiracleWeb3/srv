//go:build windows

package ptyio

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

type PTY struct {
	input, output *os.File
	mu            sync.Mutex
	closeOnce     sync.Once
	console       windows.Handle
	pid           int
	done          chan struct{}
	waitErr       error
}

func consoleSize(size Size) windows.Coord {
	return windows.Coord{X: int16(max(1, min(size.Cols, 32767))), Y: int16(max(1, min(size.Rows, 32767)))}
}

func newConsole(size Size) (*PTY, error) {
	if err := windows.NewLazySystemDLL("kernel32.dll").NewProc("CreatePseudoConsole").Find(); err != nil {
		return nil, fmt.Errorf("ConPTY требует Windows 10 1809 или новее: %w", err)
	}
	consoleInput, hostInput, err := os.Pipe()
	if err != nil {
		return nil, err
	}
	defer consoleInput.Close()
	hostOutput, consoleOutput, err := os.Pipe()
	if err != nil {
		hostInput.Close()
		return nil, err
	}
	defer consoleOutput.Close()
	var console windows.Handle
	err = windows.CreatePseudoConsole(consoleSize(size), windows.Handle(consoleInput.Fd()), windows.Handle(consoleOutput.Fd()), 0, &console)
	if err != nil {
		hostInput.Close()
		hostOutput.Close()
		return nil, fmt.Errorf("CreatePseudoConsole: %w", err)
	}
	return &PTY{input: hostInput, output: hostOutput, console: console, done: make(chan struct{})}, nil
}

func Check() error {
	p, err := newConsole(Size{Cols: 80, Rows: 24})
	if err == nil {
		p.output.Close()
		p.closeConsole()
	}
	return err
}

func Start(cmd *exec.Cmd, size Size) (*PTY, error) {
	if cmd.Err != nil {
		return nil, cmd.Err
	}
	p, err := newConsole(size)
	if err != nil {
		return nil, err
	}
	info, err := launchConsole(cmd, p.console)
	if err != nil {
		p.output.Close()
		p.closeConsole()
		return nil, err
	}
	windows.CloseHandle(info.Thread)
	p.pid = int(info.ProcessId)
	go p.waitProcess(info.Process)
	return p, nil
}

func launchConsole(cmd *exec.Cmd, console windows.Handle) (windows.ProcessInformation, error) {
	var info windows.ProcessInformation
	path, err := filepath.Abs(cmd.Path)
	if err != nil {
		return info, err
	}
	exe, err := windows.UTF16PtrFromString(path)
	if err != nil {
		return info, err
	}
	args := windows.ComposeCommandLine(cmd.Args)
	if cmd.SysProcAttr != nil && cmd.SysProcAttr.CmdLine != "" {
		args = cmd.SysProcAttr.CmdLine
	}
	line, err := windows.UTF16FromString(args)
	if err != nil {
		return info, err
	}
	var dir *uint16
	if cmd.Dir != "" {
		dir, err = windows.UTF16PtrFromString(cmd.Dir)
		if err != nil {
			return info, err
		}
	}
	var env []uint16
	for _, value := range cmd.Environ() {
		item, err := windows.UTF16FromString(value)
		if err != nil {
			return info, err
		}
		env = append(env, item...)
	}
	if len(env) == 0 {
		env = append(env, 0)
	}
	env = append(env, 0)

	attributes, err := windows.NewProcThreadAttributeList(1)
	if err != nil {
		return info, err
	}
	defer attributes.Delete()
	// The pseudoconsole attribute takes the opaque value itself as lpValue.
	value := *(*unsafe.Pointer)(unsafe.Pointer(&console))
	if err := attributes.Update(windows.PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, value, unsafe.Sizeof(console)); err != nil {
		return info, err
	}
	var startup windows.StartupInfoEx
	startup.Cb = uint32(unsafe.Sizeof(startup))
	startup.ProcThreadAttributeList = attributes.List()
	err = windows.CreateProcess(exe, &line[0], nil, nil, false,
		windows.EXTENDED_STARTUPINFO_PRESENT|windows.CREATE_UNICODE_ENVIRONMENT,
		&env[0], dir, &startup.StartupInfo, &info)
	if err != nil {
		return info, fmt.Errorf("ConPTY: запуск %s: %w", filepath.Base(path), err)
	}
	return info, nil
}

func (p *PTY) waitProcess(process windows.Handle) {
	_, err := windows.WaitForSingleObject(process, windows.INFINITE)
	if err == nil {
		var code uint32
		err = windows.GetExitCodeProcess(process, &code)
		if err == nil && code != 0 {
			err = fmt.Errorf("процесс завершился с кодом %d", code)
		}
	}
	windows.CloseHandle(process)
	p.waitErr = err
	close(p.done)
	// Before handing EOF to the caller, let ConPTY flush its final screen updates.
	p.closeConsole()
}

func (p *PTY) closeConsole() {
	p.mu.Lock()
	console := p.console
	p.console = 0
	p.mu.Unlock()
	if console != 0 {
		windows.ClosePseudoConsole(console)
		p.input.Close()
	}
}

func (p *PTY) Close() error {
	// Panel teardown must not block the event loop while ConPTY flushes output.
	p.closeOnce.Do(func() {
		go p.closeConsole()
		go p.output.Close()
	})
	return nil
}

func (p *PTY) Read(b []byte) (int, error)  { return p.output.Read(b) }
func (p *PTY) Write(b []byte) (int, error) { return p.input.Write(b) }
func (p *PTY) Wait() error                 { <-p.done; return p.waitErr }
func (p *PTY) PID() int                    { return p.pid }

func (p *PTY) Resize(size Size) error {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.console == 0 {
		return os.ErrClosed
	}
	return windows.ResizePseudoConsole(p.console, consoleSize(size))
}

func screenFD() uintptr { return os.Stdout.Fd() }

func prepareOutput() (func(), error) {
	handle := windows.Handle(os.Stdout.Fd())
	var saved uint32
	if err := windows.GetConsoleMode(handle, &saved); err != nil {
		return nil, err
	}
	// Delay wrap at the last cell until the next printable character, so a
	// frame that fills the bottom row cannot scroll the header off screen.
	mode := saved | windows.ENABLE_PROCESSED_OUTPUT | windows.ENABLE_VIRTUAL_TERMINAL_PROCESSING | windows.DISABLE_NEWLINE_AUTO_RETURN
	if err := windows.SetConsoleMode(handle, mode); err != nil {
		return nil, err
	}
	return func() { windows.SetConsoleMode(handle, saved) }, nil
}

func ExitSignals() []os.Signal { return []os.Signal{os.Interrupt, syscall.SIGTERM} }

func WatchResize() (<-chan Size, func()) {
	changes := make(chan Size)
	done := make(chan struct{})
	go func() {
		tick := time.NewTicker(100 * time.Millisecond)
		defer tick.Stop()
		var last Size
		for {
			select {
			case <-done:
				return
			case <-tick.C:
				next, err := ScreenSize()
				if err == nil && next != last && next.Cols > 0 && next.Rows > 0 {
					last = next
					select {
					case changes <- next:
					case <-done:
						return
					}
				}
			}
		}
	}()
	return changes, func() { close(done) }
}
