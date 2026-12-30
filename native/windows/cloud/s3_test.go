package cloud

import (
	"bytes"
	"context"
	"encoding/json"
	"encoding/xml"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/bencode"
	"github.com/anacrolix/torrent/metainfo"
)

func TestRemainingSeconds(t *testing.T) {
	for _, c := range []struct{ received, sent, down, up, want int64 }{
		{10, 0, 3, 0, 30},   // first PUT not started
		{40, 30, 2, 10, 30}, // torrent slower
		{40, 30, 8, 2, 35},  // S3 slower
		{94, 70, 0, 3, 10},  // full buffer
		{100, 91, 0, 2, 5},  // last PUT
		{100, 100, 0, 2, 0},
		{0, 0, 0, 0, 0},
	} {
		if got := remainingSeconds(100, c.received, c.sent, c.down, c.up); got != c.want {
			t.Errorf("%+v: got %d", c, got)
		}
	}
}

func TestLocalDiskFull(t *testing.T) {
	err := fmt.Errorf("write: %w", &os.PathError{Op: "write", Path: "secret", Err: syscall.ENOSPC})
	if diskError(err) != errDiskFull || diskError(os.ErrPermission) == errDiskFull {
		t.Fatal("incorrect local disk error")
	}
}

func TestS3Routes(t *testing.T) {
	vpn, direct := errors.New("tunnel"), errors.New("direct")
	fail := func(err error) Dialer {
		return func(context.Context, string, string) (net.Conn, error) { return nil, err }
	}
	for action, want := range map[string]error{"put": direct, "get": vpn, "video": direct, "list": vpn, "delete": vpn} {
		tr := Task{Action: action}.Transport(fail(vpn), fail(direct))
		if _, err := tr.DialContext(t.Context(), "tcp", "example.test:443"); err != want {
			t.Errorf("%s used %v, want %v", action, err, want)
		}
	}
	task := Task{Action: "put"}
	missing := task.Transport(fail(vpn), nil)
	if _, err := missing.DialContext(t.Context(), "tcp", "example.test:443"); err == nil || err == vpn {
		t.Fatal("missing direct route must stop the upload")
	}
	endpoint, _ := url.Parse("https://store.example.test")
	wire := &uploadTransport{Transport: task.Transport(fail(vpn), fail(direct)), endpoint: endpoint}
	for _, target := range []string{"http://store.example.test", "https://store.example.test:8443", "https://other.example.test"} {
		req, err := http.NewRequest(http.MethodPut, target, nil)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := wire.RoundTrip(req); err != errPath {
			t.Errorf("unexpected redirect to %s: %v", target, err)
		}
	}
}

func TestWindowPressure(t *testing.T) {
	m := memory{width: 2, slots: map[int]*slot{0: {}, 1: {complete: true}}}
	if m.full() {
		t.Fatal("a missing head piece is not upload backpressure")
	}
	m.slots[0].complete = true
	if !m.full() {
		t.Fatal("verified window must signal backpressure")
	}
	delete(m.slots, 0)
	if m.full() {
		t.Fatal("window still reported full after freeing a slot")
	}
}

