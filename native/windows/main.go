// Native companion to the Rust/GPUI client. Stdin and stdout are private
// pipes. There is no system VPN, network proxy listener or service to install.
package main

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"time"

	g "github.com/anacrolix/generics"
	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/metainfo"
	"github.com/anacrolix/torrent/storage"
	"github.com/n0madic/go-openvpn/pkg/netstack"

	"rottent.local/session/cloud"
)

type command struct {
	Download, Upload uint32
	NoUpload         bool `json:"no_upload"`
	Request          uint64
	Offset           int64
	URL              string
	Torrent          bool
	Op               string
	ID               string
	Directory        string
	Volume           uint
	Legacy           bool
	Source           cloud.Source
	Task             cloud.Task
}

// Use a single private, pre-allocated folder per job. Legacy multi-file
// jobs must retain their former inner directory to resume existing pieces.
func jobStorage(root string, c command) (*jobFiles, error) {
	if !filepath.IsLocal(c.Directory) || strings.HasPrefix(c.Directory, ".") ||
		strings.ContainsAny(c.Directory, "/\\:") {
		return nil, errors.New("invalid folder")
	}
	dir := filepath.Join(root, c.Directory)
	info, err := os.Lstat(dir)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() || info.Mode()&os.ModeSymlink != 0 {
		return nil, errors.New("folder unavailable")
	}
	opts := storage.NewFileClientOpts{ClientBaseDir: dir}
	// The isolated Mac engine checks partially downloaded files in place.
	// Keep exactly those paths when switching between the two engines.
	if runtime.GOOS == "darwin" {
		opts.UsePartFiles = g.Some(false)
	}
	if !c.Legacy {
		opts.FilePathMaker = func(o storage.FilePathMakerOpts) string {
			if o.Info.IsDir() {
				return filepath.Join(o.File.BestPath()...)
			}
			return o.Info.BestName()
		}
	}
	return &jobFiles{ClientImplCloser: storage.NewFileOpts(opts), failed: make(chan error, 1)}, nil
}

// Metadata for magnets can arrive after AddTorrentSpec returns. Capture
// both deferred file creation errors and asynchronous chunk write errors.
type jobFiles struct {
	storage.ClientImplCloser
	failed chan error
}

func (s *jobFiles) fail(err error) {
	select {
	case s.failed <- err:
	default:
	}
}

func (s *jobFiles) OpenTorrent(ctx context.Context, info *metainfo.Info, hash metainfo.Hash) (storage.TorrentImpl, error) {
	impl, err := s.ClientImplCloser.OpenTorrent(ctx, info, hash)
	if err != nil {
		s.fail(err)
	}
	return impl, err
}

func writeFailure(id string, err error) event {
	reason := "write"
	if cloud.IsDiskFull(err) {
		reason = "disk_full"
	}
	return event{"event": "failed", "id": id, "reason": reason}
}

type counter struct {
	down, up int64
	at       time.Time
}

func (a counter) rates(b counter) (int64, int64) {
	if a.at.IsZero() || !b.at.After(a.at) {
		return 0, 0
	}
	elapsed := b.at.Sub(a.at).Seconds()
	return int64(float64(max(0, b.down-a.down)) / elapsed), int64(float64(max(0, b.up-a.up)) / elapsed)
}

type job struct {
	legacy  bool
	files   *jobFiles
	t       *torrent.Torrent
	started time.Time
	active  bool
	stats   counter
	peers   cloud.PeerRates
}

type event map[string]any

func specFor(c command) (*torrent.TorrentSpec, error) {
	return cloud.Spec(c.ID, c.Source)
}

