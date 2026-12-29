package cloud

import (
	"io"
	"net/http"
	"net/netip"
	"net/url"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/anacrolix/torrent"
)

// Count the payload consumed by HTTPS, including retransmissions, independently
// of bytes read ahead by BitTorrent, the cipher and the multipart buffer.
type uploadTransport struct {
	*http.Transport
	endpoint *url.URL
	sent     atomic.Int64
}

type uploadBody struct {
	io.ReadCloser
	sent *atomic.Int64
}

func (b uploadBody) Read(buf []byte) (int, error) {
	n, err := b.ReadCloser.Read(buf)
	b.sent.Add(int64(n))
	return n, err
}

func (u *uploadTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	// Do not allow S3 redirects to open another destination on the host.
	if req.URL.Scheme != "https" || req.URL.User != nil ||
		!strings.EqualFold(strings.TrimSuffix(req.URL.Host, ":443"), strings.TrimSuffix(u.endpoint.Host, ":443")) {
		return nil, errPath
	}
	if req.Method == http.MethodPut && req.Body != nil {
		req = req.WithContext(req.Context())
		req.Body = uploadBody{req.Body, &u.sent}
	}
	return u.Transport.RoundTrip(req)
}

type sample struct {
	at       time.Time
	down, up int64
}

// Keep a short moving window so alternating receive/send bursts stay legible.
// Acknowledgements and samples are serialized even if a PUT stalls.
type transfer struct {
	memory           *memory
	mu               sync.Mutex
	t                *torrent.Torrent
	transport        *uploadTransport
	send             emit
	files            []entry
	before           []int64
	completed        int
	confirmed, total int64
	history          []sample
	etaHistory       []sample
	sentAtAck        int64
	peers            PeerRates
}

func (p *transfer) watch() func() {
	names := make([]string, 0, len(p.files))
	for _, f := range p.files {
		names = append(names, f.name)
		p.before = append(p.before, p.total)
		p.total += f.size
	}
	p.before = append(p.before, p.total)
	p.report(p.completed, p.confirmed, Event{"files": names})
	stop, exited := make(chan struct{}), make(chan struct{})
	go func() {
		defer close(exited)
		ticker := time.NewTicker(500 * time.Millisecond)
		defer ticker.Stop()
		for {
			select {
			case <-stop:
				return
			case <-ticker.C:
				p.report(-1, 0, nil)
			}
		}
	}()
	return func() { close(stop); <-exited }
}

// Logical progress excludes padding files and includes the partial piece.
func (p *transfer) received() int64 {
	offset := p.memory.received.Load()
	i := sort.Search(len(p.files), func(i int) bool { return p.files[i].offset+p.files[i].size > offset })
	if i == len(p.files) {
		return p.total
	}
	return p.before[i] + max(0, offset-p.files[i].offset)
}

func (p *transfer) report(completed int, confirmed int64, event Event) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if completed >= 0 {
		if confirmed != p.confirmed {
			p.sentAtAck = p.transport.sent.Load()
		}
		p.completed, p.confirmed = completed, confirmed
	}
	if event == nil {
		event = Event{}
	}
	stats := p.t.Stats()
	now := sample{time.Now(), stats.BytesReadData.Int64(), p.transport.sent.Load()}
	event["download"], event["upload"], p.history = now.rates(p.history, 3*time.Second)
	event["peers"] = p.peers.Snapshot(p.t, now.at)
	event["name"], event["total"] = p.t.Name(), p.total
	event["completed"], event["confirmed"] = p.completed, p.confirmed
	done := max(p.confirmed, p.received())
	event["done"] = done
	event["buffer_full"] = done < p.total && p.memory.full()
	// PUTs arrive in bursts. Smooth the ETA over a longer interval than
	// the live counters. Rebase wire bytes at each receipt so overhead
	// and retries don't accumulate over a multi-terabyte transfer.
	down, up, history := now.rates(p.etaHistory, 15*time.Second)
	p.etaHistory = history
	sent := min(done, p.confirmed+now.up-p.sentAtAck)
	if eta := remainingSeconds(p.total, done, sent, down, up); eta > 0 {
		event["eta_seconds"] = eta
	}
	p.send(event)
}

func remainingSeconds(total, received, sent, down, up int64) int64 {
	// Both stages run concurrently. Before the first PUT, use the torrent
	// rate. After the last piece, only the remaining S3 work counts.
	seconds := func(left, rate int64) int64 {
		if left <= 0 || rate <= 0 {
			return 0
		}
		return 1 + (left-1)/rate
	}
	return max(seconds(total-received, down), seconds(total-sent, up))
}

func (now sample) rates(history []sample, window time.Duration) (int64, int64, []sample) {
	for len(history) > 1 && now.at.Sub(history[1].at) >= window {
		history = history[1:]
	}
	if len(history) == 0 || now.at.Sub(history[len(history)-1].at) >= 350*time.Millisecond {
		history = append(history, now)
	}
	first := history[0]
	seconds := max(0.1, now.at.Sub(first.at).Seconds())
	return int64(float64(max(0, now.down-first.down)) / seconds),
		int64(float64(max(0, now.up-first.up)) / seconds), history
}

// PeerRates keeps only live connections. A reconnect at the same address
// starts a new sample window. Never attribute HTTPS traffic to a peer.
type PeerRates map[*torrent.PeerConn][]sample

func (book *PeerRates) Snapshot(t *torrent.Torrent, at time.Time) []Event {
	connections := t.PeerConns()
	peers := make([]Event, 0, len(connections))
	next := make(PeerRates, len(connections))
	for _, conn := range connections {
		address, err := netip.ParseAddrPort(conn.RemoteAddr.String())
		if err != nil || address.Addr().Zone() != "" {
			continue
		}
		stats := conn.Stats()
		now := sample{at, stats.BytesReadData.Int64(), stats.BytesWrittenData.Int64()}
		history := (*book)[conn]
		peer := Event{"address": address.String(), "received": now.down}
		down, up, updated := now.rates(history, 3*time.Second)
		if len(history) > 0 {
			peer["download"], peer["upload"] = down, up
		}
		peers = append(peers, peer)
		next[conn] = updated
	}
	*book = next
	return peers
}
