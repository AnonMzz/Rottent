package main

import (
	"os"
	"path/filepath"
)

// A portable Windows installation can share a directory with personal
// files. Only exchange the components owned by Rottent, main EXE last.
func replacePortable(target, fresh string, check func() bool, move func(string, string) error) string {
	backup := filepath.Join(filepath.Dir(fresh), "previous")
	if os.Mkdir(backup, 0700) != nil {
		return failed
	}
	type operation struct{ from, to string }
	var undo []operation
	rollback := func() string {
		state := restored
		for i := len(undo) - 1; i >= 0; i-- {
			op := undo[i]
			if move(op.from, op.to) != nil {
				state = recovery
			}
		}
		return state
	}
	for _, name := range []string{"VideoLAN", "RottentSession.exe", "RottentUpdater.exe", "Rottent.exe"} {
		old := filepath.Join(target, name)
		src := filepath.Join(fresh, name)
		saved := filepath.Join(backup, name)
		info, err := os.Lstat(old)
		if err != nil || (name == "VideoLAN" && !info.IsDir()) || (name != "VideoLAN" && !info.Mode().IsRegular()) {
			return rollback()
		}
		if move(old, saved) != nil {
			return rollback()
		}
		undo = append(undo, operation{saved, old})
		if move(src, old) != nil {
			return rollback()
		}
		undo = append(undo, operation{old, src})
	}
	if !check() {
		return rollback()
	}
	return installed
}
