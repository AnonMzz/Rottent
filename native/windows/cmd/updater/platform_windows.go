package main

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"time"

	"golang.org/x/sys/windows"
)

const bundle = "Rottent"
const companion = "RottentUpdater.exe"

func waitForExit(pid int) bool {
	proc, err := windows.OpenProcess(windows.SYNCHRONIZE, false, uint32(pid))
	if err != nil {
		return err == windows.ERROR_INVALID_PARAMETER
	}
	defer windows.CloseHandle(proc)
	state, err := windows.WaitForSingleObject(proc, 60000)
	return err == nil && state == windows.WAIT_OBJECT_0
}
func lockStore(f *os.File) bool {
	return windows.LockFileEx(windows.Handle(f.Fd()), windows.LOCKFILE_EXCLUSIVE_LOCK|windows.LOCKFILE_FAIL_IMMEDIATELY, 0, 0xffffffff, 0xffffffff, &windows.Overlapped{}) == nil
}
func installation(exe string) (string, string, bool) {
	dir := filepath.Dir(exe)
	return dir, dir, strings.EqualFold(filepath.Base(exe), "Rottent.exe")
}
func validBundle(dir string) bool {
	for _, file := range []string{"Rottent.exe", companion, "RottentSession.exe", "VideoLAN/libvlc.dll", "VideoLAN/libvlccore.dll", "VideoLAN/plugins/plugins.dat"} {
		if !regular(filepath.Join(dir, file)) {
			return false
		}
	}
	return true
}
func replace(target, fresh string, check func() bool) string {
	return replacePortable(target, fresh, check, func(a, b string) error {
		// The previous session helper and antivirus may still be releasing handles.
		var err error
		for i := 0; i < 40; i++ {
			if err = os.Rename(a, b); err == nil {
				return nil
			}
			if !errors.Is(err, windows.ERROR_SHARING_VIOLATION) && !os.IsPermission(err) {
				break
			}
			time.Sleep(125 * time.Millisecond)
		}
		return err
	})
}
