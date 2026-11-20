//go:build windows

package ptyio

import (
	"bytes"
	"fmt"
	"io"
	"os"
	"os/exec"
	"testing"
	"time"

	"github.com/charmbracelet/x/ansi"
)

func TestConPTYChild(t *testing.T) {
	if os.Getenv("SRV_TEST_CONPTY_CHILD") != "1" {
		return
	}
	restore, err := Raw()
	if err != nil {
		t.Fatal(err)
	}
	defer restore()
	fmt.Println("SRV-CONPTY-READY")
	input := make([]byte, 2)
	if _, err := io.ReadFull(os.Stdin, input); err != nil || !bytes.Equal(input, []byte{3, 'x'}) {
		t.Fatalf("input %q: %v", input, err)
	}
	size, err := ScreenSize()
	if err != nil {
		t.Fatal(err)
	}
	fmt.Printf("SRV-CONPTY-SIZE=%dx%d\n", size.Cols, size.Rows)
}

func TestConPTYInputAndResize(t *testing.T) {
	cmd := exec.Command(os.Args[0], "-test.run=^TestConPTYChild$")
	cmd.Env = append(os.Environ(), "SRV_TEST_CONPTY_CHILD=1")
	p, err := Start(cmd, Size{Cols: 60, Rows: 20})
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()

	output := make(chan []byte, 8)
	go func() {
		defer close(output)
		buffer := make([]byte, 4096)
		for {
			n, err := p.Read(buffer)
			if n > 0 {
				output <- bytes.Clone(buffer[:n])
			}
			if err != nil {
				return
			}
		}
	}()
	var received []byte
	timeout := time.After(10 * time.Second)
	expect := func(marker string) {
		t.Helper()
		for !bytes.Contains([]byte(ansi.Strip(string(received))), []byte(marker)) {
			select {
			case b, ok := <-output:
				if !ok {
					t.Fatalf("exit before %q: %q", marker, received)
				}
				received = append(received, b...)
			case <-timeout:
				t.Fatalf("timed out before %q: %q", marker, received)
			}
		}
	}
	expect("SRV-CONPTY-READY")
	if err := p.Resize(Size{Cols: 88, Rows: 25}); err != nil {
		t.Fatal(err)
	}
	if _, err := p.Write([]byte{3, 'x'}); err != nil {
		t.Fatal(err)
	}
	expect("SRV-CONPTY-SIZE=88x25")
	for {
		select {
		case _, ok := <-output:
			if !ok {
				if err := p.Wait(); err != nil {
					t.Fatal(err)
				}
				return
			}
		case <-timeout:
			t.Fatal("ConPTY did not close its output after the child exited")
		}
	}
}
