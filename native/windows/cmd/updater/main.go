// The updater runs from the private settings directory, outside the app.
// It never connects to the network and never requests elevation.
package main

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

type request struct {
	PID                           int
	Exe, Archive, Version, SHA256 string
}
type report struct {
	Version string `json:"version"`
	Status  string `json:"status"`
	Backup  string `json:"backup,omitempty"`
}

const (
	installed = "installed"
	failed    = "failed"
	damaged   = "damaged"
	restored  = "restored"
	recovery  = "recovery"
)

func main() {
	var q request
	if json.NewDecoder(io.LimitReader(os.Stdin, 128<<10)).Decode(&q) != nil || q.PID <= 0 ||
		!filepath.IsAbs(q.Exe) || !filepath.IsAbs(q.Archive) || len(q.SHA256) != 64 || q.Version == "" {
		return
	}
	if _, err := hex.DecodeString(q.SHA256); err != nil {
		return
	}
	self, err := os.Executable()
	if err != nil {
		return
	}
	state := filepath.Dir(self)
	if !waitForExit(q.PID) {
		return
	}
	// Avoid swapping files while another instance is already running.
	lock, err := os.OpenFile(filepath.Join(state, "lock"), os.O_RDWR, 0)
	if err != nil {
		return
	}
	defer lock.Close()
	if !lockStore(lock) {
		return
	}

	result := apply(q)
	// The launcher already wrote an interruption marker. Never truncate it.
	tmp, err := os.CreateTemp(state, ".update-result-*")
	if err != nil {
		return
	}
	defer os.Remove(tmp.Name())
	err = json.NewEncoder(tmp).Encode(result)
	if err == nil {
		err = tmp.Sync()
	}
	if closeErr := tmp.Close(); err == nil && closeErr == nil {
		_ = os.Rename(tmp.Name(), filepath.Join(state, "update-result.json"))
	}
}

func apply(q request) report {
	r := report{Version: q.Version, Status: failed}
	target, parent, ok := installation(q.Exe)
	if !ok || !regular(q.Exe) || !regular(filepath.Join(target, companion)) {
		return r
	}
	// Stage on the installation volume, not next to the downloaded torrent.
	work, err := os.MkdirTemp(parent, ".rottent-update-")
	if err != nil {
		return r
	}
	defer func() {
		if r.Status != recovery {
			_ = os.RemoveAll(work)
		}
	}()
	archive := filepath.Join(work, "release.zip")
	if err = verifiedCopy(q.Archive, archive, q.SHA256); err != nil {
		if errors.Is(err, invalid) {
			r.Status = damaged
		}
		return r
	}
	fresh := filepath.Join(work, bundle)
	if err = unpack(archive, fresh, bundle); err != nil || !validBundle(fresh) {
		return r
	}
	r.Status = replace(target, fresh, func() bool { return healthy(q.Exe, q.Version) })
	if r.Status == recovery {
		r.Backup = work
	}
	return r
}

func regular(file string) bool {
	info, err := os.Lstat(file)
	return err == nil && info.Mode().IsRegular() && info.Size() > 0
}

// This dedicated entry point loads the desktop and media runtimes without
// opening the library, a network session or another updater.
func healthy(exe, version string) bool {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, exe, "--update-check")
	cmd.Dir = filepath.Dir(exe)
	out, err := cmd.Output()
	return err == nil && strings.TrimSpace(string(out)) == "Rottent "+version
}
