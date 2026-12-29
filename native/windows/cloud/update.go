package cloud

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"time"
)

// Reuse the isolated HTTPS transport. Never accept a repository, download URL
// or local filename from configuration or execute a downloaded binary.
const releases = "https://api.github.com/repos/AnonMzz/Rottent/releases/"
const maxArchive = 256 << 20

var errUpdate = errors.New("Vérification GitHub impossible. Réessaie plus tard.")
var errArchive = errors.New("Archive de mise à jour absente ou invalide. Téléchargement abandonné.")

type release struct {
	Tag               string `json:"tag_name"`
	Draft, Prerelease bool
	Assets            []struct {
		ID                  int64
		Name, State, Digest string
		Size                int64
	}
}

func version(s string) ([]int, error) {
	values := strings.Split(s, ".")
	if len(values) != 3 {
		return nil, errUpdate
	}
	var result []int
	for _, v := range values {
		n, err := strconv.Atoi(v)
		if err != nil || n < 0 || strconv.Itoa(n) != v {
			return nil, errUpdate
		}
		result = append(result, n)
	}
	return result, nil
}

func (r release) newer(current string) (string, error) {
	stable := strings.TrimPrefix(r.Tag, "v")
	next, err := version(stable)
	if err != nil || r.Draft || r.Prerelease {
		return "", errUpdate
	}
	installed, _, dev := strings.Cut(current, "-")
	local, err := version(installed)
	if err != nil {
		return "", err
	}
	delta := slices.Compare(next, local)
	if delta < 0 || (delta == 0 && !dev) {
		return "", nil
	}
	return stable, nil
}

func updateRedirect(req *http.Request, via []*http.Request) error {
	u := req.URL
	if len(via) > 4 || u.Scheme != "https" || u.User != nil || u.Port() != "" {
		return errUpdate
	}
	switch u.Host {
	case "api.github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com", "github.com":
		return nil
	}
	return errUpdate
}

func (q Task) update(ctx context.Context, transport http.RoundTripper, root string, send emit, result Event) error {
	ctx, cancel := context.WithTimeout(ctx, 10*time.Minute)
	defer cancel()
	client := &http.Client{Transport: transport, CheckRedirect: updateRedirect}
	get := func(path, accept string) (io.ReadCloser, error) {
		req, err := http.NewRequestWithContext(ctx, "GET", releases+path, nil)
		if err != nil {
			return nil, errUpdate
		}
		req.Header.Set("Accept", accept)
		req.Header.Set("User-Agent", "Rottent")
		resp, err := client.Do(req)
		if err != nil {
			return nil, errUpdate
		}
		if resp.StatusCode != 200 {
			resp.Body.Close()
			return nil, errUpdate
		}
		return resp.Body, nil
	}
	stream, err := get("latest", "application/vnd.github+json")
	if err != nil {
		return err
	}
	var r release
	err = json.NewDecoder(io.LimitReader(stream, 1<<20)).Decode(&r)
	stream.Close()
	if err != nil {
		return errUpdate
	}
	next, err := r.newer(q.Current)
	if err != nil || next == "" {
		return err
	}
	result["name"] = next
	platform := "macOS-arm64"
	if runtime.GOOS == "windows" {
		platform = "Windows-x64"
	}
	filename := "Rottent-" + next + "-" + platform + ".zip"
	for _, a := range r.Assets {
		if a.Name != filename || a.State != "uploaded" {
			continue
		}
		if a.Size < 1 || a.Size > maxArchive || a.ID <= 0 || len(a.Digest) != 71 || !strings.HasPrefix(a.Digest, "sha256:") {
			return errArchive
		}
		digest := strings.TrimPrefix(a.Digest, "sha256:")
		if _, err := hex.DecodeString(digest); err != nil {
			return errArchive
		}
		// Pin the digest supplied by GitHub even for a cached release. The
		// installer rechecks its private copy before extracting anything.
		result["sha256"] = digest
		if next == q.Cached {
			return nil
		}
		dir, err := outputDir(root, q.Output)
		if err != nil {
			return err
		}
		body, err := get(fmt.Sprintf("assets/%d", a.ID), "application/octet-stream")
		if err != nil {
			return err
		}
		defer body.Close()
		path := filepath.Join(dir, "data")
		out, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
		if err != nil {
			return diskError(err)
		}
		hash := sha256.New()
		progress := &meter{send: send, total: a.Size}
		n, err := io.Copy(io.MultiWriter(out, hash, progress), io.LimitReader(body, a.Size+1))
		closeErr := out.Close()
		if err != nil || closeErr != nil || n != a.Size || "sha256:"+hex.EncodeToString(hash.Sum(nil)) != a.Digest {
			os.Remove(path)
			if IsDiskFull(err) || IsDiskFull(closeErr) {
				return errDiskFull
			}
			return errArchive
		}
		return nil
	}
	return errArchive
}
