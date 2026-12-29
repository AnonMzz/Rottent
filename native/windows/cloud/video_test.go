package cloud

import (
	"bytes"
	"context"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestSeekVideo(t *testing.T) {
	data := make([]byte, 2*chunk+173)
	for i := range data {
		data[i] = byte((i*113 + i/521) % 251)
	}
	for _, segmented := range []bool{false, true} {
		var wire bytes.Buffer
		if segmented {
			parts := newSegments(int64(len(data)), make([]byte, saltSize), "demo")
			defer clear(parts.cfg.Key)
			for i := 0; i < parts.count(); i++ {
				src := bytes.NewReader(data[parts.offset(i):parts.offset(i+1)])
				r, err := parts.encryptPart(i, src, "test.mp4")
				if err != nil {
					t.Fatal(err)
				}
				if _, err = wire.ReadFrom(r); err != nil {
					t.Fatal(err)
				}
			}
		} else {
			r, _, err := encrypt(bytes.NewReader(data), int64(len(data)), "demo", "test.mp4")
			if err != nil {
				t.Fatal(err)
			}
			if _, err = wire.ReadFrom(r); err != nil {
				t.Fatal(err)
			}
		}
		open := func(key string) (io.ReaderAt, int64, func(), error) {
			return openVideo(bytes.NewReader(wire.Bytes()), int64(wire.Len()), key)
		}
		if _, _, _, err := open("wrong"); err != errKey {
			t.Fatal("wrong key", err)
		}
		src, n, release, err := open("demo")
		if err != nil || n != int64(len(data)) {
			t.Fatal(n, err)
		}
		defer release()
		for _, off := range []int64{0, n - 45, chunk - 1234, 79123, 2*chunk - 65536, chunk, 1 << 20, 65536 - nameBytes} {
			b := make([]byte, min(n-off, videoBlock))
			if _, err := src.ReadAt(b, off); err != nil || !bytes.Equal(b, data[off:off+int64(len(b))]) {
				t.Fatalf("segmented=%v offset=%v: %v", segmented, off, err)
			}
		}
		wire.Bytes()[wire.Len()-1] ^= 1
		if _, err := src.ReadAt(make([]byte, 10), n-10); videoError(err) != errKey {
			t.Fatal("modified video", err)
		}
	}
}

func TestCancelRestore(t *testing.T) {
	// Cancel after the first real bytes have reached the authenticated decoder.
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, ".rottent-test"), 0700); err != nil {
		t.Fatal(err)
	}
	src, _, err := encrypt(bytes.NewReader(make([]byte, videoBlock)), videoBlock, "demo", "clip.mp4")
	if err != nil {
		t.Fatal(err)
	}
	data, err := io.ReadAll(src)
	if err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("ETag", `"test"`)
		http.ServeContent(w, r, "object", time.Now(), bytes.NewReader(data))
	}))
	defer srv.Close()
	q := Task{Action: "get", Key: "clip" + suffix, Output: ".rottent-test",
		Config: Config{Endpoint: srv.URL, Bucket: "fixture", Region: "auto", Access: "mock", Secret: "mock", Password: "demo"}}
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	var result Event
	Run(ctx, q, nil, srv.Client().Transport.(*http.Transport).Clone(), dir, func(e Event) {
		if e["done"] != nil {
			cancel()
		}
		if e["finished"] == true {
			result = e
		}
	})
	if result["cancelled"] != true || result["error"] != nil {
		t.Fatal(result)
	}
	if _, err := os.Stat(filepath.Join(dir, q.Output, "data")); !os.IsNotExist(err) {
		t.Fatal("partial file", err)
	}
}