func TestPrefetchBeforeNextRead(t *testing.T) {
	// Ten pieces, eight in the 64 MiB window. Simulate an S3 writer that
	// consumes one complete part and then blocks waiting for a receipt.
	const size = 8 << 20
	info := metainfo.Info{Name: "test", PieceLength: size, Length: 10 * size, Pieces: make([]byte, 10*20)}
	raw, err := bencode.Marshal(info)
	if err != nil {
		t.Fatal(err)
	}
	spec, err := torrent.TorrentSpecFromMetaInfoErr(&metainfo.MetaInfo{InfoBytes: raw})
	if err != nil {
		t.Fatal(err)
	}
	m := &memory{}
	spec.Storage = m
	spec.DisableInitialPieceCheck = true
	tr, _, err := local(t, t.TempDir(), false).AddTorrentSpec(spec)
	if err != nil {
		t.Fatal(err)
	}
	defer tr.Drop()
	m.mu.Lock()
	first := m.at(0)
	first.data, first.complete = make([]byte, size), true
	first.data[1] = 123
	close(first.ready)
	m.mu.Unlock()
	r := stream{ctx: t.Context(), t: tr, m: m}
	if _, err := io.CopyN(io.Discard, &r, size); err != nil {
		t.Fatal(err)
	}
	for i, want := range []torrent.PiecePriority{
		torrent.PiecePriorityNow, torrent.PiecePriorityNext, torrent.PiecePriorityHigh,
		torrent.PiecePriorityNormal, torrent.PiecePriorityNormal, torrent.PiecePriorityNormal,
		torrent.PiecePriorityNormal, torrent.PiecePriorityNormal, torrent.PiecePriorityNone,
	} {
		if got := tr.Piece(i + 1).State().Priority; got != want {
			t.Errorf("piece %d priority %d, want %d", i+1, got, want)
		}
	}
	next := piece{m, info.Piece(8)}
	if _, err := next.WriteAt([]byte{7}, 0); err != nil {
		t.Fatal(err)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if buf := m.slots[8].data; &buf[0] != &first.data[0] || buf[0] != 7 || buf[1] != 0 || m.spare != nil {
		t.Error("consumed piece was not cleared and reused")
	}
}

// Tiny path-style HTTPS S3 fixture. Never use developer credentials or DNS.
type bucket struct {
	mu      sync.Mutex
	objects map[string][]byte
	pending map[int][]byte
	puts    []int
	starts  int
	marker  string
	expired bool
	aborted bool
}

func (b *bucket) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if !strings.HasPrefix(r.Header.Get("Authorization"), "AWS4-HMAC-SHA256 ") {
		w.WriteHeader(403)
		return
	}
	k := strings.TrimPrefix(r.URL.Path, "/fixture/")
	q := r.URL.Query()
	w.Header().Set("ETag", `"etag"`)
	switch {
	case r.Method == "POST" && q.Has("uploads"):
		b.pending = map[int][]byte{}
		b.starts++
		b.expired = false
		b.marker = r.Header.Get("X-Amz-Meta-Rottent-Upload")
		fmt.Fprint(w, "<InitiateMultipartUploadResult><UploadId>fixture-id</UploadId></InitiateMultipartUploadResult>")
	case r.Method == "PUT":
		data, _ := io.ReadAll(r.Body)
		if q.Has("partNumber") {
			n, _ := strconv.Atoi(q.Get("partNumber"))
			b.pending[n] = data
			b.puts = append(b.puts, n)
			w.Header().Set("ETag", fmt.Sprintf(`"etag-%d"`, n))
		} else {
			b.objects[k] = data
		}
	case r.Method == "POST":
		var result []byte
		for i := 1; i <= len(b.pending); i++ {
			result = append(result, b.pending[i]...)
		}
		b.objects[k] = result
		b.pending = nil
		fmt.Fprint(w, "<CompleteMultipartUploadResult><Bucket>fixture</Bucket><Key>object</Key><ETag>etag</ETag></CompleteMultipartUploadResult>")
	case r.Method == "DELETE":
		if q.Has("uploadId") {
			b.aborted = true
		} else {
			delete(b.objects, k)
		}
		w.WriteHeader(204)
	case r.Method == "HEAD":
		if data, ok := b.objects[k]; ok {
			w.Header().Set("X-Amz-Meta-Rottent-Upload", b.marker)
			w.Header().Set("Last-Modified", time.Now().UTC().Format(http.TimeFormat))
			w.Header().Set("Content-Length", fmt.Sprint(len(data)))
		} else {
			w.WriteHeader(404)
		}
	case q.Has("uploadId"):
		if b.expired || b.pending == nil {
			w.WriteHeader(404)
			fmt.Fprint(w, "<Error><Code>NoSuchUpload</Code></Error>")
			return
		}
		fmt.Fprint(w, "<ListPartsResult>")
		marker, _ := strconv.Atoi(q.Get("part-number-marker"))
		for i := marker + 1; i <= len(b.pending); i++ {
			fmt.Fprintf(w, `<Part><PartNumber>%d</PartNumber><ETag>"etag-%d"</ETag><Size>%d</Size></Part>`, i, i, len(b.pending[i]))
			if i < len(b.pending) {
				fmt.Fprint(w, "<IsTruncated>true</IsTruncated>")
				break
			}
		}
		fmt.Fprint(w, "</ListPartsResult>")
	case q.Has("list-type"):
		fmt.Fprint(w, "<ListBucketResult>")
		for key, data := range b.objects {
			fmt.Fprint(w, "<Contents><Key>")
			xml.EscapeText(w, []byte(key))
			fmt.Fprintf(w, "</Key><Size>%d</Size></Contents>", len(data))
		}
		fmt.Fprint(w, "</ListBucketResult>")
	default:
		data := b.objects[k]
		w.Header().Set("Last-Modified", time.Now().UTC().Format(http.TimeFormat))
		w.Header().Set("Content-Length", fmt.Sprint(len(data)))
		w.Write(data)
	}
}

