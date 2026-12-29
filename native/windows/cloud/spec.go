package cloud

import (
	"bytes"
	"errors"
	"net/url"

	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/metainfo"
)

type Source struct {
	Magnet  string
	Torrent []byte
}

func Spec(id string, source Source) (*torrent.TorrentSpec, error) {
	var spec *torrent.TorrentSpec
	var err error
	if source.Magnet != "" {
		spec, err = torrent.TorrentSpecFromMagnetUri(source.Magnet)
	} else {
		mi, e := metainfo.Load(bytes.NewReader(source.Torrent))
		if e != nil {
			return nil, e
		}
		spec, err = torrent.TorrentSpecFromMetaInfoErr(mi)
	}
	if err != nil || spec.InfoHash.HexString() != id {
		return nil, errors.New("invalid torrent")
	}
	// External metadata and web seeds are not required for v1 torrents.
	spec.Sources = nil
	spec.Webseeds = nil
	spec.DhtNodes = nil
	spec.PeerAddrs = nil
	for i, tier := range spec.Trackers {
		allowed := tier[:0]
		for _, raw := range tier {
			u, e := url.Parse(raw)
			if e == nil && u.Hostname() != "" && (u.Scheme == "http" || u.Scheme == "https" || u.Scheme == "udp") {
				allowed = append(allowed, raw)
			}
		}
		spec.Trackers[i] = allowed
	}
	return spec, nil
}
