package cloud

import (
	"context"
	"encoding/base64"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"strings"
	"time"

	"github.com/minio/minio-go/v7"
	"github.com/minio/sio"
)

// The decoder requests one block at a time. Both demand and background
// requests are pinned to the same S3 object version.
const videoBlock = 1 << 20

// Match the player's first block; leave room for the name and the extra
// authenticated SIO package needed when the plaintext is not aligned.
const videoIntro = 256 << 10

type VideoRead struct {
	Offset    int64
	CacheOnly bool `json:"cache_only"`
}

type ranges struct {
	cacheOnly         bool
	ctx               context.Context
	client            *minio.Core
	bucket, key, etag string
	size, start       int64
	head, data        []byte
	cache             *videoCache
}

func (r *ranges) get(ctx context.Context, off int64, dst []byte) error {
	end := off + int64(len(dst)) - 1
	var opt minio.GetObjectOptions
	if err := opt.SetRange(off, end); err != nil {
		return err
	}
	if err := opt.SetMatchETag(r.etag); err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	body, _, h, err := r.client.GetObject(ctx, r.bucket, r.key, opt)
	if err != nil {
		return err
	}
	defer body.Close()
	if h.Get("Content-Range") != fmt.Sprintf("bytes %d-%d/%d", off, end, r.size) {
		return errors.New("S3 range mismatch")
	}
	_, err = io.ReadFull(body, dst)
	return err
}

func (r *ranges) ReadAt(p []byte, off int64) (n int, err error) {
	for n < len(p) {
		if off < 0 || off >= r.size {
			return n, io.EOF
		}
		var count int
		if off < int64(len(r.head)) {
			count = copy(p[n:], r.head[off:])
		} else {
			if off < r.start || off >= r.start+int64(len(r.data)) {
				start := videoHead + (off-videoHead)/videoPage*videoPage
				data := r.data[:min(videoPage, r.size-start)]
				// Don't let a failed read invalidate the contents of a previous
				// page while keeping its old offset.
				r.data = r.data[:0]
				if r.cacheOnly {
					if !r.cache.cachedPage(start, data) {
						return n, io.EOF
					}
				} else if err := r.cache.page(r.ctx, start, data, false); err != nil {
					return n, err
				}
				r.start, r.data = start, data
			}
			count = copy(p[n:], r.data[off-r.start:])
		}
		n += count
		off += int64(count)
	}
	return n, nil
}

// Each multipart segment is an independent authenticated SIO stream. The
// file name belongs to the first stream only and is never served as video.
type videoParts struct {
	raw io.ReaderAt
	*segments
}

func (v videoParts) open(i int) (io.ReaderAt, error) {
	cfg, err := v.config(i)
	if err != nil {
		return nil, err
	}
	defer clear(cfg.Key)
	var header int64
	if i == 0 {
		header = headerBytes
	}
	wire := io.NewSectionReader(v.raw, int64(i)*v.encoded(0)+header, v.encoded(i)-header)
	return sio.DecryptReaderAt(wire, cfg)
}
func (v videoParts) ReadAt(p []byte, off int64) (n int, err error) {
	for n < len(p) {
		if off < 0 || off >= v.size {
			return n, io.EOF
		}
		i := int((off + v.overhead) / v.stride)
		part, err := v.open(i)
		if err != nil {
			return n, err
		}
		pos := off - v.offset(i)
		count := min(int64(len(p)-n), v.length(i)-pos)
		if i == 0 {
			pos += nameBytes
		}
		got, err := part.ReadAt(p[n:n+int(count)], pos)
		n += got
		if err != nil {
			return n, err
		}
		off += int64(got)
	}
	return n, nil
}

