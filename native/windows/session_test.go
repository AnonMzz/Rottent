package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"net/netip"
	"strings"
	"testing"
	"time"
)

func TestNoFallbackTransport(t *testing.T) {
	tun := newTunnel(nil)
	cfg := tun.config(nil)
	if !cfg.DisableTCP || cfg.ListenPacket == nil || cfg.TrackerListenPacket == nil ||
		cfg.HTTPDialContext == nil || cfg.TrackerDialContext == nil || cfg.HTTPProxy != nil ||
		!cfg.DisableWebseeds || !cfg.DisableWebtorrent || !cfg.NoDefaultPortForwarding ||
		cfg.LocalServiceDiscovery != nil || !cfg.DisableIPv6 || !tun.resolver.PreferGo || tun.resolver.Dial == nil {
		t.Fatal("all network paths must use the tunnel")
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