func local(t *testing.T, dir string, seed bool) *torrent.Client {
	cfg := torrent.NewDefaultClientConfig()
	cfg.DisableIPv6 = true
	cfg.DisableUTP = true
	cfg.NoDHT = true
	cfg.NoDefaultPortForwarding = true
	cfg.DisableWebtorrent = true
	cfg.Seed = seed
	cfg.DataDir = dir
	if !seed {
		cfg.DefaultStorage = &memory{}
	}
	cfg.ListenHost = func(string) string { return "127.0.0.1" }
	cfg.ListenPort = 0
	cl, e := torrent.NewClient(cfg)
	if e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() { cl.Close() })
	return cl
}

func TestCloudRoundTrip(t *testing.T) {
	b := &bucket{objects: map[string][]byte{}}
	srv := httptest.NewTLSServer(b)
	defer srv.Close()
	root := t.TempDir()
	seed := t.TempDir()
	dir := filepath.Join(seed, "sample")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	files := map[string][]byte{"a.txt": []byte("part of first piece"), "b.bin": bytes.Repeat([]byte("hello"), 3500000), "empty": {}}
	for name, data := range files {
		if e := os.WriteFile(filepath.Join(dir, name), data, 0600); e != nil {
			t.Fatal(e)
		}
	}
	info := metainfo.Info{PieceLength: 256 << 10}
	if e := info.BuildFromFilePath(dir); e != nil {
		t.Fatal(e)
	}
	raw, _ := bencode.Marshal(info)
	mi := &metainfo.MetaInfo{InfoBytes: raw}
	var src bytes.Buffer
	mi.Write(&src)
	seeder := local(t, seed, true)
	_, e := seeder.AddTorrent(mi)
	if e != nil {
		t.Fatal(e)
	}
	client := local(t, root, false)
	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()
	q := Task{Action: "put", Source: Source{Torrent: src.Bytes()}, ID: mi.HashInfoBytes().HexString(), Prefix: "test/", Config: Config{
		Endpoint: srv.URL, Region: "auto", Access: "mock", Secret: "mock-secret", Bucket: "fixture", Encrypt: true, Password: "chosen passphrase",
	}}
	run := func() Event {
		result := Event{}
		connected := false
		err := q.run(ctx, client, srv.Client().Transport.(*http.Transport).Clone(), root, func(e Event) {
			if q.Action == "put" && !connected {
				connected = true
				tr, _ := client.Torrent(mi.HashInfoBytes())
				tr.AddClientPeer(seeder)
			}
		}, result)
		if err != nil {
			result["error"] = err
		}
		return result
	}
	check := func() Event {
		t.Helper()
		e := run()
		if e["error"] != nil {
			t.Fatalf("%s: %v", q.Action, e)
		}
		return e
	}
	check()
	if ls, _ := os.ReadDir(root); len(ls) > 0 {
		t.Fatal("download wrote to disk", ls)
	}
	q.Action = "list"
	entries := check()["objects"].([]Event)
	if len(entries) != len(files) {
		t.Fatalf("bad list %v", entries)
	}
	keys := map[string]string{}
	for _, obj := range entries {
		key := obj["key"].(string)
		name, ok := obj["name"].(string)
		if !ok {
			t.Fatalf("missing name %v", obj)
		}
		keys[name] = key
		b.mu.Lock()
		data := b.objects[key]
		b.mu.Unlock()
		if strings.Contains(key, "sample") || bytes.Contains(data, []byte("sample/")) {
			t.Fatal("plaintext path on S3")
		}
	}
	q.Config.Password = "wrong"
	for _, obj := range check()["objects"].([]Event) {
		if obj["name"] != nil {
			t.Fatal("decrypted name with invalid key")
		}
	}
	q.Config.Password = "chosen passphrase"
	q.Output = ".rottent-test"
	os.Mkdir(filepath.Join(root, q.Output), 0700)
	path := filepath.Join(root, q.Output, "data")
	for name, data := range files {
		q.Action = "get"
		q.Key = keys["sample/"+name]
		if q.Key == "" {
			t.Fatal("missing encrypted path", name)
		}
		if name == "b.bin" {
			q.Config.Password = "wrong"
			if run()["error"] == nil {
				t.Fatal("accepted wrong key")
			}
			if _, err := os.Stat(path); !os.IsNotExist(err) {
				t.Fatal("left partial file")
			}
			q.Config.Password = "chosen passphrase"
		}
		if check()["name"] != "sample/"+name {
			t.Fatal("wrong name on restore")
		}
		got, err := os.ReadFile(path)
		if err != nil || !bytes.Equal(got, data) {
			t.Fatalf("mismatch %s %d vs %d: %v", name, len(got), len(data), err)
		}
		os.Remove(path)
		q.Action = "delete"
		check()
	}
	q.Action = "list"
	if len(check()["objects"].([]Event)) != 0 {
		t.Fatal("delete failed")
	}
	// Resume with the first file already acknowledged on both destinations.
	q.Action = "put"
	q.Mirror = "copy"
	q.Config.Encrypt = false
	q.Completed = 1
	os.Mkdir(filepath.Join(root, "copy"), 0700)
	os.WriteFile(filepath.Join(root, "copy", "a.txt"), files["a.txt"], 0600)
	check()
	for name, want := range files {
		data, e := os.ReadFile(filepath.Join(root, "copy", name))
		if e != nil || !bytes.Equal(data, want) {
			t.Fatalf("mirror %q: %v", name, e)
		}
		b.mu.Lock()
		copy, ok := b.objects["test/sample/"+name]
		b.mu.Unlock()
		if name == "a.txt" && ok || name != "a.txt" && (!ok || !bytes.Equal(copy, want)) {
			t.Fatalf("unexpected object %s", name)
		}
	}
}

