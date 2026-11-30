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
	return strings.Map(func(r rune) rune {
		if unicode.IsControl(r) && r != '\n' && r != '\t' {
			return -1
		}
		return r
	}, ansi.Strip(s))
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
