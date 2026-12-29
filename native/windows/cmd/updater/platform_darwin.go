package main

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"golang.org/x/sys/unix"
)

const bundle = "Rottent.app"
const companion = "Contents/Resources/Session/RottentUpdater"

func waitForExit(pid int) bool {
	for i := 0; i < 600; i++ {
		if unix.Kill(pid, 0) == unix.ESRCH {
			return true
		}
		time.Sleep(100 * time.Millisecond)
	}
	return false
}
func lockStore(f *os.File) bool { return unix.Flock(int(f.Fd()), unix.LOCK_EX|unix.LOCK_NB) == nil }
func installation(exe string) (string, string, bool) {
	target, ok := strings.CutSuffix(exe, "/Contents/MacOS/Rottent")
	return target, filepath.Dir(target), ok && strings.HasSuffix(target, ".app")
}
func validBundle(dir string) bool {
	for _, file := range []string{"Contents/MacOS/Rottent", companion, "Contents/Resources/Session/RottentSession", "Contents/Resources/Session/RottentDirect", "Contents/Resources/Session/Image", "Contents/Resources/Session/guest.gz", "Contents/Resources/VideoLAN/plugins/plugins.dat"} {
		if !regular(filepath.Join(dir, file)) {
			return false
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	return exec.CommandContext(ctx, "/usr/bin/codesign", "--verify", "--deep", "--strict", dir).Run() == nil
}

func replace(target, fresh string, check func() bool) string {
	// One filesystem operation exchanges the complete bundles. Until the
	// probe succeeds, fresh is the intact old application.
	if unix.RenamexNp(target, fresh, unix.RENAME_SWAP) != nil {
		return failed
	}
	if check() {
		return installed
	}
	if unix.RenamexNp(target, fresh, unix.RENAME_SWAP) != nil {
		return recovery
	}
	return restored
}
