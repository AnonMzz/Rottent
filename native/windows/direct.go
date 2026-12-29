package main

import (
	"context"
	"net"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/storage"
	"golang.org/x/time/rate"
)

type sessionNetwork interface {
	DialContext(context.Context, string, string) (net.Conn, error)
	start(storage.ClientImpl, *rate.Limiter, *rate.Limiter) (*torrent.Client, error)
}

type directNetwork struct{ net.Dialer }

func (d *directNetwork) config(files storage.ClientImpl) *torrent.ClientConfig {
	cfg := torrent.NewDefaultClientConfig()
	cfg.DefaultStorage = files
	cfg.ListenPort = 0
	cfg.DisableIPv6 = true
	cfg.NoDefaultPortForwarding = true
	cfg.DisableWebtorrent = true
	cfg.DisableWebseeds = true
	cfg.LocalServiceDiscovery = nil
	cfg.HTTPProxy = nil
	cfg.HTTPDialContext = d.DialContext
	cfg.TrackerDialContext = d.DialContext
	return cfg
}

func (d *directNetwork) start(files storage.ClientImpl, down, up *rate.Limiter) (*torrent.Client, error) {
	cfg := d.config(files)
	cfg.DownloadRateLimiter, cfg.UploadRateLimiter = down, up
	return torrent.NewClient(cfg)
}
