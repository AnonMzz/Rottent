package cloud

import (
	"bytes"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
)

type entry struct {
	key, local, name string
	offset, size     int64
}

// The host allocates a unique per-job directory, never a path from S3.
// os.Root confines all writes to that directory, including across symlinks.
func (q Task) localRoot(base string, files []entry) (*os.Root, error) {
	if q.Mirror == "" {
		return nil, nil
	}
	if !filepath.IsLocal(q.Mirror) || strings.ContainsAny(q.Mirror, "/\\:") || strings.HasPrefix(q.Mirror, ".") {
		return nil, errDisk
	}
	dir := filepath.Join(base, q.Mirror)
	st, e := os.Lstat(dir)
	if e != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return nil, errDisk
	}
	root, e := os.OpenRoot(dir)
	if e != nil {
		return nil, errDisk
	}
	for i, f := range files {
		if !filepath.IsLocal(f.local) || strings.EqualFold(f.local, q.partialName()) {
			root.Close()
			return nil, errPath
		}
		if i < q.Completed {
			st, e := root.Lstat(f.local)
			if e != nil || !st.Mode().IsRegular() || st.Size() != f.size {
				root.Close()
				return nil, errDisk
			}
		}
	}
	return root, nil
}

func (q Task) partialName() string { return ".rottent-" + q.ID + ".partial" }

// A crash can land between the local rename and the host checkpoint. In
// that case compare the existing file to the verified stream without ever
// overwriting it or allocating a second copy.
type compareFile struct {
	f   *os.File
	buf [64 << 10]byte
}

func (c *compareFile) Write(p []byte) (int, error) {
	n := len(p)
	for len(p) > 0 {
		b := c.buf[:min(len(c.buf), len(p))]
		if _, err := io.ReadFull(c.f, b); err != nil || !bytes.Equal(b, p[:len(b)]) {
			return 0, errDisk
		}
		p = p[len(b):]
	}
	return n, nil
}

func (q Task) mirrorFile(root *os.Root, f entry, src io.Reader, upload func(io.Reader) error) error {
	if root == nil {
		return upload(src)
	}
	if err := root.MkdirAll(filepath.Dir(f.local), 0700); err != nil {
		return diskError(err)
	}
	if st, err := root.Lstat(f.local); err == nil {
		if !st.Mode().IsRegular() || st.Size() != f.size {
			return errDisk
		}
		existing, e := root.Open(f.local)
		if e != nil {
			return errDisk
		}
		defer existing.Close()
		return upload(io.TeeReader(src, &compareFile{f: existing}))
	} else if !errors.Is(err, os.ErrNotExist) {
		return errDisk
	}
	tmp := q.partialName()
	// A hard tunnel shutdown may have left this job's own partial file.
	_ = root.Remove(tmp)
	out, e := root.OpenFile(tmp, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if e != nil {
		return diskError(e)
	}
	defer root.Remove(tmp)
	local := &diskWriter{Writer: out}
	err := upload(io.TeeReader(src, local))
	closeErr := out.Close()
	if failure := local.failure.Load(); failure != nil {
		return *failure
	}
	if closeErr != nil {
		return diskError(closeErr)
	}
	if err != nil {
		return err
	}
	if err := root.Rename(tmp, f.local); err != nil {
		return diskError(err)
	}
	return nil
}
