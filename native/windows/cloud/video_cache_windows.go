package cloud

import (
	"crypto/rand"
	"os"
	"path/filepath"

	"golang.org/x/sys/windows"
)

func videoTemp(root string) (*os.File, error) {
	name := filepath.Join(root, ".rottent-video-"+rand.Text())
	return os.OpenFile(name, os.O_CREATE|os.O_EXCL|os.O_RDWR|windows.O_FILE_FLAG_DELETE_ON_CLOSE, 0600)
}

func videoFree(root string) uint64 {
	path, err := windows.UTF16PtrFromString(root)
	var available uint64
	if err != nil || windows.GetDiskFreeSpaceEx(path, &available, nil, nil) != nil {
		return 0
	}
	return available
}
