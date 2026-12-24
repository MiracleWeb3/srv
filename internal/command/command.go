package command

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"github.com/charmbracelet/x/ansi"
	"io"
	"os/exec"
	"regexp"
	"strings"
	"time"
	"unicode"
	"unsafe"
)

var plain = regexp.MustCompile(`^[a-zA-Z0-9_@%+=:,./-]+$`)

func Quote(s string) string { return "'" + strings.ReplaceAll(s, "'", "'\"'\"'") + "'" }
func Line(args ...string) string {
	out := make([]string, len(args))
	for i, v := range args {
		if plain.MatchString(v) {
			out[i] = v
		} else {
			out[i] = Quote(v)
		}
	}
	return strings.Join(out, " ")
}
func Clean(s string) string {
	n := len(s)
	if n == 0 {
		return s
	}
	ptr := unsafe.StringData(s)
	i := 0
	for i+32 <= n {
		w0 := *(*uint64)(unsafe.Add(unsafe.Pointer(ptr), i))
		w1 := *(*uint64)(unsafe.Add(unsafe.Pointer(ptr), i+8))
		w2 := *(*uint64)(unsafe.Add(unsafe.Pointer(ptr), i+16))
		w3 := *(*uint64)(unsafe.Add(unsafe.Pointer(ptr), i+24))
		m0 := w0 | (w0 - 0x2020202020202020) | ((w0 & 0x7f7f7f7f7f7f7f7f) + 0x0101010101010101)
		m1 := w1 | (w1 - 0x2020202020202020) | ((w1 & 0x7f7f7f7f7f7f7f7f) + 0x0101010101010101)
		m2 := w2 | (w2 - 0x2020202020202020) | ((w2 & 0x7f7f7f7f7f7f7f7f) + 0x0101010101010101)
		m3 := w3 | (w3 - 0x2020202020202020) | ((w3 & 0x7f7f7f7f7f7f7f7f) + 0x0101010101010101)
		if ((m0 | m1 | m2 | m3) & 0x8080808080808080) != 0 {
			for k := 0; k < 32; k++ {
				b := s[i+k]
				if b >= 0x80 || b == 0x7f || (b < 0x20 && b != '\n' && b != '\t') {
					return cleanSlow(s)
				}
			}
		}
		i += 32
	}
	for ; i < n; i++ {
		b := s[i]
		if b >= 0x80 || b == 0x7f || (b < 0x20 && b != '\n' && b != '\t') {
			return cleanSlow(s)
		}
	}
	return s
}

func isCleanASCIITail(s string, start int) bool {
	for i := start; i < len(s); i++ {
		b := s[i]
		if b >= 0x80 || b == 0x7f || (b < 0x20 && b != '\n' && b != '\t') {
			return false
		}
	}
	return true
}

func cleanSlow(s string) string {
	stripped := ansi.Strip(s)
	if isCleanASCIITail(stripped, 0) {
		return stripped
	}
	return strings.Map(func(r rune) rune {
		if unicode.IsControl(r) && r != '\n' && r != '\t' {
			return -1
		}
		return r
	}, stripped)
}

type Sink struct {
	buf       bytes.Buffer
	Limit     int
	Truncated bool
}

func (s *Sink) Write(p []byte) (int, error) {
	n := min(len(p), s.Limit-s.buf.Len())
	s.buf.Write(p[:n])
	if n < len(p) {
		s.Truncated = true
	}
	return len(p), nil
}
func (s *Sink) String() string { return s.buf.String() }
func (s *Sink) Bytes() []byte  { return s.buf.Bytes() }
func Run(timeout time.Duration, input io.Reader, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	c := exec.CommandContext(ctx, args[0], args[1:]...)
	c.Stdin = input
	c.WaitDelay = time.Second
	out := &Sink{Limit: 2 << 20}
	diag := &Sink{Limit: 8192}
	c.Stdout = out
	c.Stderr = diag
	err := c.Run()
	if ctx.Err() != nil {
		return out.String(), fmt.Errorf("%s: %w", args[0], ctx.Err())
	}
	if err != nil {
		if s := strings.TrimSpace(Clean(diag.String())); s != "" {
			return out.String(), errors.New(s)
		}
		return out.String(), err
	}
	if out.Truncated {
		return out.String(), errors.New("output limit of 2 MiB exceeded")
	}
	return out.String(), nil
}
