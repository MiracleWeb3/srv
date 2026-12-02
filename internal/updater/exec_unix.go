//go:build !windows

package updater

import (
	"fmt"
	"os"
	"os/exec"
	"runtime"
	"strconv"
	"strings"
	"syscall"
)

func replaceBinary(exePath, tmpPath string) error {
	return os.Rename(tmpPath, exePath)
}

// relaunchDesktopDetached launches or restarts srv-desktop in a detached session (setsid)
// so killing an existing srv-desktop never aborts relaunch even when invoked inside its terminal.
func relaunchDesktopDetached(binPath string, restartOld bool, pids []int) {
	if runtime.GOOS != "darwin" && os.Getenv("DISPLAY") == "" && os.Getenv("WAYLAND_DISPLAY") == "" {
		return
	}
	var cmd *exec.Cmd
	if restartOld && len(pids) > 0 {
		pidStrs := make([]string, 0, len(pids))
		for _, p := range pids {
			if p > 1 {
				pidStrs = append(pidStrs, strconv.Itoa(p))
			}
		}
		if len(pidStrs) > 0 {
			script := fmt.Sprintf(
				`trap '' HUP; sleep 0.25; for _p in %s; do kill "$_p" 2>/dev/null || true; done; _w=0; while [ "$_w" -lt 25 ]; do _s=0; for _p in %s; do kill -0 "$_p" 2>/dev/null && _s=1; done; [ "$_s" = 0 ] && break; sleep 0.1; _w=$((_w + 1)); done; exec "$1" </dev/null >/dev/null 2>&1`,
				strings.Join(pidStrs, " "),
				strings.Join(pidStrs, " "),
			)
			cmd = exec.Command("/bin/sh", "-c", script, "_", binPath)
		}
	}
	if cmd == nil {
		cmd = exec.Command(binPath)
	}
	cmd.Stdin = nil
	cmd.Stdout = nil
	cmd.Stderr = nil
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	_ = cmd.Start()
}
