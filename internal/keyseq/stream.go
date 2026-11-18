package keyseq

import (
	"bytes"
	"unicode/utf8"
)

// Keep control sequences intact across PTY reads. Outside the two local shortcuts
// the original bytes, including bracketed paste and keyboard events, are forwarded.
type Stream struct {
	tail  []byte
	paste bool
}

func (s *Stream) Feed(data []byte, emit func([]byte, bool)) {
	b := append(s.tail, data...)
	s.tail = nil
	for len(b) > 0 {
		if s.paste {
			end := []byte("\x1b[201~")
			n := bytes.Index(b, end)
			if n < 0 {
				keep := 0
				for i := 1; i < len(end) && i <= len(b); i++ {
					if bytes.HasSuffix(b, end[:i]) {
						keep = i
					}
				}
				if len(b) > keep {
					emit(b[:len(b)-keep], true)
				}
				s.tail = append(s.tail, b[len(b)-keep:]...)
				return
			}
			if n > 0 {
				emit(b[:n], true)
			}
			emit(b[n:n+len(end)], true)
			b = b[n+len(end):]
			s.paste = false
			continue
		}
		n := 1
		if b[0] == 27 {
			if len(b) < 2 {
				break
			}
			n = 2
			switch b[1] {
			case '[', 'O':
				for n < len(b) && (b[n] < 0x40 || b[n] > 0x7e) {
					n++
				}
				if n == len(b) && n < 256 {
					s.tail = append(s.tail, b...)
					return
				}
				if n < len(b) {
					n++
				}
				// Legacy X10 mouse reports use three additional bytes.
				if n == 3 && b[1] == '[' && b[2] == 'M' {
					if len(b) < 6 {
						s.tail = append(s.tail, b...)
						return
					}
					n = 6
				}
			case 'P', ']', '_', '^':
				for n < len(b) && b[n] != 7 && !(n > 1 && b[n] == 92 && b[n-1] == 27) {
					n++
				}
				if n == len(b) && n < 65536 {
					s.tail = append(s.tail, b...)
					return
				}
				if n < len(b) {
					n++
				}
			}
		} else if b[0] >= 128 {
			if !utf8.FullRune(b) {
				break
			}
			_, n = utf8.DecodeRune(b)
		} else if b[0] >= 32 && b[0] < 127 {
			for n < len(b) && b[n] >= 32 && b[n] < 127 {
				n++
			}
		}
		raw := b[:n]
		b = b[n:]
		s.paste = string(raw) == "\x1b[200~"
		emit(raw, s.paste)
	}
	s.tail = append(s.tail, b...)
}

func (s *Stream) FlushEscape(emit func([]byte, bool)) {
	if string(s.tail) == "\x1b" {
		s.tail = nil
		emit([]byte{27}, false)
	}
}

func (s *Stream) Pending() bool { return len(s.tail) > 0 }
func (s *Stream) Escape() bool  { return string(s.tail) == "\x1b" }
