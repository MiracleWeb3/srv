package ptyio

import (
	"os"

	"github.com/charmbracelet/x/term"
)

type Size struct{ Cols, Rows int }

func ScreenSize() (Size, error) {
	cols, rows, err := term.GetSize(screenFD())
	return Size{Cols: cols, Rows: rows}, err
}

// Raw enables VT input and output on the controlling console and returns its restore function.
func Raw() (func(), error) {
	fd := os.Stdin.Fd()
	saved, err := term.MakeRaw(fd)
	if err != nil {
		return nil, err
	}
	restoreOutput, err := prepareOutput()
	if err != nil {
		term.Restore(fd, saved)
		return nil, err
	}
	return func() {
		restoreOutput()
		term.Restore(fd, saved)
	}, nil
}
