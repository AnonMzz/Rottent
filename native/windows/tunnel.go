// OpenVPN is pinned to the numeric endpoint selected by Rust. Peers, DHT,
// trackers and their DNS use the in-memory stack, separate from S3 HTTPS.
package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"net"
	"net/netip"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/anacrolix/dht/v2"
	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/dialer"
	"github.com/anacrolix/torrent/storage"
	openvpn "github.com/n0madic/go-openvpn"
	"github.com/n0madic/go-openvpn/pkg/netstack"
	"github.com/n0madic/go-openvpn/pkg/ovpn"
	"golang.org/x/time/rate"
	"gvisor.dev/gvisor/pkg/tcpip"
	"gvisor.dev/gvisor/pkg/tcpip/adapters/gonet"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv4"
)

func connect(proto string, ip netip.Addr, port uint16, profile, auth string) (*openvpn.Client, string) {
	// The Rust importer strips routes, scripts, external files and all remote
	// directives. Reconstruct the one endpoint here, never a fallback remote.
	cfg := fmt.Sprintf("client\ndev tun\nproto %s\nremote %s %d\nremote-cert-tls server\n", proto, ip, port)
	opts := ovpn.ParseOptions{InlineOnly: true, AllowNoServerIdentity: true, StrictDirectives: true}
	if auth != "" {
		fields := strings.Split(auth, "\n")
		if len(fields) != 3 || fields[2] != "" {
			return nil, "auth"
		}
		opts.Username, opts.Password = fields[0], fields[1]
		cfg += "auth-user-pass\n"
	}
	parsed, err := ovpn.Parse(strings.NewReader(cfg+profile), &opts)
	if err != nil || parsed.Config.TLSConfig.RootCAs == nil || len(parsed.Remotes) != 1 ||
		parsed.Config.RemoteAddr != netip.AddrPortFrom(ip, port).String() || parsed.Config.Network != proto {
		return nil, "unsupported"
	}
	// IP-based OpenVPN profiles use the supplied CA and server EKU. If the
	// profile specifies a server name the parser enforces that identity too.
	t := parsed.Config.TLSConfig
	if t.InsecureSkipVerify && t.VerifyConnection == nil {
		return nil, "cert"
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	client, err := openvpn.Dial(ctx, parsed.Config)
	if err == nil {
		return client, ""
	}
	var cert *tls.CertificateVerificationError
	var ca x509.UnknownAuthorityError
	var invalid x509.CertificateInvalidError
	if errors.Is(err, openvpn.ErrAuthFailed) {
		return nil, "auth"
	}
	if errors.As(err, &cert) || errors.As(err, &ca) || errors.As(err, &invalid) || strings.Contains(err.Error(), "x509:") {
		return nil, "cert"
	}
	if ctx.Err() != nil {
		return nil, "timeout"
	}
	return nil, "openvpn"
}

type tunnel struct {
	stack    *netstack.Net
	resolver *net.Resolver
}

func newTunnel(stack *netstack.Net) *tunnel {
	resolver := &net.Resolver{PreferGo: true, Dial: func(ctx context.Context, network, _ string) (net.Conn, error) {
		// Ignore system nameserver addresses. Even TCP DNS stays in the tunnel.
		return stack.DialContext(ctx, network, "1.1.1.1:53")
	}}
	return &tunnel{stack: stack, resolver: resolver}
}

func (t *tunnel) lookup(ctx context.Context, host string) (netip.Addr, error) {
	if ip, err := netip.ParseAddr(host); err == nil {
		if ip.Is4() {
			return ip, nil
		}
		return netip.Addr{}, errors.New("IPv4 only")
	}
	ips, err := t.resolver.LookupNetIP(ctx, "ip4", host+".")
	if err != nil || len(ips) == 0 {
		return netip.Addr{}, errors.New("tunnel DNS unavailable")
	}
	return ips[0].Unmap(), nil
}

func (t *tunnel) DialContext(ctx context.Context, network, addr string) (net.Conn, error) {
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		return nil, err
	}
	ip, err := t.lookup(ctx, host)
	if err != nil {
		return nil, err
	}
	return t.stack.DialContext(ctx, network, net.JoinHostPort(ip.String(), port))
}

func (t *tunnel) packet(network, addr string) (net.PacketConn, error) {
	if network != "udp" && network != "udp4" {
		return nil, errors.New("UDP4 only")
	}
	_, port, err := net.SplitHostPort(addr)
	if err != nil {
		return nil, err
	}
	p, err := strconv.ParseUint(port, 10, 16)
	if err != nil {
		return nil, err
	}
	local := tcpip.FullAddress{Addr: tcpip.AddrFrom4(t.stack.LocalIP().As4()), Port: uint16(p)}
	return gonet.DialUDP(t.stack.Stack(), &local, nil, ipv4.ProtocolNumber)
}

func (t *tunnel) bootstrap(_ string) dht.StartingNodesGetter {
	return func() ([]dht.Addr, error) {
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		var nodes []dht.Addr
		for _, host := range []string{"router.bittorrent.com", "router.utorrent.com", "dht.transmissionbt.com"} {
			if ip, err := t.lookup(ctx, host); err == nil {
				nodes = append(nodes, dht.NewAddr(&net.UDPAddr{IP: ip.AsSlice(), Port: 6881}))
			}
		}
		if len(nodes) == 0 {
			return nil, errors.New("DHT unavailable")
		}
		return nodes, nil
	}
}

func (t *tunnel) config(files storage.ClientImpl) *torrent.ClientConfig {
	cfg := torrent.NewDefaultClientConfig()
	cfg.DefaultStorage = files
	cfg.DisableIPv6 = true
	cfg.NoDefaultPortForwarding = true
	cfg.LocalServiceDiscovery = nil
	cfg.DisableWebtorrent = true
	cfg.DisableWebseeds = true
	cfg.HTTPProxy = nil
	cfg.HTTPDialContext = t.DialContext
	cfg.TrackerDialContext = t.DialContext
	cfg.TrackerListenPacket = t.packet
	cfg.LookupTrackerIp = func(u *url.URL) ([]net.IP, error) {
		ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
		defer cancel()
		ip, err := t.lookup(ctx, u.Hostname())
		if err != nil {
			return nil, err
		}
		return []net.IP{net.IP(ip.AsSlice())}, nil
	}
	// No OS listener or default peer dialer. DHT and uTP share a gVisor UDP socket.
	cfg.DisableTCP = true
	cfg.ListenPort = 0
	cfg.ListenPacket = t.packet
	cfg.DhtStartingNodes = t.bootstrap
	return cfg
}

func (t *tunnel) start(files storage.ClientImpl, down, up *rate.Limiter) (*torrent.Client, error) {
	// UDP trackers in the torrent library use net.ResolveUDPAddr. Ensure that
	// any library lookup takes the same tunnel-only resolver, even on failure.
	net.DefaultResolver = t.resolver
	cfg := t.config(files)
	cfg.DownloadRateLimiter, cfg.UploadRateLimiter = down, up
	client, err := torrent.NewClient(cfg)
	if err != nil {
		return nil, err
	}
	client.AddDialer(dialer.WithNetwork{Network: "tcp4", Dialer: t})
	return client, nil
}