func (j *job) report(id string, now time.Time) (event, bool) {
	select {
	case err := <-j.files.failed:
		return writeFailure(id, err), true
	default:
	}
	t := j.t
	var paths []string
	if !j.active {
		select {
		case <-t.GotInfo():
			for _, f := range t.Files() {
				fi := f.FileInfo()
				if strings.ContainsAny(fi.Attr, "pl") {
					continue
				}
				path := fi.DisplayPath(t.Info())
				if j.legacy {
					path = strings.Join(fi.PathComponents(t.Info()), "/")
				}
				paths = append(paths, path)
			}
			t.DownloadAll()
			j.active = true
		default:
			if now.Sub(j.started) > 180*time.Second {
				return event{"event": "failed", "id": id}, true
			}
			return nil, false
		}
	}
	stats := t.Stats()
	current := counter{stats.BytesReadData.Int64(), stats.BytesWrittenData.Int64(), now}
	down, up := j.stats.rates(current)
	j.stats = current
	peers := j.peers.Snapshot(t, now)
	checking := stats.PiecesHashing+stats.PiecesQueuedForHash > 0
	finished := !checking && t.Complete().Bool()
	reply := event{"event": "progress", "id": id, "name": t.Name(), "total": t.Length(), "done": t.BytesCompleted(),
		"checking": checking, "finished": finished, "peers": peers, "download": down, "upload": up}
	if len(paths) > 0 {
		reply["files"] = paths
	}
	return reply, finished
}

func run(args []string, in *bufio.Scanner, out *json.Encoder) string {
	// Both the explicit command-line mode and the pipe preamble must match.
	// A profile failure or a dropped tunnel never selects this branch.
	if len(args) >= 2 && args[0] == "--direct" {
		if !in.Scan() || in.Text() != "direct-v1" {
			return "profile"
		}
		return serve(args[1:], in, out, &directNetwork{net.Dialer{Timeout: 20 * time.Second, KeepAlive: 30 * time.Second}}, nil, nil)
	}
	if len(args) < 4 {
		return "profile"
	}
	root, proto := args[0], args[3]
	roots := append([]string{root}, args[4:]...)
	ip, err := netip.ParseAddr(args[1])
	if err != nil || !ip.Is4() || (proto != "tcp" && proto != "udp") {
		return "profile"
	}
	port, err := strconv.ParseUint(args[2], 10, 16)
	if err != nil || port == 0 || !in.Scan() || in.Text() != proto || !in.Scan() {
		return "profile"
	}
	profile, err := base64.StdEncoding.DecodeString(in.Text())
	if err != nil || !in.Scan() {
		return "profile"
	}
	auth, err := base64.StdEncoding.DecodeString(in.Text())
	if err != nil {
		return "auth"
	}
	vpn, reason := connect(proto, ip, uint16(port), string(profile), string(auth))
	clear(auth)
	clear(profile)
	if reason != "" {
		return reason
	}
	defer vpn.Close()
	stack, err := netstack.New(vpn)
	if err != nil || !stack.HasIPv4() {
		return "setup"
	}
	defer stack.Close()
	// netstack consumes packets via an ingress handler. A terminal tunnel
	// read error still reaches this watcher and invalidates the whole session.
	lost := make(chan struct{})
	go func() {
		packet := make([]byte, 65536)
		for {
			if _, err := vpn.Tunnel().Read(packet); err != nil {
				close(lost)
				return
			}
		}
	}()
	return serve(roots, in, out, newTunnel(stack), lost, func() time.Time { return vpn.Stats().LastInbound })
}

