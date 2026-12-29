package main

import (
	"archive/zip"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

func TestRejectUnsafeZip(t *testing.T) {
	for _, name := range []string{"Rottent/../outside", "Rottent/./file", "Rottent//abs", "Rottent/file:extra", "Rottent/sub\\file", "Rottent/link", "Unexpected/a"} {
		dir := t.TempDir()
		f, err := os.Create(filepath.Join(dir, "bad.zip"))
		if err != nil {
			t.Fatal(err)
		}
		z := zip.NewWriter(f)
		h := &zip.FileHeader{Name: name}
		if name == "Rottent/link" {
			h.SetMode(os.ModeSymlink | 0777)
		}
		w, err := z.CreateHeader(h)
		if err != nil {
			t.Fatal(err)
		}
		if _, err = w.Write([]byte("../outside")); err != nil {
			t.Fatal(err)
		}
		if err = z.Close(); err != nil {
			t.Fatal(err)
		}
		if err = f.Close(); err != nil {
			t.Fatal(err)
		}
		if unpack(f.Name(), filepath.Join(dir, "pkg"), "Rottent") == nil {
			t.Fatalf("accepted %q", name)
		}
		if _, err = os.Stat(filepath.Join(dir, "outside")); !os.IsNotExist(err) {
			t.Fatal(err)
		}
	}
}

func TestPortableRollback(t *testing.T) {
	// Exercise every possible partial replacement, then a failed start and a success.
	for step := 1; step <= 10; step++ {
		t.Run(fmt.Sprint(step), func(t *testing.T) {
			tmp := t.TempDir()
			old, fresh := filepath.Join(tmp, "app"), filepath.Join(tmp, "new")
			names := []string{"VideoLAN/plugins.dat", "Rottent.exe", "RottentUpdater.exe", "RottentSession.exe"}
			for _, dir := range []string{old, fresh} {
				if err := os.MkdirAll(filepath.Join(dir, "VideoLAN"), 0700); err != nil {
					t.Fatal(err)
				}
				for _, name := range names {
					if err := os.WriteFile(filepath.Join(dir, name), []byte(dir), 0600); err != nil {
						t.Fatal(err)
					}
				}
			}
			personal := filepath.Join(old, "other.txt")
			if err := os.WriteFile(personal, []byte("keep"), 0600); err != nil {
				t.Fatal(err)
			}
			count := 0
			status := replacePortable(old, fresh, func() bool { return step == 10 }, func(a, b string) error {
				count++
				if count == step && step <= 8 {
					return os.ErrPermission
				}
				return os.Rename(a, b)
			})
			want, content := restored, old
			if step == 10 {
				want, content = installed, fresh
			}
			if status != want {
				t.Fatal(status)
			}
			for _, name := range names {
				data, err := os.ReadFile(filepath.Join(old, name))
				if err != nil || string(data) != content {
					t.Fatalf("%s: %v", name, err)
				}
			}
			if data, err := os.ReadFile(personal); err != nil || string(data) != "keep" {
				t.Fatal("personal file changed")
			}
		})
	}
}
