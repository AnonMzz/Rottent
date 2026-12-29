package cloud

import (
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

type fixtureTransport func(*http.Request) (*http.Response, error)

func (f fixtureTransport) RoundTrip(req *http.Request) (*http.Response, error) { return f(req) }

func TestUpdate(t *testing.T) {
	for _, test := range []struct{ tag, current, want string }{
		{"v0.4.10", "0.4.9", "0.4.10"},
		{"v0.4.4", "0.4.4-dev", "0.4.4"},
		{"v0.4.3", "0.4.4-dev", ""},
		{"0.4.3", "0.4.3", ""},
	} {
		got, err := (release{Tag: test.tag}).newer(test.current)
		if err != nil || got != test.want {
			t.Fatal(test, got, err)
		}
	}
	for _, r := range []release{{Tag: "v1.0.0-beta"}, {Tag: "v../file"}, {Tag: "v2.0.0", Draft: true}, {Tag: "v2.0.0", Prerelease: true}} {
		if _, err := r.newer("0.4.3"); err == nil {
			t.Fatal("unexpected release accepted", r.Tag)
		}
	}
	dir := t.TempDir()
	q := Task{Action: "update", Current: "0.4.3", Output: ".rottent-check"}
	if err := os.Mkdir(filepath.Join(dir, q.Output), 0700); err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(dir, q.Output, "data")
	const valid = "PK0000"
	payload := valid
	redirect := "https://release-assets.githubusercontent.com/download"
	hits := 0
	transport := fixtureTransport(func(req *http.Request) (*http.Response, error) {
		if req.Header.Get("Authorization") != "" {
			t.Fatal("unexpected authorization")
		}
		resp := &http.Response{StatusCode: 200, Header: make(http.Header), Body: http.NoBody, Request: req}
		switch req.URL.String() {
		case releases + "latest":
			asset := func(id int, platform string) string {
				return fmt.Sprintf(`{"id":%d,"name":"Rottent-0.4.4-%s.zip","size":6,"state":"uploaded","digest":"sha256:%x"}`, id, platform, sha256.Sum256([]byte(valid)))
			}
			resp.Body = io.NopCloser(strings.NewReader(`{"tag_name":"v0.4.4","assets":[` + asset(7, "macOS-arm64") + "," + asset(8, "Windows-x64") + `]}`))
		case releases + "assets/7", releases + "assets/8":
			if (runtime.GOOS == "windows") != (req.URL.String() == releases+"assets/8") {
				t.Fatal("wrong platform selected", req.URL)
			}
			hits++
			if req.Header.Get("Accept") != "application/octet-stream" {
				t.Fatal("wrong content type")
			}
			resp.StatusCode = 302
			resp.Header.Set("Location", redirect)
		case "https://release-assets.githubusercontent.com/download":
			resp.Body = io.NopCloser(strings.NewReader(payload))
		default:
			t.Fatal("unexpected request", req.URL)
		}
		return resp, nil
	})
	run := func() error {
		result := Event{}
		err := q.update(context.Background(), transport, dir, func(Event) {}, result)
		if err == nil && (result["name"] != "0.4.4" || result["sha256"] != fmt.Sprintf("%x", sha256.Sum256([]byte(valid)))) {
			t.Fatal("missing tag or digest")
		}
		return err
	}
	if err := run(); err != nil {
		t.Fatal(err)
	}
	if data, _ := os.ReadFile(file); string(data) != valid {
		t.Fatal("bad payload")
	}
	q.Cached = "0.4.4"
	if err := run(); err != nil || hits != 1 {
		t.Fatal("redownloaded archive", err)
	}
	os.Remove(file)
	q.Cached = ""
	payload = "PK0001"
	if err := run(); err != errArchive {
		t.Fatal("accepted corrupt ZIP", err)
	}
	if _, err := os.Stat(file); !os.IsNotExist(err) {
		t.Fatal("retained corrupt ZIP")
	}
	redirect = "https://example.test/other"
	if err := run(); err != errUpdate {
		t.Fatal("allowed cross-host redirect", err)
	}
}
