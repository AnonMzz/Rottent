// Package cloud streams verified torrent pieces to S3 without a file cache.
package cloud

import (
	"context"
	"errors"
	"io"
	"sync"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/metainfo"
	"github.com/anacrolix/torrent/storage"
)

const maxPiece = 32 << 20

// One forward-only consumer. The torrent engine can write the current window
// out of order. Never hand a byte to S3 before MarkComplete (hash verified).
type memory struct {
	mu           sync.Mutex
	slots        map[int]*slot
	floor, width int
}

type slot struct {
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
	m.width = max(1, min(128, (12<<20)/int(info.PieceLength)))
	m.slots = make(map[int]*slot)
	return storage.TorrentImpl{
		Piece: func(p metainfo.Piece) storage.PieceImpl { return piece{m, p} },
		Close: func() error { return nil },
	}, nil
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
		s.data = make([]byte, p.p.Length())
	}
	return copy(s.data[off:], b), nil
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

func (r *stream) Read(b []byte) (int, error) {
	if err := r.ctx.Err(); err != nil {
		return 0, err
	}
	m := r.m
	i := m.floor
	if i >= r.t.NumPieces() {
		return 0, io.EOF
	}
	if end := min(i+m.width, r.t.NumPieces()); end > r.end {
		r.t.DownloadPieces(r.end, end)
		r.end = end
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
	defer m.mu.Unlock()
	s := m.slots[i]
	if s == nil || !s.complete {
		return 0, errors.New("missing verified data")
	}
	n := copy(b, s.data[r.offset:])
	r.offset += n
	if r.offset == len(s.data) {
		delete(m.slots, i)
		m.floor++
		r.offset = 0
	}
	return n, nil
}
