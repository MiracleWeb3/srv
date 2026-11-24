//go:build !windows

package ui

import (
	"os"

	"golang.org/x/sys/unix"
)

// terminalCellAspect returns cell height / cell width from TIOCGWINSZ pixel
// dimensions when reported by the terminal, falling back to 2.0.
func terminalCellAspect() float64 {
	for _, f := range []*os.File{os.Stdout, os.Stdin} {
		if f == nil {
			continue
		}
		ws, err := unix.IoctlGetWinsize(int(f.Fd()), unix.TIOCGWINSZ)
		if err == nil && ws.Col > 0 && ws.Row > 0 && ws.Xpixel > 0 && ws.Ypixel > 0 {
			cellW := float64(ws.Xpixel) / float64(ws.Col)
			cellH := float64(ws.Ypixel) / float64(ws.Row)
			if ratio := cellH / cellW; ratio >= 1.2 && ratio <= 6.0 {
				return ratio
			}
		}
	}
	return 2.0
}
