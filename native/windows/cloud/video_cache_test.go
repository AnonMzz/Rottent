package cloud

import (
	"bytes"
	"context"
	"encoding/base64"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"
)

func videoDir(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	if videoFree(root) < videoReserve+32<<20 {
		t.Skip("insufficient free space for disk cache test")
	}
	return root
}

func TestVideoPreloadAndSeek(t *testing.T) {
	root := videoDir(t)
	data := make([]byte, videoHead+4*videoPage+73)
	for i := range data {
		data[i] = byte(i*113 + i/521)
	}
	stalled, resume := make(chan struct{}), make(chan struct{})
	var mu sync.Mutex
	var requests []string
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("ETag", `"fixture"`)
		if r.Method == "GET" {
			if r.Header.Get("If-Match") != `"fixture"` {
				t.Error("range not pinned to opened object")
			}
			span := r.Header.Get("Range")
			mu.Lock()
			requests = append(requests, span)
			mu.Unlock()
			if span == fmt.Sprintf("bytes=%d-%d", videoHead, videoHead+videoPage-1) {
				select {
				case stalled <- struct{}{}:
				case <-resume:
				case <-r.Context().Done():
					return
				}
				select {
				case <-resume:
				case <-r.Context().Done():
					return
				}
			}
		}
		http.ServeContent(w, r, "film.mp4", time.Unix(1, 0), bytes.NewReader(data))
	}))
	defer srv.Close()
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	reads := make(chan VideoRead, 1)
	q := Task{Action: "video", Key: "film.mp4", Reads: reads,
		Config: Config{Endpoint: srv.URL, Bucket: "fixture", Region: "auto", Access: "mock", Secret: "mock"}}
	events := make(chan Event, 32)
	go Run(ctx, q, nil, srv.Client().Transport.(*http.Transport).Clone(), root, func(e Event) { events <- e })
	var percent int64
	next := func() Event {
		t.Helper()
		select {
		case e := <-events:
			if e["error"] != nil || e["preload_limited"] == true {
				t.Fatal(e)
			}
			if p, ok := e["preloaded"].(int64); ok {
				if p < percent || p > 100 {
					t.Fatalf("invalid progress %d -> %d", percent, p)
				}
				percent = p
			}
			return e
		case <-time.After(5 * time.Second):
			t.Fatal("timed out waiting for video event")
			return nil
		}
	}
	read := func(off int64) {
		t.Helper()
		reads <- VideoRead{Offset: off}
		e := next()
		for e["preloaded"] != nil {
			e = next()
		}
		if e["offset"] != off || e["video"] == nil {
			t.Fatalf("expected block at %d", off)
		}
		got, err := base64.StdEncoding.DecodeString(e["video"].(string))
		end := min((off/videoBlock+1)*videoBlock, int64(len(data)))
		if off == 0 {
			end = videoIntro
		}
		if err != nil || !bytes.Equal(got, data[off:end]) {
			t.Fatalf("incorrect data at %d: %v", off, err)
		}
	}
	if next()["total"] != int64(len(data)) || percent != videoHead*100/int64(len(data)) {
		t.Fatal("wrong initial size or progress", percent)
	}
	select {
	case <-stalled:
	case <-time.After(5 * time.Second):
		t.Fatal("no automatic preload")
	}
	// The first image and a distant seek both work while read-ahead is stuck.
	read(0)
	// A speculative thumbnail never waits for the stalled request or
	// triggers a new GET at a distant offset. Empty blocks signal a miss.
	for _, off := range []int64{videoIntro, 3 * videoBlock} {
		reads <- VideoRead{Offset: off, CacheOnly: true}
		if e := next(); e["offset"] != off || e["video"] != "" {
			t.Fatalf("expected a cache miss at %d", off)
		}
	}
	read(5 * videoBlock)
	read(5 * videoBlock)
	close(resume)
	for percent < 100 {
		next()
	}
	// The rest, including the hole before the seek, arrived without more reads.
	for _, off := range []int64{videoIntro, 8 * videoBlock, 2 * videoBlock, 7 * videoBlock, 0} {
		read(off)
	}
	cancel()
	if e := next(); e["cancelled"] != true {
		t.Fatal(e)
	}
	if files, err := os.ReadDir(root); err != nil || len(files) != 0 {
		t.Fatal("cache file left behind", files, err)
	}
	mu.Lock()
	defer mu.Unlock()
	if len(requests) != 6 {
		t.Fatalf("expected header plus five unique pages, got %v", requests)
	}
}

