package main

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/anacrolix/torrent/metainfo"
	openvpn "github.com/n0madic/go-openvpn"
)

func TestDiskFailure(t *testing.T) {
	codes := []syscall.Errno{syscall.ENOSPC, syscall.EDQUOT}
	if runtime.GOOS == "windows" {
		codes = append(codes, 39, 112, 1295)
	}
	for _, code := range append(codes, syscall.EACCES) {
		files := &jobFiles{failed: make(chan error, 1)}
		files.fail(&os.PathError{Op: "write", Path: "private.bin", Err: code})
		j := job{files: files}
		report, stop := j.report("job", time.Now())
		want := "disk_full"
		if code == syscall.EACCES {
			want = "write"
		}
		if !stop || report["event"] != "failed" || report["reason"] != want || len(report) != 3 {
			t.Errorf("%v: %v", code, report)
		}
	}
}

func TestNoFallbackTransport(t *testing.T) {
	tun := newTunnel(nil)
	cfg := tun.config(nil)
	if !cfg.DisableTCP || cfg.ListenPacket == nil || cfg.TrackerListenPacket == nil ||
		cfg.HTTPDialContext == nil || cfg.TrackerDialContext == nil || cfg.HTTPProxy != nil ||
		!cfg.DisableWebseeds || !cfg.DisableWebtorrent || !cfg.NoDefaultPortForwarding ||
		cfg.LocalServiceDiscovery != nil || !cfg.DisableIPv6 || !tun.resolver.PreferGo || tun.resolver.Dial == nil {
		t.Fatal("all torrent network paths must use the tunnel")
	}
	if _, err := tun.packet("udp6", "[::]:0"); err == nil {
		t.Fatal("unexpected IPv6 socket")
	}
	var c command
	c.ID = strings.Repeat("a", 40)
	c.Source.Magnet = "magnet:?xt=urn:btih:" + c.ID + "&tr=wss%3A%2F%2Fexample.org&xs=http%3A%2F%2Fexample.org&x.pe=example.org:80"
	spec, err := specFor(c)
	if err != nil || len(spec.Sources)+len(spec.Webseeds)+len(spec.PeerAddrs)+len(spec.Trackers[0]) != 0 {
		t.Fatal("unexpected external source", err)
	}
	c.ID = strings.Repeat("b", 40)
	if _, err := specFor(c); err == nil {
		t.Fatal("accepted mismatched hash")
	}
}

func TestInvalidProfileNeverBecomesReady(t *testing.T) {
	out := bytes.Buffer{}
	reason := run([]string{t.TempDir(), "192.0.2.1", "1194", "udp"}, bufio.NewScanner(strings.NewReader("udp\n!!!\n\n")), json.NewEncoder(&out))
	if reason != "profile" || out.Len() != 0 {
		t.Fatal(reason, out.String())
	}
	if _, reason = connect("tcp", netip.MustParseAddr("192.0.2.1"), 443, "ca secret.pem\n", ""); reason != "unsupported" {
		t.Fatal(reason)
	}
}

func TestPeerCounters(t *testing.T) {
	now := time.Now()
	down, up := (counter{100, 10, now}).rates(counter{400, 60, now.Add(500 * time.Millisecond)})
	if down != 600 || up != 100 {
		t.Fatal(down, up)
	}
}

// Exercise the OpenVPN datagram path on Windows itself.
func TestOpenVPNUDPTransport(t *testing.T) {
	server, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		t.Fatal(err)
	}
	defer server.Close()
	client, err := net.DialUDP("udp4", nil, server.LocalAddr().(*net.UDPAddr))
	if err != nil {
		t.Fatal(err)
	}
	transport := openvpn.NewDatagramTransport(client)
	defer transport.Close()
	ctx, cancel := context.WithTimeout(t.Context(), 3*time.Second)
	defer cancel()
	deadline, _ := ctx.Deadline()
	if err := server.SetDeadline(deadline); err != nil {
		t.Fatal(err)
	}
	payload := []byte("loopback-test")
	if err := transport.WritePacket(ctx, payload); err != nil {
		t.Fatal(err)
	}
	var packet [128]byte
	n, source, err := server.ReadFromUDP(packet[:])
	if err != nil {
		t.Fatal(err)
	}
	if _, err := server.WriteToUDP(packet[:n], source); err != nil {
		t.Fatal(err)
	}
	response, err := transport.ReadPacket(ctx)
	if err != nil || !bytes.Equal(payload, response) {
		t.Fatal("UDP round trip failed", err)
	}
}

func TestNamedJobFolders(t *testing.T) {
	root := t.TempDir()
	for _, bad := range []string{"", "..", "../escape", "A/B", "C:\\path", ".hidden", "missing"} {
		if _, err := jobStorage(root, command{Directory: bad}); err == nil {
			t.Fatalf("unexpected folder %q", bad)
		}
	}
	for _, legacy := range []bool{false, true} {
		dir := "Démo"
		if legacy {
			dir = "Ancien"
		}
		if err := os.Mkdir(filepath.Join(root, dir), 0700); err != nil {
			t.Fatal(err)
		}
		store, err := jobStorage(root, command{Directory: dir, Legacy: legacy})
		if err != nil {
			t.Fatal(err)
		}
		info := metainfo.Info{Name: "Démo", PieceLength: 16384, Files: []metainfo.FileInfo{{Path: []string{"docs", "test.txt"}}}}
		files, err := store.OpenTorrent(t.Context(), &info, metainfo.Hash{})
		if err != nil {
			t.Fatal(err)
		}
		if err := files.Close(); err != nil {
			t.Fatal(err)
		}
		if err := store.Close(); err != nil {
			t.Fatal(err)
		}
		want := filepath.Join(root, dir)
		if legacy {
			want = filepath.Join(want, "Démo")
		}
		if _, err := os.Stat(filepath.Join(want, "docs", "test.txt")); err != nil {
			t.Fatal(err)
		}
	}
}
