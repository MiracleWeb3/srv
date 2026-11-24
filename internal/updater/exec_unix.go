//go:build !windows

package updater

import (
	"os"
	"syscall"
)

func replaceBinary(exePath, tmpPath string) error {
	return os.Rename(tmpPath, exePath)
}

func reexecSelf(exePath string, argv []string) error {
	env := append(os.Environ(), "SRV_UPDATED=1")
	return syscall.Exec(exePath, argv, env)
}
