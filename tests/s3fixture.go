// Local HTTPS fixture for tests/tunnel.py. Runs only in the test VPN server.
package main

import (
	"bytes"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"
)

func main() {
	var mu sync.Mutex
	var data []byte
	const key = "demo/00000001.rottent-aes"
	http.HandleFunc("/fixture/", func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		if !strings.HasPrefix(r.Header.Get("Authorization"), "AWS4-HMAC-SHA256 ") {
			w.WriteHeader(403)
			return
		}
		if r.URL.Query().Has("list-type") {
			fmt.Fprint(w, "<ListBucketResult>")
			if data != nil {
				fmt.Fprintf(w, "<Contents><Key>%s</Key><Size>%d</Size></Contents>", key, len(data))
			}
			fmt.Fprint(w, "</ListBucketResult>")
			return
		}
		if r.URL.Path != "/fixture/"+key {
			w.WriteHeader(404)
			return
		}
		w.Header().Set("ETag", `"fixture"`)
		switch r.Method {
		case "PUT":
			body, e := io.ReadAll(io.LimitReader(r.Body, 2<<20))
			if e != nil || bytes.Contains(body, []byte("test.bin")) || !strings.HasPrefix(string(body[:min(len(body), 8)]), "ROTAES02") {
				w.WriteHeader(400)
				return
			}
			data = body
		case "GET":
			w.Header().Set("Last-Modified", time.Now().UTC().Format(http.TimeFormat))
			http.ServeContent(w, r, "object", time.Now(), bytes.NewReader(data))
		case "DELETE":
			data = nil
			w.WriteHeader(204)
		}
	})
	panic(http.ListenAndServeTLS("10.44.0.1:8443", "/keys/server.crt", "/keys/server.key", nil))
}