// Direct and tunnel sessions have independent process lifetimes, resolvers,
// sockets and clients. The network cannot be changed by a transfer command.
func serve(roots []string, in *bufio.Scanner, out *json.Encoder, network sessionNetwork, lost <-chan struct{}, lastInbound func() time.Time) string {
	files := storage.NewFileOpts(storage.NewFileClientOpts{ClientBaseDir: roots[0]})
	defer files.Close()

	directS3 := &net.Dialer{Timeout: 20 * time.Second, KeepAlive: 30 * time.Second}
	limits := command{}
	down, up := cloud.NewLimiter(0), cloud.NewLimiter(0)
	client, err := network.start(files, down, up)
	if err != nil {
		return "setup"
	}
	defer client.Close()
	responses := make(chan event)
	commands := make(chan command)
	done := make(chan struct{})
	defer close(done)
	go func() {
		defer close(commands)
		for in.Scan() {
			var c command
			if json.Unmarshal(in.Bytes(), &c) != nil {
				return
			}
			select {
			case commands <- c:
			case <-done:
				return
			}
		}
	}()
	pending := map[uint64]context.CancelFunc{}
	reads := map[uint64]chan int64{}
	defer func() {
		for _, cancel := range pending {
			cancel()
		}
	}()
	jobs := map[string]*job{}
	stop := func(id string) {
		if j := jobs[id]; j != nil {
			j.t.Drop()
			j.files.Close()
			delete(jobs, id)
		}
	}
	tick := time.NewTicker(750 * time.Millisecond)
	defer tick.Stop()
	if out.Encode(event{"event": "ready"}) != nil {
		return ""
	}
	started := time.Now()
	for {
		select {
		case <-lost:
			return "disconnected"
		case response := <-responses:
			if response["event"] == "cloud" && response["finished"] == true {
				id := response["request"].(uint64)
				if cancel := pending[id]; cancel != nil {
					cancel()
					delete(pending, id)
					delete(reads, id)
				}
			}
			if out.Encode(response) != nil {
				return ""
			}
		case c, ok := <-commands:
			if !ok || c.Op == "quit" {
				return ""
			}
			switch c.Op {
			case "limits":
				limits = c
				cloud.SetLimit(down, c.Download)
				cloud.SetLimit(up, c.Upload)
				for _, j := range jobs {
					if limits.NoUpload {
						j.t.DisallowDataUpload()
					} else {
						j.t.AllowDataUpload()
					}
				}
			case "video_read":
				if ch := reads[c.Request]; ch != nil {
					select {
					case ch <- c.Offset:
					default:
						pending[c.Request]()
					}
				}
			case "cancel_cloud":
				if cancel := pending[c.Request]; cancel != nil {
					cancel()
				}
			case "cloud":
				ctx, cancel := context.WithCancel(context.Background())
				pending[c.Request] = cancel
				if c.Task.Action == "video" {
					ch := make(chan int64, 1)
					reads[c.Request], c.Task.Reads = ch, ch
				}
				go func(c command) {
					if c.Task.Volume >= uint(len(roots)) {
						select {
						case responses <- event{"event": "cloud", "request": c.Request, "finished": true, "error": "Volume indisponible."}:
						case <-done:
						}
						return
					}
					cloud.Run(ctx, c.Task, client, c.Task.Transport(network.DialContext, directS3.DialContext), roots[c.Task.Volume], func(e cloud.Event) {
						e["event"] = "cloud"
						e["request"] = c.Request
						select {
						case responses <- e:
						case <-done:
						}
					})
				}(c)
			case "fetch":
				go func(c command) {
					result := event{"event": "fetched", "request": c.Request, "response": fetch(c, network.DialContext)}
					select {
					case responses <- result:
					case <-done:
					}
				}(c)
			case "stop", "release":
				stop(c.ID)
				if c.Op == "release" && out.Encode(event{"event": "released", "id": c.ID}) != nil {
					return ""
				}
			case "start":
				stop(c.ID)
				spec, err := specFor(c)
				failure := event{"event": "failed", "id": c.ID}
				if err == nil && c.Volume < uint(len(roots)) {
					if store, err := jobStorage(roots[c.Volume], c); err == nil {
						spec.DisallowDataUpload = limits.NoUpload
						spec.Storage = store
						t, _, e := client.AddTorrentSpec(spec)
						if e == nil {
							t.SetOnWriteChunkError(func(err error) {
								store.fail(err)
								t.DisallowDataDownload()
							})
							jobs[c.ID] = &job{legacy: c.Legacy, t: t, files: store, started: time.Now()}
							continue
						}
						if cloud.IsDiskFull(e) {
							failure = writeFailure(c.ID, e)
						}
						store.Close()
					} else {
						failure = writeFailure(c.ID, err)
					}
				}
				if out.Encode(failure) != nil {
					return ""
				}
			}
		case now := <-tick.C:
			if lastInbound != nil {
				last := lastInbound()
				if last.IsZero() {
					last = started
				}
				if now.Sub(last) > 60*time.Second {
					return "disconnected"
				}
			}
			for id, j := range jobs {
				progress, finished := j.report(id, now)
				// Release file handles before the host moves a finished directory.
				if finished {
					stop(id)
				}
				if progress != nil && out.Encode(progress) != nil {
					return ""
				}
			}
		}
	}
}

func main() {
	in := bufio.NewScanner(os.Stdin)
	in.Buffer(make([]byte, 64*1024), 24*1024*1024)
	out := json.NewEncoder(os.Stdout)
	if reason := run(os.Args[1:], in, out); reason != "" {
		_ = out.Encode(event{"event": "fatal", "reason": reason})
	}
}
