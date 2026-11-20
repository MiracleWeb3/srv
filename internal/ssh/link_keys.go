package ssh

import (
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"
)

func isCompose(b string) bool {
	return b == "\a" || b == "\x1b " || b == "\x1b[32;3u" || b == "\x1b[103;5u" || b == "\x1b[32;3:1u" || b == "\x1b[103;5:1u"
}
func printable(b []byte) bool {
	if !utf8.Valid(b) || len(b) == 0 {
		return false
	}
	for _, r := range string(b) {
		if !unicode.IsPrint(r) {
			return false
		}
	}
	return true
}

type editor struct {
	text   []rune
	cursor int
}

func (e *editor) insert(s string) {
	r := []rune(s)
	old := len(e.text)
	e.text = append(e.text, make([]rune, len(r))...)
	copy(e.text[e.cursor+len(r):], e.text[e.cursor:old])
	copy(e.text[e.cursor:], r)
	e.cursor += len(r)
}
func (e *editor) key(b []byte, pasted bool) (submit, cancel bool) {
	s := string(b)
	if pasted {
		if s != "\x1b[200~" && s != "\x1b[201~" {
			e.insert(strings.Map(func(r rune) rune {
				if r == '\r' {
					return '\n'
				}
				if r == '\n' || r == '\t' || unicode.IsPrint(r) {
					return r
				}
				return -1
			}, s))
		}
		return
	}
	switch s {
	case "\r", "\n", "\x1b[13u":
		return true, false
	case "\x1b", "\x03", "\x1b[27u", "\x1b[99;5u":
		return false, true
	case "\x1b[13;2u", "\x1b[13;2:1u", "\x1b[27;2;13~", "\x1b[13;5u", "\x1b[13;5:1u", "\x1b[27;5;13~", "\x1b\r":
		e.insert("\n")
	case "\x7f", "\x08":
		if e.cursor > 0 {
			e.cursor--
			e.text = append(e.text[:e.cursor], e.text[e.cursor+1:]...)
		}
	case "\x1b[3~":
		if e.cursor < len(e.text) {
			e.text = append(e.text[:e.cursor], e.text[e.cursor+1:]...)
		}
	case "\x1b[D":
		e.cursor = max(0, e.cursor-1)
	case "\x1b[C":
		e.cursor = min(len(e.text), e.cursor+1)
	case "\x01", "\x1b[H", "\x1b[97;5u":
		e.cursor = 0
	case "\x05", "\x1b[F", "\x1b[101;5u":
		e.cursor = len(e.text)
	case "\x15":
		e.text = e.text[e.cursor:]
		e.cursor = 0
	default:
		if printable(b) {
			e.insert(s)
		} else if strings.HasPrefix(s, "\x1b[") && strings.HasSuffix(s, "u") {
			// All-keys mode can encode ordinary Unicode as CSI codepoint u.
			if n, err := strconv.Atoi(s[2 : len(s)-1]); err == nil && unicode.IsPrint(rune(n)) {
				e.insert(string(rune(n)))
			}
		}
	}
	return
}
