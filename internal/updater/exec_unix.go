//go:build !windows

package updater

import "os"

func replaceBinary(exePath, tmpPath string) error {
	return os.Rename(tmpPath, exePath)
}
