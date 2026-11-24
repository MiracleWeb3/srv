//go:build windows

package web

import (
	"context"
	"errors"
)

var errLocalServer = errors.New("запускайте сервер srv web на Unix; настольный srv поддерживает удалённые веб-сессии")

func Run([]string) error               { return errLocalServer }
func Deploy([]string) error            { return errLocalServer }
func DeployNode([]string) error        { return errLocalServer }
func CheckLocal(context.Context) error { return errLocalServer }

func Session([]string) error {
	return errors.New("srv session запускается на Unix-сервере; десктоп подключается по SSH")
}
