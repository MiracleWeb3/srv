//go:build !linux && !windows

package web

import "os/exec"

func prepareSessionGroup(*exec.Cmd) (func(), func(), error) { return func() {}, func() {}, nil }
