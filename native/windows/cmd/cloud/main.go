// Runs unprivileged in the macOS session guest. Stdin is kept open by the
// engine so that cancelling a request also cancels the HTTP/torrent streams.
package main

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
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
	if json.NewDecoder(os.Stdin).Decode(&cmd) != nil {
		os.Exit(1)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go func() { io.Copy(io.Discard, os.Stdin); cancel() }()
	root := "/downloads"
	if cmd.Task.Multi {
		root += "/" + strconv.FormatUint(uint64(cmd.Task.Volume), 10)
	}
	out := json.NewEncoder(os.Stdout)
	cloud.Run(ctx, cmd.Task, nil, &http.Transport{}, root, func(e cloud.Event) {
		e["event"] = "cloud"
		e["request"] = cmd.Request
		if out.Encode(e) != nil {
			cancel()
		}
	})
}
