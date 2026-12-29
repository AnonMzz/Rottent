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

// Exactly one read in flight per player. Group the decoder's small reads into
// bounded HTTP requests and pin every range to the version we opened.
const videoBlock = 1 << 20

// Match the player's first block; leave room for the name and the extra
// authenticated SIO package needed when the plaintext is not aligned.
const videoIntro = 256 << 10

type ranges struct {
	ctx               context.Context
	client            *minio.Core
	bucket, key, etag string
	size, start       int64
	data              []byte
}

func (r *ranges) fetch(off int64) error {
	window := int64(2 * videoBlock)
	if off == 0 {
		window = videoIntro + (128 << 10)
	}
	end := min(off+window, r.size) - 1
	var opt minio.GetObjectOptions
	if err := opt.SetRange(off, end); err != nil {
		return err
	}
	if err := opt.SetMatchETag(r.etag); err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(r.ctx, 30*time.Second)
	defer cancel()
	body, _, h, err := r.client.GetObject(ctx, r.bucket, r.key, opt)
	if err != nil {
		return err
	}
	defer body.Close()
	if h.Get("Content-Range") != fmt.Sprintf("bytes %d-%d/%d", off, end, r.size) {
		return errors.New("S3 range mismatch")
	}
	r.start = off
	r.data = r.data[:end-off+1]
	_, err = io.ReadFull(body, r.data)
	return err
}

func (r *ranges) ReadAt(p []byte, off int64) (n int, err error) {
	for n < len(p) {
		if off < 0 || off >= r.size {
			return n, io.EOF
		}
		if off < r.start || off >= r.start+int64(len(r.data)) {
			if err := r.fetch(off); err != nil {
				return n, err
			}
		}
		count := copy(p[n:], r.data[off-r.start:])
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

func (q Task) video(ctx context.Context, c *minio.Core, send emit) error {
	meta, err := c.StatObject(ctx, q.Config.Bucket, q.Key, minio.StatObjectOptions{})
	if err != nil {
		return err
	}
	if meta.Size <= 0 || meta.ETag == "" || q.Reads == nil {
		return errPath
	}
	buffer := make([]byte, 2*videoBlock)
	defer clear(buffer)
	raw := &ranges{ctx: ctx, client: c, bucket: q.Config.Bucket, key: q.Key, etag: meta.ETag, size: meta.Size, data: buffer[:0]}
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
	send(Event{"total": size})
	block := make([]byte, videoBlock)
	defer clear(block)
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case off, ok := <-q.Reads:
			if !ok || off < 0 || off >= size {
				return errPath
			}
			end := min((off/videoBlock+1)*videoBlock, size)
			if off == 0 {
				end = min(videoIntro, size)
			}
			data := block[:end-off]
			if _, err := src.ReadAt(data, off); err != nil {
				return videoError(err)
			}
			send(Event{"offset": off, "video": base64.StdEncoding.EncodeToString(data)})
		}
	}
}
