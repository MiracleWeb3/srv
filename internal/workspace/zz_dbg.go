package workspace

import (
	"fmt"
	"os"
	"strings"
)

func init() { DEBUG = func(string, ...any) {} }

func init() {
	if p := os.Getenv("SRV_DEBUG"); p != "" {
		fh, _ := os.OpenFile(p, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0600)
		var b strings.Builder
		DEBUG = func(f string, a ...any) { fmt.Fprintf(&b, f+"\n", a...); fh.WriteString(b.String()); b.Reset() }
	}
}
