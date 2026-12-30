// Runs unprivileged in the macOS session guest. Stdin is kept open by the
// engine so that cancelling a request also cancels the HTTP/torrent streams.
package main

import (
	"context"
	"encoding/json"
	"io"
	"os"
	"strconv"

	"rottent.local/session/cloud"
)

func main() {
	if _, err := os.Stat("/sys/class/net/tun0"); err != nil || os.Getuid() == 0 {
		os.Exit(1)
	}
	var cmd struct {
		Request uint64
		Task    cloud.Task
	}
	input := json.NewDecoder(os.Stdin)
	if input.Decode(&cmd) != nil {
		os.Exit(1)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	if cmd.Task.Action == "video" {
		offsets := make(chan cloud.VideoRead, 1)
		cmd.Task.Reads = offsets
		go func() {
			defer cancel()
			for {
				var off cloud.VideoRead
				if input.Decode(&off) != nil {
					return
				}
				select {
				case offsets <- off:
				case <-ctx.Done():
					return
				}
			}
		}()
	} else if cmd.Task.Action == "put" {
		limiter := cloud.NewLimiter(cmd.Task.Download)
		cmd.Task.Limiter = limiter
		go func() {
			defer cancel()
			for {
				var bps uint32
				if input.Decode(&bps) != nil {
					return
				}
				cloud.SetLimit(limiter, bps)
			}
		}()
	} else {
		go func() { io.Copy(io.Discard, os.Stdin); cancel() }()
	}
	root := "/downloads"
	if cmd.Task.Multi {
		root += "/" + strconv.FormatUint(uint64(cmd.Task.Volume), 10)
	}
	out := json.NewEncoder(os.Stdout)
	cloud.Run(ctx, cmd.Task, nil, cmd.Task.Transport(nil, directS3(cmd.Request)), root, func(e cloud.Event) {
		e["event"] = "cloud"
		e["request"] = cmd.Request
		if out.Encode(e) != nil {
			cancel()
		}
	})
}
