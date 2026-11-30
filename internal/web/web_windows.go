//go:build windows

package web

import (
	"context"
	"errors"
)

var errLocalServer = errors.New("run srv web server on Unix; desktop srv supports remote web sessions")

func Run([]string) error               { return errLocalServer }
func Deploy([]string) error            { return errLocalServer }
func DeployNode([]string) error        { return errLocalServer }
func CheckLocal(context.Context) error { return errLocalServer }

func Session([]string) error {
	return errors.New("srv session runs on a Unix server; desktop connects over SSH")
}
