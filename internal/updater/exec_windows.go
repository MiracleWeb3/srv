//go:build windows

package updater

import (
	"errors"
	"fmt"
	"os"
)

func replaceBinary(exePath, tmpPath string) error {
	if _, err := os.Stat(exePath); errors.Is(err, os.ErrNotExist) {
		return os.Rename(tmpPath, exePath)
	}
	oldPath := exePath + ".old"
	if err := os.Remove(oldPath); err != nil && !errors.Is(err, os.ErrNotExist) {
		// Previous .old may still be locked by a running process; pick a fresh backup path.
		oldPath = fmt.Sprintf("%s.old.%d", exePath, os.Getpid())
		_ = os.Remove(oldPath)
	}
	if err := os.Rename(exePath, oldPath); err != nil {
		return err
	}
	if err := os.Rename(tmpPath, exePath); err != nil {
		_ = os.Rename(oldPath, exePath)
		return err
	}
	return nil
}

func relaunchDesktopDetached(string, bool, []int) {}
