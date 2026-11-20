//go:build !windows

package ptyio

import (
	"os"
	"os/exec"
	"os/signal"
	"sync"
	"syscall"

	"github.com/creack/pty"
)

type PTY struct {
	*os.File
	cmd       *exec.Cmd
	closeOnce sync.Once
}

func Start(cmd *exec.Cmd, size Size) (*PTY, error) {
	f, err := pty.StartWithSize(cmd, winsize(size))
	if err != nil {
		return nil, err
	}
	return &PTY{File: f, cmd: cmd}, nil
}

func winsize(size Size) *pty.Winsize {
	return &pty.Winsize{Cols: uint16(size.Cols), Rows: uint16(size.Rows)}
}

func (p *PTY) Resize(size Size) error { return pty.Setsize(p.File, winsize(size)) }
func (p *PTY) Wait() error            { return p.cmd.Wait() }
func (p *PTY) PID() int               { return p.cmd.Process.Pid }

func (p *PTY) Close() error {
	p.closeOnce.Do(func() {
		p.File.Close()
		p.cmd.Process.Signal(syscall.SIGHUP)
	})
	return nil
}

func Check() error {
	master, slave, err := pty.Open()
	if err == nil {
		defer master.Close()
		slave.Close()
	}
	return err
}

func screenFD() uintptr              { return os.Stdin.Fd() }
func prepareOutput() (func(), error) { return func() {}, nil }
func ExitSignals() []os.Signal       { return []os.Signal{os.Interrupt, syscall.SIGTERM, syscall.SIGHUP} }

func WatchResize() (<-chan Size, func()) {
	signals := make(chan os.Signal, 1)
	signal.Notify(signals, syscall.SIGWINCH)
	changes := make(chan Size)
	done := make(chan struct{})
	go func() {
		for {
			select {
			case <-done:
				return
			case <-signals:
				if size, err := ScreenSize(); err == nil {
					select {
					case changes <- size:
					case <-done:
						return
					}
				}
			}
		}
	}()
	return changes, func() { signal.Stop(signals); close(done) }
}
