//go:build windows

package updater

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"syscall"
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

// relaunchDesktopDetached launches or restarts srv-desktop.exe in a detached Windows process
// so killing an existing srv-desktop.exe never aborts relaunch even when invoked from inside it.
func relaunchDesktopDetached(binPath string, restartOld bool, pids []int) {
	const (
		detachedProcess = 0x00000008
		createNoWindow  = 0x08000000
	)
	var cmd *exec.Cmd
	if restartOld && len(pids) > 0 {
		var kills []string
		for _, p := range pids {
			if p > 1 {
				kills = append(kills, "taskkill /PID "+strconv.Itoa(p)+" /F >nul 2>&1")
			}
		}
		if len(kills) > 0 {
			safeBin := strings.ReplaceAll(binPath, `"`, "")
			script := fmt.Sprintf(`ping -n 2 127.0.0.1 >nul & %s & ping -n 2 127.0.0.1 >nul & start "" "%s"`,
				strings.Join(kills, " & "), safeBin)
			cmd = exec.Command("cmd.exe", "/d", "/c", script)
		}
	}
	if cmd == nil {
		cmd = exec.Command(binPath)
	}
	cmd.Stdin = nil
	cmd.Stdout = nil
	cmd.Stderr = nil
	cmd.SysProcAttr = &syscall.SysProcAttr{
		CreationFlags: detachedProcess | createNoWindow,
	}
	_ = cmd.Start()
}