func openVideo(raw io.ReaderAt, size int64, password string) (io.ReaderAt, int64, func(), error) {
	var h [headerBytes]byte
	if password == "" || size <= headerBytes {
		return nil, 0, nil, errKey
	}
	if _, err := raw.ReadAt(h[:], 0); err != nil {
		return nil, 0, nil, err
	}
	const prefix = int64(len(magic) + saltSize)
	salt := h[len(magic):prefix]
	var first, video io.ReaderAt
	var release func()
	var err error
	var length int64
	switch string(h[:len(magic)]) {
	case magic:
		plain, e := sio.DecryptedSize(uint64(size - prefix))
		if e != nil || plain <= nameBytes {
			return nil, 0, nil, errKey
		}
		length = int64(plain) - nameBytes
		cfg := cipherConfig(password, salt)
		release = func() { clear(cfg.Key) }
		first, err = sio.DecryptReaderAt(io.NewSectionReader(raw, prefix, size-prefix), cfg)
		video = io.NewSectionReader(first, nameBytes, length)
	case segmentedMagic:
		length = int64(binary.BigEndian.Uint64(h[prefix:]))
		if length <= chunk || length > 5<<40 || plan(length, true).objectSize() != size {
			return nil, 0, nil, errKey
		}
		parts := videoParts{raw, newSegments(length, salt, password)}
		release = func() { clear(parts.cfg.Key) }
		first, err = parts.open(0)
		video = parts
	default:
		return nil, 0, nil, errKey
	}
	if err == nil {
		var metadata [nameBytes]byte
		_, err = first.ReadAt(metadata[:], 0)
		clear(metadata[:])
	}
	if err != nil {
		release()
		return nil, 0, nil, videoError(err)
	}
	return video, length, release, nil
}

func videoError(err error) error {
	var auth sio.Error
	if errors.As(err, &auth) {
		return errKey
	}
	return err
}

func (q Task) video(ctx context.Context, c *minio.Core, root string, send emit) error {
	meta, err := c.StatObject(ctx, q.Config.Bucket, q.Key, minio.StatObjectOptions{})
	if err != nil {
		return err
	}
	if meta.Size <= 0 || meta.ETag == "" || q.Reads == nil {
		return errPath
	}
	// Keep the small initial range in memory. It covers the authenticated
	// metadata check, so a wrong password never starts the full download.
	buffer := make([]byte, videoPage)
	defer clear(buffer)
	head := make([]byte, min(videoHead, meta.Size))
	defer clear(head)
	raw := &ranges{ctx: ctx, client: c, bucket: q.Config.Bucket, key: q.Key, etag: meta.ETag, size: meta.Size, head: head, data: buffer[:0]}
	if err := raw.get(ctx, 0, head); err != nil {
		return err
	}
	var src io.ReaderAt = raw
	size := meta.Size
	if strings.HasSuffix(q.Key, suffix) {
		var release func()
		src, size, release, err = openVideo(raw, size, q.Config.Password)
		if err != nil {
			return err
		}
		defer release()
	}
	cache := newVideoCache(root, meta.Size, raw.get)
	raw.cache = cache
	percent, limited := cache.progress()
	send(Event{"total": size, "preloaded": percent, "preload_limited": limited})
	if cache.file != nil {
		bg, cancel := context.WithCancel(ctx)
		done := make(chan struct{})
		go func() {
			defer close(done)
			cache.preload(bg)
		}()
		defer func() {
			cancel()
			<-done
			cache.file.Close()
		}()
	}
	block := make([]byte, videoBlock)
	defer clear(block)
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-cache.changed:
			if p, l := cache.progress(); p != percent || l != limited {
				percent, limited = p, l
				send(Event{"preloaded": percent, "preload_limited": limited})
			}
		case read, ok := <-q.Reads:
			off := read.Offset
			if !ok || off < 0 || off >= size {
				return errPath
			}
			end := min((off/videoBlock+1)*videoBlock, size)
			if off == 0 {
				end = min(videoIntro, size)
			}
			data := block[:end-off]
			raw.cacheOnly = read.CacheOnly
			if _, err := src.ReadAt(data, off); err != nil {
				if read.CacheOnly {
					// A preview cache miss must not end the playback task.
					send(Event{"offset": off, "video": ""})
					continue
				}
				return videoError(err)
			}
			send(Event{"offset": off, "video": base64.StdEncoding.EncodeToString(data)})
		}
	}
}