func TestVideoCacheIntegrityAndFallback(t *testing.T) {
	root := videoDir(t)
	data := bytes.Repeat([]byte("sample video data"), 257)
	size := int64(videoHead + len(data))
	calls := 0
	get := func(_ context.Context, off int64, dst []byte) error {
		calls++
		copy(dst, data)
		return nil
	}
	cache := newVideoCache(root, size, get)
	if cache.file == nil {
		t.Fatal("missing cache")
	}
	defer cache.file.Close()
	cache.preload(t.Context())
	if p, limited := cache.progress(); p != 100 || limited || calls != 1 {
		t.Fatal(p, limited, calls)
	}
	buf := make([]byte, len(data))
	if _, err := cache.file.ReadAt(buf, 0); err != nil || bytes.Contains(buf, data[:64]) {
		t.Fatal("expected sealed cache data", err)
	}
	buf[0] ^= 1
	if _, err := cache.file.WriteAt(buf[:1], 0); err != nil {
		t.Fatal(err)
	}
	check := func(c *videoCache, n int) {
		t.Helper()
		clear(buf)
		if err := c.page(t.Context(), videoHead, buf, false); err != nil || !bytes.Equal(buf, data) || calls != n {
			t.Fatal(err, calls)
		}
	}
	check(cache, 2) // corrupted page replaced
	check(cache, 2) // replacement served locally
	if p, _ := cache.progress(); p != 100 {
		t.Fatal("page counted twice", p)
	}
	unavailable := newVideoCache(filepath.Join(root, "missing"), size, get)
	if _, limited := unavailable.progress(); !limited {
		t.Fatal("expected on-demand mode")
	}
	check(unavailable, 3)
}

func TestVideoCacheCancelInFlight(t *testing.T) {
	root := videoDir(t)
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	started := make(chan struct{})
	cache := newVideoCache(root, videoHead+20, func(ctx context.Context, off int64, dst []byte) error {
		close(started)
		<-ctx.Done()
		return ctx.Err()
	})
	if cache.file == nil {
		t.Fatal("missing cache")
	}
	defer cache.file.Close()
	done := make(chan struct{})
	go func() {
		defer close(done)
		cache.preload(ctx)
	}()
	select {
	case <-started:
	case <-time.After(5 * time.Second):
		t.Fatal("preload did not start")
	}
	// A waiting decoder can be cancelled without starting a second GET.
	wait, stop := context.WithCancel(ctx)
	stop()
	if err := cache.page(wait, videoHead, make([]byte, 20), false); err != context.Canceled {
		t.Fatal(err)
	}
	cancel()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("preload did not stop")
	}
	if cache.cached != videoHead || len(cache.pending) != 0 {
		t.Fatal("unfinished request counted or retained")
	}
}

func TestVideoCacheWriteFailure(t *testing.T) {
	root := videoDir(t)
	cache := newVideoCache(root, videoHead+20, func(_ context.Context, _ int64, dst []byte) error {
		dst[0] = 123
		return nil
	})
	if cache.file == nil {
		t.Fatal("missing cache")
	}
	cache.file.Close() // simulate loss of a writable disk during playback
	cache.preload(t.Context())
	if p, limited := cache.progress(); !limited || p == 100 {
		t.Fatal("expected partial cache", p, limited)
	}
	dst := make([]byte, 20)
	if err := cache.page(t.Context(), videoHead, dst, false); err != nil || dst[0] != 123 {
		t.Fatal("on-demand read failed", err)
	}
}
