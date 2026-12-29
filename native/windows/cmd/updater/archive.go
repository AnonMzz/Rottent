package main

import (
	"archive/zip"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
)

const maxZip = 256 << 20
const maxExpanded = 1 << 30

var invalid = errors.New("invalid update package")

// Never extract directly from the download directory. It can be on a
// removable drive, and its contents may have changed since download.
func verifiedCopy(src, dst, digest string) error {
	info, err := os.Lstat(src)
	if err != nil || !info.Mode().IsRegular() || info.Size() < 1 || info.Size() > maxZip {
		return invalid
	}
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if err != nil {
		return err
	}
	h := sha256.New()
	n, err := io.Copy(io.MultiWriter(out, h), io.LimitReader(in, maxZip+1))
	closeErr := out.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	if n != info.Size() || hex.EncodeToString(h.Sum(nil)) != digest {
		return invalid
	}
	return nil
}

// These are the only relative links produced by our macOS VideoLAN bundle.
// They are created last so no archive entry can be written through one.
var macLinks = map[string]string{
	"Contents/Resources/VideoLAN/lib/libvlc.dylib":     "libvlc.5.dylib",
	"Contents/Resources/VideoLAN/lib/libvlccore.dylib": "libvlccore.9.dylib",
}

func unpack(archive, dest, prefix string) error {
	z, err := zip.OpenReader(archive)
	if err != nil {
		return err
	}
	defer z.Close()
	if len(z.File) > 10000 {
		return invalid
	}
	if err := os.Mkdir(dest, 0755); err != nil {
		return err
	}
	links := map[string]string{}
	var remaining uint64 = maxExpanded
	for _, f := range z.File {
		name, ok := strings.CutPrefix(f.Name, prefix+"/")
		if !ok {
			return invalid
		}
		if name == "" && f.FileInfo().IsDir() {
			continue
		}
		name = strings.TrimSuffix(name, "/")
		if name == "" || name == "." || name != path.Clean(name) || !filepath.IsLocal(name) ||
			strings.ContainsAny(name, "\\:\x00") || f.UncompressedSize64 > remaining {
			return invalid
		}
		remaining -= f.UncompressedSize64
		if prefix == "Rottent.app" && strings.HasPrefix(path.Base(name), "._") {
			continue
		}
		dst := filepath.Join(dest, filepath.FromSlash(name))
		if f.FileInfo().IsDir() {
			if err := os.MkdirAll(dst, 0755); err != nil {
				return err
			}
			continue
		}
		if err := os.MkdirAll(filepath.Dir(dst), 0755); err != nil {
			return err
		}
		if f.Mode()&os.ModeSymlink != 0 {
			target, ok := macLinks[name]
			if prefix != "Rottent.app" || !ok || f.UncompressedSize64 != uint64(len(target)) {
				return invalid
			}
			r, err := f.Open()
			if err != nil {
				return err
			}
			data, err := io.ReadAll(io.LimitReader(r, 128))
			r.Close()
			if err != nil || string(data) != target {
				return invalid
			}
			links[dst] = target
			continue
		}
		if !f.Mode().IsRegular() {
			return invalid
		}
		if err := extractFile(f, dst); err != nil {
			return err
		}
	}
	for dst, target := range links {
		if err := os.Symlink(target, dst); err != nil {
			return err
		}
	}
	return nil
}

func extractFile(f *zip.File, dst string) error {
	in, err := f.Open()
	if err != nil {
		return err
	}
	defer in.Close()
	mode := os.FileMode(0644)
	if f.Mode()&0111 != 0 {
		mode = 0755
	}
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, mode)
	if err != nil {
		return err
	}
	n, err := io.Copy(out, io.LimitReader(in, int64(f.UncompressedSize64)+1))
	closeErr := out.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	if uint64(n) != f.UncompressedSize64 {
		return invalid
	}
	// VLC's plug-in index includes modification times.
	if !f.Modified.IsZero() {
		return os.Chtimes(dst, f.Modified, f.Modified)
	}
	return nil
}
