package workspace

import (
	"strings"
	"testing"

	"github.com/charmbracelet/x/vt"
)

func lagPane(ring int) *pane {
	p := &pane{id: 1, area: rect{0, 0, 120, 40}, vt: vt.NewEmulator(120, 40), modes: map[int]bool{}}
	p.vt.SetScrollbackSize(ring)
	return p
}

// with the 2x ring flip that writeOutput does per chunk
func BenchmarkChunkWithFlip(b *testing.B) {
	p := lagPane(scrollbackLines)
	chunk := []byte(strings.Repeat("agent output text line\r\n", 8192/24))
	b.SetBytes(int64(len(chunk)))
	for i := 0; i < b.N; i++ {
		p.writeOutput(chunk, false)
	}
}

// without the flip
func BenchmarkChunkNoFlip(b *testing.B) {
	p := lagPane(scrollbackLines)
	chunk := []byte(strings.Repeat("agent output text line\r\n", 8192/24))
	b.SetBytes(int64(len(chunk)))
	for i := 0; i < b.N; i++ {
		p.vt.Write(chunk)
	}
}
