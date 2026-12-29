package main

import (
	"errors"
	"io"
	"net/http"
	"os"
	"rottent.local/session/cloud"
	"time"
)

// The UI validates each hop. Always use the selected session's dialer.
func fetch(c command, dial cloud.Dialer) any {
	if dial == nil {
		return "unavailable"
	}
	transport := &http.Transport{
		DialContext:        dial,
		DisableKeepAlives:  true,
		DisableCompression: true,
	}
	client := http.Client{
		Transport:     transport,
		Timeout:       30 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	req, err := http.NewRequest(http.MethodGet, c.URL, nil)
	if err != nil || req.URL.User != nil {
		return "unavailable"
	}
	req.Header.Set("User-Agent", "Rottent")
	resp, err := client.Do(req)
	if err != nil {
		if errors.Is(err, os.ErrDeadlineExceeded) || os.IsTimeout(err) {
			return "timeout"
		}
		return "unavailable"
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 == 3 {
		if location := resp.Header.Get("Location"); location != "" && len(location) <= 65536 {
			return event{"redirect": location}
		}
	}
	if resp.StatusCode/100 != 2 {
		return event{"status": resp.StatusCode}
	}
	limit := int64(4 << 20)
	if c.Torrent {
		limit = 16 << 20
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, limit+1))
	if err != nil {
		return "unavailable"
	}
	if int64(len(data)) > limit {
		return "too_large"
	}
	return event{"data": data}
}
