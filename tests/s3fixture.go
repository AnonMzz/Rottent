// Local HTTPS fixture for tests/tunnel.py. Runs only in the test VPN server.
package main

import (
	"bytes"
	"fmt"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"
)

func main() {
	var mu sync.Mutex
	current := 1
	const key = "Rottent/0123456789abcdef0123456789abcdef/00000001.rottent-aes"
	http.HandleFunc("/fixture/", func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		if !strings.HasPrefix(r.Header.Get("Authorization"), "AWS4-HMAC-SHA256 ") {
			w.WriteHeader(403)
			return
		}
		data, _ := os.ReadFile(fmt.Sprintf("/keys/direct-%d", current))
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
			w.WriteHeader(http.StatusForbidden)
		case "GET", "HEAD":
			w.Header().Set("Last-Modified", time.Now().UTC().Format(http.TimeFormat))
			http.ServeContent(w, r, "object", time.Now(), bytes.NewReader(data))
		case "DELETE":
			current++
			w.WriteHeader(204)
		}
	})
	panic(http.ListenAndServeTLS("10.44.0.1:8443", "/keys/server.crt", "/keys/server.key", nil))
}
