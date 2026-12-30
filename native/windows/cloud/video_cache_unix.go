//go:build darwin || linux

package cloud

import (
	"os"

	"golang.org/x/sys/unix"
)

func videoTemp(root string) (*os.File, error) {
	f, err := os.CreateTemp(root, ".rottent-video-*")
	if err != nil {
		return nil, err
	}
	// The open descriptor keeps the file alive, even inside the VPN guest.
	if err := os.Remove(f.Name()); err != nil {
		f.Close()
		return nil, err
	}
	return f, nil
}

func videoFree(root string) uint64 {
	var stat unix.Statfs_t
	if unix.Statfs(root, &stat) != nil {
		return 0
	}
	return stat.Bavail * uint64(stat.Bsize)
}
