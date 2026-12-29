package cloud

import (
	"errors"
	"io"
	"runtime"
	"sync/atomic"
	"syscall"
)

var errDiskFull = errors.New("Disque plein. Libère de l’espace sur le disque de destination, puis réessaie.")

// Keep OS errors local. Win32 uses different codes for running out of
// space on a file handle, on the volume, or within a disk quota.
func IsDiskFull(err error) bool {
	if errors.Is(err, errDiskFull) || errors.Is(err, syscall.ENOSPC) || errors.Is(err, syscall.EDQUOT) {
		return true
	}
	return runtime.GOOS == "windows" && (errors.Is(err, syscall.Errno(39)) ||
		errors.Is(err, syscall.Errno(112)) || errors.Is(err, syscall.Errno(1295)))
}

func diskError(err error) error {
	if IsDiskFull(err) {
		return errDiskFull
	}
	return errDisk
}

// Preserve the local write failure even if an enclosing encryption or
// HTTP stream converts it to a generic short read or transport error.
type diskWriter struct {
	io.Writer
	failure atomic.Pointer[error]
}

func (w *diskWriter) Write(b []byte) (int, error) {
	n, err := w.Writer.Write(b)
	if err != nil {
		cause := diskError(err)
		w.failure.Store(&cause)
	}
	return n, err
}
