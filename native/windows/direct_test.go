package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/bencode"
	"github.com/anacrolix/torrent/metainfo"
)

func TestDirectRequiresExplicitModeAndPreamble(t *testing.T) {
	root := t.TempDir()
	for _, test := range []struct {
		args []string
		line string
	}{
		{[]string{"--direct", root}, "udp\n"},
		{[]string{"--direct"}, "direct-v1\n"},
		{[]string{root, "192.0.2.1", "1194", "udp"}, "direct-v1\n"},
		{[]string{root}, "direct-v1\n"},
	} {
		var out bytes.Buffer
		if reason := run(test.args, bufio.NewScanner(strings.NewReader(test.line)), json.NewEncoder(&out)); reason != "profile" || out.Len() != 0 {
			t.Fatalf("unexpected session: %s %s", reason, out.String())
		}
	}
	if fetch(command{}, nil) != "unavailable" {
		t.Fatal("missing transport must fail closed")
	}
}

func TestDirectLoopbackTransfer(t *testing.T) {
	root, seed := t.TempDir(), t.TempDir()
	content := bytes.Repeat([]byte("local transfer"), 20000)
	name := "sample.bin"
	if err := os.WriteFile(filepath.Join(seed, name), content, 0600); err != nil {
		t.Fatal(err)
	}
	info := metainfo.Info{PieceLength: 16384}
	if err := info.BuildFromFilePath(filepath.Join(seed, name)); err != nil {
		t.Fatal(err)
	}
	raw, err := bencode.Marshal(info)
	if err != nil {
		t.Fatal(err)
	}
	mi := &metainfo.MetaInfo{InfoBytes: raw}
	var source bytes.Buffer
	if err := mi.Write(&source); err != nil {
		t.Fatal(err)
	}
	c := command{ID: mi.HashInfoBytes().HexString(), Directory: "job"}
	c.Source.Torrent = source.Bytes()
	if err := os.Mkdir(filepath.Join(root, c.Directory), 0700); err != nil {
		t.Fatal(err)
	}
	files, err := jobStorage(root, c)
	if err != nil {
		t.Fatal(err)
	}
	defer files.Close()
	local := func(seeding bool) *torrent.Client {
		cfg := new(directNetwork).config(nil)
		if cfg.DisableTCP || cfg.TrackerDialContext == nil || cfg.HTTPDialContext == nil {
			t.Fatal("missing direct transport")
		}
		cfg.ListenHost = func(string) string { return "127.0.0.1" }
		cfg.NoDHT = true
		cfg.DisableUTP = true
		cfg.Seed = seeding
		if seeding {
			cfg.DataDir = seed
		} else {
			cfg.DefaultStorage = files
		}
		client, err := torrent.NewClient(cfg)
		if err != nil {
			t.Fatal(err)
		}
		return client
	}
	seeder := local(true)
	defer seeder.Close()
	if _, err := seeder.AddTorrent(mi); err != nil {
		t.Fatal(err)
	}
	client := local(false)
	defer client.Close()
	spec, err := specFor(c)
	if err != nil {
		t.Fatal(err)
	}
	tr, _, err := client.AddTorrentSpec(spec)
	if err != nil {
		t.Fatal(err)
	}
	tr.AddClientPeer(seeder)
	j := job{t: tr, files: files, started: time.Now()}
	for {
		update, stop := j.report(c.ID, time.Now())
		if stop {
			if update["finished"] != true {
				t.Fatal(update)
			}
			break
		}
		if time.Since(j.started) > 15*time.Second {
			t.Fatal("local peer timed out", update)
		}
		time.Sleep(30 * time.Millisecond)
	}
	tr.Drop()
	got, err := os.ReadFile(filepath.Join(root, c.Directory, name))
	if err != nil || !bytes.Equal(got, content) {
		t.Fatal("bad transfer", err)
	}
}