func TestTamper(t *testing.T) {
	body, n, e := encrypt(bytes.NewReader(make([]byte, 150000)), 150000, "pass", "dir/Test 文件.bin")
	if e != nil {
		t.Fatal(e)
	}
	b, e := io.ReadAll(body)
	if e != nil || int64(len(b)) != n {
		t.Fatal(e)
	}
	for _, sample := range [][]byte{b[:len(b)-1], b} {
		sample[len(sample)-1] ^= 1
		rd, _, err := decrypt(bytes.NewReader(sample), "pass")
		if err == nil {
			_, err = io.Copy(io.Discard, rd)
		}
		if err == nil {
			t.Fatal("accepted damaged ciphertext")
		}
	}
}

func TestResumeAfterRestart(t *testing.T) {
	for _, sealed := range []bool{false, true} {
		t.Run(fmt.Sprintf("sealed=%t", sealed), func(t *testing.T) {
			b := &bucket{objects: map[string][]byte{}}
			srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.URL.Query().Get("partNumber") == "1" {
					time.Sleep(650 * time.Millisecond)
				}
				b.ServeHTTP(w, r)
			}))
			defer srv.Close()
			seed, root := t.TempDir(), t.TempDir()
			name := filepath.Join(seed, "movie.bin")
			plain := make([]byte, 3*chunk+599)
			for i := range plain {
				plain[i] = byte(i % 251)
			}
			if e := os.WriteFile(name, plain, 0600); e != nil {
				t.Fatal(e)
			}
			info := metainfo.Info{PieceLength: 1 << 20}
			if e := info.BuildFromFilePath(name); e != nil {
				t.Fatal(e)
			}
			raw, _ := bencode.Marshal(info)
			mi := &metainfo.MetaInfo{InfoBytes: raw}
			var src bytes.Buffer
			mi.Write(&src)
			seeder := local(t, seed, true)
			if _, err := seeder.AddTorrent(mi); err != nil {
				t.Fatal(err)
			}
			q := Task{Action: "put", Source: Source{Torrent: src.Bytes()}, ID: mi.HashInfoBytes().HexString(), Prefix: "test/", Config: Config{Endpoint: srv.URL, Region: "auto", Access: "mock", Secret: "mock-secret", Bucket: "fixture", Encrypt: sealed, Password: "chosen"}}
			var saved checkpoint
			var rates bool
			var partial int64
			var receivedMiB int
			run := func(stopAfter int) error {
				ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
				defer cancel()
				client := local(t, root, false)
				connected := false
				return q.run(ctx, client, srv.Client().Transport.(*http.Transport).Clone(), root, func(e Event) {
					if !connected {
						connected = true
						tr, _ := client.Torrent(mi.HashInfoBytes())
						tr.AddClientPeer(seeder)
					}
					if v, ok := e["resume"].(checkpoint); ok {
						saved = v
						partial = e["confirmed"].(int64)
					}
					if e["download"].(int64) > 0 && e["upload"].(int64) > 0 && e["completed"].(int) == 0 {
						rates = true
					}
					if n, ok := e["part"].(int); ok {
						if len(saved.ETags)+1 != n {
							t.Errorf("out of order checkpoint %d", n)
						}
						saved.ETags = append(saved.ETags, e["etag"].(string))
						if n == stopAfter {
							cancel()
						}
					}
					if e["completed"].(int) == 1 {
						tr, _ := client.Torrent(mi.HashInfoBytes())
						stats := tr.Stats()
						receivedMiB = int(stats.BytesReadData.Int64() / info.PieceLength)
					}
				}, Event{})
			}
			if run(2) == nil || len(saved.ETags) != 2 || !rates {
				t.Fatalf("expected interruption with rates, got %d receipts, rates %t", len(saved.ETags), rates)
			}
			// Later PUTs can already be on the server when we pause. Only
			// parts 1 and 2 have durable receipts. Replay 3 and 4 exactly once.
			b.mu.Lock()
			beforeResume := len(b.puts)
			seen := make(map[int]bool)
			for _, n := range b.puts {
				if n < 1 || n > 4 || seen[n] {
					t.Errorf("unexpected requests before resume: %v", b.puts)
				}
				seen[n] = true
			}
			if !seen[1] || !seen[2] {
				t.Errorf("missing confirmed parts before resume: %v", b.puts)
			}
			b.mu.Unlock()
			serialized, _ := json.Marshal(saved)
			if bytes.Contains(serialized, []byte("chosen")) || bytes.Contains(serialized, []byte("movie.bin")) {
				t.Fatal("private data in checkpoint")
			}
			if err := json.Unmarshal(serialized, &q.Resume); err != nil {
				t.Fatal(err)
			}
			if sealed {
				q.Config.Password = "wrong"
				if err := run(0); err != errKey {
					t.Fatalf("unexpected key check: %v", err)
				}
				q.Config.Password = "chosen"
			}
			if err := run(0); err != nil {
				t.Fatal(err)
			}
			if partial != plan(int64(len(plain)), sealed).offset(2) || receivedMiB > 10 {
				t.Fatalf("unexpected offset %d or traffic %d MiB", partial, receivedMiB)
			}
			// A crash can also happen between completion and the final UI save.
			// Replaying the old checkpoint must not replace the completed object.
			if err := run(0); err != nil || receivedMiB != 0 {
				t.Fatalf("already committed: %v, %d MiB", err, receivedMiB)
			}
			if ls, _ := os.ReadDir(root); len(ls) > 0 {
				t.Fatal("content on disk", ls)
			}
			key := "test/movie.bin"
			if sealed {
				key = "test/00000001" + suffix
			}
			b.mu.Lock()
			data := b.objects[key]
			counts := make(map[int]int)
			for _, n := range b.puts[beforeResume:] {
				counts[n]++
			}
			if b.aborted || b.starts != 1 || len(counts) != 2 || counts[3] != 1 || counts[4] != 1 {
				t.Errorf("unexpected requests %v starts %d abort %t", b.puts, b.starts, b.aborted)
			}
			b.mu.Unlock()
			if sealed {
				body, name, err := decrypt(bytes.NewReader(data), q.Config.Password)
				if err != nil || name != "movie.bin" {
					t.Fatal("restore header", err)
				}
				got, err := io.ReadAll(body)
				if err != nil || !bytes.Equal(got, plain) {
					t.Fatal("restore after restart", err)
				}
				data[len(data)-1] ^= 1
				body, _, err = decrypt(bytes.NewReader(data), q.Config.Password)
				if err == nil {
					_, err = io.Copy(io.Discard, body)
				}
				if err == nil {
					t.Fatal("accepted corrupt final segment")
				}
			} else if !bytes.Equal(data, plain) {
				t.Fatal("plain restore mismatch")
			}
			// Missing object and expired upload: only this file should restart.
			b.mu.Lock()
			delete(b.objects, key)
			b.expired = true
			b.mu.Unlock()
			if err := run(1); err == nil || partial != 0 || len(saved.ETags) < 1 || len(saved.ETags) > 2 || saved.Salt == q.Resume.Salt {
				t.Fatalf("expiry: %v, offset %d, parts %d", err, partial, len(saved.ETags))
			}
		})
	}
}

