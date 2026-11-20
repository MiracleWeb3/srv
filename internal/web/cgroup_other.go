//go:build !linux && !windows

package web

import "os/exec"

func prepareSessionGroup(*exec.Cmd) (func(), error) { return func() {}, nil }
