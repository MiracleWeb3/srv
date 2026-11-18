package ssh

import "bytes"

// The SSH kitten saves Kitty's private modes and keyboard stack on entry and
// restores them on exit. On a transport failure the agent is still running.
// Defer that final restoration until the entire logical dtach session exits.
// Identical bytes followed by more application data pass through unchanged.
var kittenRestore = []byte("\x1b[?r\x1b[<u\x1b[?19997l")
var colorPop = []byte("\x1b[#Q")

type kittenTrailer struct{ tail []byte }

func (t *kittenTrailer) feed(b []byte, emit func([]byte)) {
	b = append(t.tail, b...)
	t.tail = nil
	keep := 0
	for _, end := range [][]byte{kittenRestore, append(bytes.Clone(kittenRestore), colorPop...)} {
		for n := min(len(end), len(b)); n > keep; n-- {
			if bytes.Equal(b[len(b)-n:], end[:n]) {
				keep = n
				break
			}
		}
	}
	if keep < len(b) {
		emit(b[:len(b)-keep])
	}
	t.tail = bytes.Clone(b[len(b)-keep:])
}
