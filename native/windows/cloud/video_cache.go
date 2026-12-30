package cloud

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"encoding/binary"
	"os"
	"sync"
	"time"
)

const (
	videoPage    = 2 * videoBlock
	videoHead    = videoIntro + (128 << 10)
	videoReserve = 1 << 30
)

// Cache the wire bytes below the SIO reader. Even plain S3 objects are sealed
// with a new key per player. Append pages in arrival order so seeking to the
// end of a large movie never allocates the intervening space.
type videoCache struct {
	root    string
	file    *os.File
	box     cipher.AEAD
	size    int64
	get     func(context.Context, int64, []byte) error
	changed chan struct{}

	mu                    sync.Mutex
	pages                 map[int64]int64 // S3 offset -> file offset, only after a complete write
	pending               map[int64]chan struct{}
	sealed                []byte // shared scratch for disk I/O, protected by mu
	cached, next, written int64
	limited               bool
}

func newVideoCache(root string, size int64, get func(context.Context, int64, []byte) error) *videoCache {
	c := &videoCache{
		root: root, size: size, get: get, changed: make(chan struct{}, 1),
		pages: make(map[int64]int64), pending: make(map[int64]chan struct{}),
		cached: min(size, videoHead), next: videoHead,
	}
	if size <= videoHead {
		return c
	}
	c.limited = true
	if root == "" || videoFree(root) < videoReserve+videoPage {
		return c
	}
	var key [32]byte
	rand.Read(key[:])
	block, err := aes.NewCipher(key[:])
	clear(key[:])
	if err != nil {
		return c
	}
	c.box, err = cipher.NewGCMWithRandomNonce(block)
	if err != nil {
		return c
	}
	c.file, err = videoTemp(root)
	c.limited = err != nil
	if !c.limited {
		c.sealed = make([]byte, videoPage+c.box.Overhead())
	}
	return c
}

func (c *videoCache) progress() (int64, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.cached * 100 / c.size, c.limited
}

func (c *videoCache) notify() {
	select {
	case c.changed <- struct{}{}:
	default:
	}
}

// Called under mu. Store the page index as associated data to detect a
// misplaced or damaged page before serving it to either decoder.
func (c *videoCache) store(off int64, data []byte) {
	defer c.notify()
	if videoFree(c.root) < videoReserve+uint64(len(data)+c.box.Overhead()) {
		c.limited = true
		return
	}
	sealed := c.box.Seal(c.sealed[:0], nil, data, binary.BigEndian.AppendUint64(nil, uint64(off)))
	if _, err := c.file.WriteAt(sealed, c.written); err != nil {
		c.limited = true
		return
	}
	c.pages[off] = c.written
	c.written += int64(len(sealed))
	c.cached += int64(len(data))
}

func (c *videoCache) load(at, off int64, dst []byte) bool {
	sealed := c.sealed[:len(dst)+c.box.Overhead()]
	if _, err := c.file.ReadAt(sealed, at); err != nil {
		return false
	}
	_, err := c.box.Open(dst[:0], nil, sealed, binary.BigEndian.AppendUint64(nil, uint64(off)))
	return err == nil
}

// Automatic thumbnails may use committed pages only. Never wait for a
// download or move the prefetch cursor on behalf of the preview decoder.
func (c *videoCache) cachedPage(off int64, dst []byte) bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	at, ok := c.pages[off]
	return ok && c.load(at, off, dst)
}

// One background reader and one demand reader. Join a request for the same
// page, but let a seek fetch a different page without waiting for read-ahead.
func (c *videoCache) page(ctx context.Context, off int64, dst []byte, background bool) error {
	for {
		c.mu.Lock()
		if at, ok := c.pages[off]; ok {
			if background || c.load(at, off, dst) {
				c.mu.Unlock()
				return nil
			}
			// A cache failure must not end playback or count as a hit.
			delete(c.pages, off)
			c.cached -= int64(len(dst))
			c.notify()
		}
		if c.limited {
			c.mu.Unlock()
			if background {
				return nil
			}
			return c.get(ctx, off, dst)
		}
		if wait := c.pending[off]; wait != nil {
			c.mu.Unlock()
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-wait:
				continue
			}
		}
		ready := make(chan struct{})
		c.pending[off] = ready
		if !background {
			c.next = off + videoPage
		}
		c.mu.Unlock()

		err := c.get(ctx, off, dst)
		c.mu.Lock()
		if err == nil && !c.limited && ctx.Err() == nil {
			c.store(off, dst)
		}
		delete(c.pending, off)
		close(ready)
		c.mu.Unlock()
		return err
	}
}

// Resume just ahead of a seek, then wrap to fill any holes. A failed
// speculative request is retried independently of the playback channel.
func (c *videoCache) preload(ctx context.Context) {
	buf := make([]byte, videoPage)
	defer clear(buf)
	failures := 0
	for ctx.Err() == nil {
		c.mu.Lock()
		if c.limited || c.cached == c.size {
			c.mu.Unlock()
			return
		}
		for {
			if c.next >= c.size {
				c.next = videoHead
			}
			if _, ok := c.pages[c.next]; !ok {
				break
			}
			c.next += videoPage
		}
		off := c.next
		c.mu.Unlock()

		if err := c.page(ctx, off, buf[:min(videoPage, c.size-off)], true); err == nil {
			failures = 0
			continue
		}
		// Avoid polling an unavailable or replaced object indefinitely.
		failures++
		if failures == 3 {
			c.mu.Lock()
			c.limited = c.cached < c.size
			c.mu.Unlock()
			c.notify()
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(time.Duration(failures) * time.Second):
		}
	}
}
