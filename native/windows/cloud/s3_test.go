package cloud

import (
	"bytes"
	"context"
	"encoding/xml"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/bencode"
	"github.com/anacrolix/torrent/metainfo"
)

// Tiny path-style HTTPS S3 fixture. Never use developer credentials or DNS.
type bucket struct {
	mu      sync.Mutex
	objects map[string][]byte
	pending []byte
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
		b.pending = nil
		fmt.Fprint(w, "<InitiateMultipartUploadResult><UploadId>fixture-id</UploadId></InitiateMultipartUploadResult>")
	case r.Method == "PUT":
		data, _ := io.ReadAll(r.Body)
		if q.Has("partNumber") {
			b.pending = append(b.pending, data...)
		} else {
			b.objects[k] = data
		}
	case r.Method == "POST":
		b.objects[k] = b.pending
		fmt.Fprint(w, "<CompleteMultipartUploadResult><Bucket>fixture</Bucket><Key>object</Key><ETag>etag</ETag></CompleteMultipartUploadResult>")
	case r.Method == "DELETE":
		if q.Has("uploadId") {
			b.aborted = true
		} else {
			delete(b.objects, k)
		}
		w.WriteHeader(204)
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
