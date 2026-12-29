package cloud

import (
	"bytes"
	"crypto/hkdf"
	"crypto/sha256"
	"encoding/binary"
	"io"

	"github.com/minio/sio"
)

// ROTAES03 uses one independently authenticated DARE v2 stream per S3 part.
// The header is bound to every part key. Retries always get a fresh SIO nonce.
// Keep this layout stable: part offsets are also used to restore old objects.
const segmentedMagic = "ROTAES03"
const headerBytes = int64(len(segmentedMagic) + saltSize + 8)
const chunk = 8 << 20

type layout struct {
	size, stride, overhead int64
}

func plan(size int64, sealed bool) layout {
	var overhead int64
	if sealed {
		overhead = headerBytes + nameBytes
	}
	// Round the logical size of one part up to whole MiB. Subtract the
	// header and metadata from the first so all non-final PUTs are equal.
	stride := max(int64(chunk), ((size+overhead+9999)/10000+(1<<20)-1)>>20<<20)
	return layout{size, stride, overhead}
}

func (l layout) count() int { return int((l.size + l.overhead + l.stride - 1) / l.stride) }
func (l layout) offset(n int) int64 {
	return min(l.size, max(0, int64(n)*l.stride-l.overhead))
}
func (l layout) length(n int) int64 { return l.offset(n+1) - l.offset(n) }
func (l layout) encoded(n int) int64 {
	length := l.length(n)
	if l.overhead == 0 {
		return length
	}
	var header int64
	if n == 0 {
		length += nameBytes
		header = headerBytes
	}
	size, _ := sio.EncryptedSize(uint64(length)) // bounded by the 5 TiB object limit
	return int64(size) + header
}
func (l layout) objectSize() int64 {
	return int64(l.count()-1)*l.encoded(0) + l.encoded(l.count()-1)
}

type segments struct {
	layout
	header []byte
	cfg    sio.Config
}

func newSegments(size int64, salt []byte, password string) *segments {
	header := binary.BigEndian.AppendUint64(append([]byte(segmentedMagic), salt...), uint64(size))
	return &segments{plan(size, true), header, cipherConfig(password, salt)}
}
func (s *segments) config(i int) (sio.Config, error) {
	cfg := s.cfg
	info := binary.BigEndian.AppendUint32(bytes.Clone(s.header), uint32(i))
	var err error
	cfg.Key, err = hkdf.Key(sha256.New, cfg.Key, nil, string(info), 32)
	return cfg, err
}

func (s *segments) encryptPart(i int, r io.Reader, name string) (io.Reader, error) {
	cfg, err := s.config(i)
	if err != nil {
		return nil, err
	}
	defer clear(cfg.Key)
	if i == 0 {
		var metadata [nameBytes]byte
		copy(metadata[:], name)
		r = io.MultiReader(bytes.NewReader(metadata[:]), r)
	}
	enc, err := sio.EncryptReader(r, cfg)
	if err != nil {
		return nil, err
	}
	if i == 0 {
		return io.MultiReader(bytes.NewReader(s.header), enc), nil
	}
	return enc, nil
}

// Open each segment lazily, so restoring a multi-terabyte object still only
// needs one decoder. Check the exact plaintext length and the final EOF.
type segmentReader struct {
	s            *segments
	src, current io.Reader
	next         int
	remaining    int64
}

func (r *segmentReader) Read(b []byte) (int, error) {
	for {
		if r.current == nil {
			if r.next == r.s.count() {
				var extra [1]byte
				if n, e := io.ReadFull(r.src, extra[:]); n != 0 || e != io.EOF {
					return 0, errKey
				}
				return 0, io.EOF
			}
			i := r.next
			cfg, err := r.s.config(i)
			if err != nil {
				return 0, err
			}
			n := r.s.encoded(i)
			r.remaining = r.s.length(i)
			if i == 0 {
				n -= headerBytes
				r.remaining += nameBytes
			}
			r.current, err = sio.DecryptReader(io.LimitReader(r.src, n), cfg)
			clear(cfg.Key)
			if err != nil {
				return 0, errKey
			}
			r.next++
		}
		n, e := r.current.Read(b)
		r.remaining -= int64(n)
		if r.remaining < 0 || (e == io.EOF && r.remaining != 0) {
			return 0, errKey
		}
		if e != io.EOF {
			return n, e
		}
		r.current = nil
		if n > 0 {
			return n, nil
		}
	}
}