func TestMultipartLimits(t *testing.T) {
	for _, sealed := range []bool{false, true} {
		for _, size := range []int64{chunk + 1, 2*chunk - 1056, 2 * chunk, 10000 * chunk, 5_000_000_000_000} {
			p := plan(size, sealed)
			if p.count() > 10000 || p.offset(p.count()) != size {
				t.Fatal("part count or offset", p)
			}
			var encoded int64
			for i := 0; i < p.count(); i++ {
				n := p.encoded(i)
				if n < 1 || n > 5<<30 || (i < p.count()-1 && (n < 5<<20 || n != p.encoded(0))) {
					t.Fatal("bad part length", p, i, n)
				}
				encoded += n
			}
			if encoded != p.objectSize() || encoded > 5<<40 {
				t.Fatal("bad object size", p)
			}
		}
	}
}

func TestRemoveTransfer(t *testing.T) {
	const prefix = "Rottent/0123456789abcdef0123456789abcdef/"
	for _, encrypted := range []bool{false, true} {
		key := prefix + "film/movie.mp4"
		if encrypted {
			key = prefix + "00000001" + suffix
		}
		b := &bucket{objects: map[string][]byte{key: nil, prefix + "other": nil, "outside": nil}}
		s := httptest.NewTLSServer(b)
		defer s.Close()
		q := Task{Config: Config{Endpoint: s.URL, Region: "auto", Bucket: "fixture", Access: "test", Secret: "test", Encrypt: encrypted}, Action: "purge", Prefix: prefix, Files: []string{"film/movie.mp4", "film/parts.mkv"}, Completed: 1, Resume: &checkpoint{ID: "fixture-id"}}
		run := func(task Task) error {
			return task.run(context.Background(), nil, s.Client().Transport.(*http.Transport).Clone(), "", nil, Event{})
		}
		bad := q
		bad.Prefix = "Rottent/"
		if run(bad) != errPath {
			t.Fatal("unscoped delete")
		}
		if !encrypted {
			bad = q
			bad.Files = []string{q.Files[0], "../other"}
			if run(bad) != errPath {
				t.Fatal("path traversal")
			}
		}
		if b.aborted || len(b.objects) != 3 {
			t.Fatal("invalid task performed writes")
		}
		if err := run(q); err != nil {
			t.Fatal(err)
		}
		b.mu.Lock()
		_, left := b.objects[key]
		if left || len(b.objects) != 2 || !b.aborted {
			t.Error("wrong keys or pending upload")
		}
		b.mu.Unlock()
	}
}
