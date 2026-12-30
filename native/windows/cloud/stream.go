// Package cloud streams verified torrent pieces to S3 without a file cache.
package cloud

import (
	"context"
	"errors"
	"io"
	"sync"
	"sync/atomic"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/metainfo"
	"github.com/anacrolix/torrent/storage"
)

const (
	maxPiece    = 32 << 20
	pieceWindow = 64 << 20
)

// One forward-only consumer. The torrent engine can write the current window
// out of order. Never hand a byte to S3 before MarkComplete (hash verified).
type memory struct {
	// Avoid scanning all missing pieces twice a second on large torrents.
	received     atomic.Int64
	mu           sync.Mutex
	slots        map[int]*slot
	spare        []byte
	floor, width int
}

type slot struct {
	written  int64
	data     []byte
	ready    chan struct{}
	complete bool
}

type piece struct {
	m *memory
	p metainfo.Piece
}

func (m *memory) OpenTorrent(_ context.Context, info *metainfo.Info, _ metainfo.Hash) (storage.TorrentImpl, error) {
	if info.PieceLength <= 0 || info.PieceLength > maxPiece {
		return storage.TorrentImpl{}, errPiece
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	// Keep peers busy when an early piece is late. Cap both payload bytes
	// and scheduling work for torrents with thousands of tiny pieces.
	m.width = min(1024, pieceWindow/int(info.PieceLength))
	m.spare = nil
	m.slots = make(map[int]*slot)
	m.received.Store(int64(m.floor) * info.PieceLength)
	return storage.TorrentImpl{
		Piece: func(p metainfo.Piece) storage.PieceImpl { return piece{m, p} },
		Close: func() error { return nil },
	}, nil
}

// Report backpressure only once every piece in the window has verified.
// An out-of-order window waiting for a peer is not an S3 bottleneck.
func (m *memory) full() bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.width == 0 || len(m.slots) != m.width {
		return false
	}
	for _, s := range m.slots {
		if !s.complete {
			return false
		}
	}
	return true
}

func (m *memory) at(i int) *slot {
	if i < m.floor || i >= m.floor+m.width {
		return nil
	}
	if m.slots[i] == nil {
		m.slots[i] = &slot{ready: make(chan struct{})}
	}
	return m.slots[i]
}

func (p piece) WriteAt(b []byte, off int64) (int, error) {
	p.m.mu.Lock()
	defer p.m.mu.Unlock()
	s := p.m.at(p.p.Index())
	if s == nil || s.complete || off < 0 || off > p.p.Length()-int64(len(b)) {
		return 0, io.ErrShortWrite
	}
	if s.data == nil {
		// Reuse a consumed piece within this torrent. The spare is part of
		// the window budget, and no buffer is shared between transfers.
		if int64(cap(p.m.spare)) >= p.p.Length() {
			s.data, p.m.spare = p.m.spare[:p.p.Length()], nil
			clear(s.data)
		} else {
			s.data = make([]byte, p.p.Length())
		}
	}
	n := copy(s.data[off:], b)
	delta := min(int64(n), int64(len(s.data))-s.written)
	s.written += delta
	p.m.received.Add(delta)
	return n, nil
}
func (p piece) ReadAt(b []byte, off int64) (int, error) {
	p.m.mu.Lock()
	defer p.m.mu.Unlock()
	s := p.m.slots[p.p.Index()]
	if s == nil || off < 0 || off >= int64(len(s.data)) {
		return 0, io.EOF
	}
	n := copy(b, s.data[off:])
	if n < len(b) {
		return n, io.EOF
	}
	return n, nil
}
func (p piece) MarkComplete() error {
	p.m.mu.Lock()
	defer p.m.mu.Unlock()
	s := p.m.slots[p.p.Index()]
	if s == nil || s.data == nil {
		return io.ErrUnexpectedEOF
	}
	if !s.complete {
		p.m.received.Add(int64(len(s.data)) - s.written)
		s.written = int64(len(s.data))
		s.complete = true
		close(s.ready)
	}
	return nil
}
func (p piece) MarkNotComplete() error {
	p.m.mu.Lock()
	defer p.m.mu.Unlock()
	if s := p.m.slots[p.p.Index()]; s != nil {
		if s.complete {
			s.ready = make(chan struct{})
		}
		p.m.received.Add(-s.written)
		s.written = 0
		s.complete = false
		s.data = nil
	}
	return nil
}
func (p piece) Completion() storage.Completion {
	p.m.mu.Lock()
	defer p.m.mu.Unlock()
	i := p.p.Index()
	s := p.m.slots[i]
	// Already consumed pieces are never requested again or seeded.
	return storage.Completion{Ok: true, Complete: i < p.m.floor || (s != nil && s.complete)}
}

type stream struct {
	ctx    context.Context
	m      *memory
	t      *torrent.Torrent
	offset int
	end    int
}

// Make the next bytes needed by S3 the first choice for peers, while
// keeping the rest of the window available for parallel, out-of-order work.
// Schedule immediately on release of a slot: the next Read may have to
// wait for an S3 acknowledgement, especially at part boundaries.
func (r *stream) schedule(i int) {
	end := min(i+r.m.width, r.t.NumPieces())
	for delta, priority := range [...]torrent.PiecePriority{torrent.PiecePriorityNow, torrent.PiecePriorityNext, torrent.PiecePriorityHigh} {
		if i+delta >= end {
			break
		}
		r.t.Piece(i + delta).SetPriority(priority)
	}
	if end > r.end {
		r.t.DownloadPieces(r.end, end)
		r.end = end
	}
}

func (r *stream) Read(b []byte) (int, error) {
	if err := r.ctx.Err(); err != nil {
		return 0, err
	}
	m := r.m
	i := m.floor
	if i >= r.t.NumPieces() {
		return 0, io.EOF
	}
	if r.end == i {
		r.schedule(i)
	}
	m.mu.Lock()
	ready := m.at(i).ready
	m.mu.Unlock()
	select {
	case <-r.ctx.Done():
		return 0, r.ctx.Err()
	case <-r.t.Closed():
		return 0, io.ErrClosedPipe
	case <-ready:
	}
	m.mu.Lock()
	s := m.slots[i]
	if s == nil || !s.complete {
		m.mu.Unlock()
		return 0, errors.New("missing verified data")
	}
	n := copy(b, s.data[r.offset:])
	r.offset += n
	consumed := r.offset == len(s.data)
	if consumed {
		delete(m.slots, i)
		m.spare = s.data
		m.floor++
		r.offset = 0
	}
	m.mu.Unlock()
	if consumed {
		r.schedule(i + 1)
	}
	return n, nil
}
