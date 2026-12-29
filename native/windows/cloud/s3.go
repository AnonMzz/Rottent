package cloud

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/anacrolix/torrent"
	"github.com/minio/minio-go/v7"
	"github.com/minio/minio-go/v7/pkg/credentials"
	"golang.org/x/time/rate"
)

type Config struct {
	Endpoint, Region, Bucket, Access, Secret, Password string
	Encrypt                                            bool
}
type Task struct {
	Files                                  []string
	Download                               uint32
	Limiter                                *rate.Limiter `json:"-"`
	Reads                                  <-chan int64  `json:"-"`
	Current, Cached                        string
	Mirror                                 string
	Volume                                 uint
	Config                                 Config
	Action, Key, Prefix, After, Output, ID string
	Multi                                  bool
	Source                                 Source
	Completed                              int
	Resume                                 *checkpoint
}
type Event = map[string]any
type emit func(Event)

var (
	errPiece   = errors.New("Torrent incompatible avec S3 (morceaux de 32 Mio maximum).")
	errPath    = errors.New("Nom de fichier, taille ou chemin du torrent incompatible avec S3.")
	errTorrent = errors.New("Impossible de lire ce torrent. Vérifie le lien et les sources.")
	errDisk    = errors.New("Écriture impossible. Vérifie le dossier et l’espace disponible.")
)

type Dialer func(context.Context, string, string) (net.Conn, error)

// Uploads and video ranges use the direct S3 route. Browsing, restores,
// updates and the torrent client use the selected session network.
func (q Task) Transport(session, direct Dialer) *http.Transport {
	dial := session
	if q.Action == "put" || q.Action == "video" {
		dial = direct
		if dial == nil {
			dial = func(context.Context, string, string) (net.Conn, error) { return nil, errors.New("missing S3 route") }
		}
	}
	return &http.Transport{DialContext: dial}
}

func Run(ctx context.Context, task Task, client *torrent.Client, transport *http.Transport, root string, send emit) {
	result := Event{"finished": true}
	err := task.run(ctx, client, transport, root, send, result)
	if err != nil && (task.Action == "get" || task.Action == "video" || task.Action == "list" || task.Action == "delete") && errors.Is(ctx.Err(), context.Canceled) {
		result["cancelled"] = true
	} else if err != nil {
		// Do not surface arbitrary server responses, presigned URLs or credentials.
		switch err {
		case errDiskFull:
			result["reason"], result["error"] = "disk_full", err.Error()
		case errDisk:
			result["reason"], result["error"] = "write", err.Error()
		case errUpdate, errArchive, errResume, errKey, errPiece, errPath, errTorrent:
			result["error"] = err.Error()
		default:
			switch minio.ToErrorResponse(err).Code {
			case "AccessDenied", "InvalidAccessKeyId", "SignatureDoesNotMatch":
				result["error"] = "Accès S3 refusé. Vérifie les clés, la région et les autorisations."
			case "NoSuchBucket":
				result["error"] = "Bucket introuvable."
			case "NoSuchKey":
				result["error"] = "Objet introuvable. Actualise la liste."
			default:
				result["error"] = "Opération S3 impossible. Vérifie la connexion, le point d’accès et le bucket."
			}
		}
	}
	send(result)
}

func (q Task) run(ctx context.Context, client *torrent.Client, transport *http.Transport, root string, send emit, result Event) error {
	if q.Action == "update" {
		transport.ResponseHeaderTimeout = 30 * time.Second
		transport.TLSHandshakeTimeout = 20 * time.Second
		defer transport.CloseIdleConnections()
		return q.update(ctx, transport, root, send, result)
	}
	cfg := q.Config
	u, e := url.Parse(cfg.Endpoint)
	if e != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil || (u.Path != "" && u.Path != "/") || u.RawQuery != "" || u.Fragment != "" || cfg.Access == "" || cfg.Secret == "" || cfg.Bucket == "" || cfg.Region == "" {
		return errPath
	}
	transport.DisableCompression = true
	transport.TLSHandshakeTimeout = 20 * time.Second
	transport.ResponseHeaderTimeout = 90 * time.Second
	transport.IdleConnTimeout = 45 * time.Second
	defer transport.CloseIdleConnections()
	wire := &uploadTransport{Transport: transport, endpoint: u}
	c, err := minio.NewCore(u.Host, &minio.Options{
		Creds: credentials.NewStaticV4(cfg.Access, cfg.Secret, ""), Secure: true,
		Region: cfg.Region, Transport: wire, BucketLookup: minio.BucketLookupPath, MaxRetries: 3,
	})
	if err != nil {
		return err
	}
	switch q.Action {
	case "list":
		ctx, cancel := context.WithTimeout(ctx, 3*time.Minute)
		defer cancel()
		var entries []Event
		opts := minio.ListObjectsOptions{Prefix: q.Prefix, Recursive: true, StartAfter: q.After, MaxKeys: 101}
		for obj := range c.ListObjectsIter(ctx, cfg.Bucket, opts) {
			if obj.Err != nil {
				return obj.Err
			}
			if len(entries) == 100 {
				result["more"] = true
				break
			}
			entries = append(entries, Event{"key": obj.Key, "size": obj.Size})
		}
		if entries == nil {
			entries = []Event{}
		}
		q.resolveNames(ctx, c, entries)
		result["objects"] = entries
		return ctx.Err()
	case "purge":
		ctx, cancel := context.WithTimeout(ctx, 10*time.Minute)
		defer cancel()
		return q.purge(ctx, c)
	case "delete":
		ctx, cancel := context.WithTimeout(ctx, 60*time.Second)
		defer cancel()
		return c.RemoveObject(ctx, cfg.Bucket, q.Key, minio.RemoveObjectOptions{})
	case "video":
		return q.video(ctx, c, send)
	case "get":
		return q.restore(ctx, c, root, send, result)
	case "put":
		if client == nil {
			settings := torrent.NewDefaultClientConfig()
			settings.DefaultStorage = &memory{}
			settings.ListenPort = 0
			settings.DisableIPv6 = true
			settings.NoDefaultPortForwarding = true
			settings.DisableWebtorrent = true
			settings.DisableWebseeds = true
			settings.NoUpload = true
			settings.DownloadRateLimiter = q.Limiter
			settings.LocalServiceDiscovery = nil
			client, err = torrent.NewClient(settings)
			if err != nil {
				return errTorrent
			}
			defer client.Close()
		}
		return q.upload(ctx, c, client, root, send, wire)
	}
	return errPath
}

func (q Task) upload(ctx context.Context, c *minio.Core, client *torrent.Client, root string, send emit, wire *uploadTransport) error {
	cfg := q.Config
	spec, e := Spec(q.ID, q.Source)
	if e != nil {
		return errTorrent
	}
	if cfg.Encrypt && cfg.Password == "" {
		return errKey
	}
	m := &memory{}
	spec.Storage = m
	spec.DeferStorageOpen = true
	spec.DisableInitialPieceCheck = true
	spec.DisallowDataUpload = true
	t, fresh, e := client.AddTorrentSpec(spec)
	if e != nil || !fresh {
		return errTorrent
	}
	defer t.Drop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-time.After(180 * time.Second):
		return errTorrent
	case <-t.GotInfo():
	}
	info := t.Info()
	if info.PieceLength <= 0 || info.PieceLength > maxPiece {
		return errPiece
	}
	var files []entry
	seen := map[string]bool{}
	for _, f := range t.Files() {
		fi := f.FileInfo()
		if strings.Contains(fi.Attr, "p") {
			continue
		}
		if len(fi.SymlinkPath) > 0 || strings.Contains(fi.Attr, "l") {
			return errPath
		}
		path := fi.PathComponents(info)
		for _, part := range path {
			if part == "" || part == "." || part == ".." || strings.ContainsAny(part, "/\\\x00\r\n") || !utf8.ValidString(part) {
				return errPath
			}
		}
		name := strings.Join(path, "/")
		key := q.Prefix + name
		if cfg.Encrypt {
			key = fmt.Sprintf("%s%08d%s", q.Prefix, len(files)+1, suffix)
		}
		if len(key) > 1024 || len(name) > nameBytes || seen[name] || f.Length() < 0 || f.Length() > 5<<40 {
			return errPath
		}
		seen[name] = true
		local := path
		if len(local) > 1 {
			local = local[1:]
		}
		files = append(files, entry{key, filepath.Join(local...), name, f.Offset(), f.Length()})
	}
	if len(files) == 0 || q.Completed < 0 || q.Completed > len(files) {
		return errPath
	}
	mirror, err := q.localRoot(root, files)
	if err != nil {
		return err
	}
	if mirror != nil {
		defer mirror.Close()
	}
	var done int64
	for _, f := range files[:q.Completed] {
		done += f.size
	}
	progress := &transfer{memory: m, t: t, transport: wire, send: send, files: files, completed: q.Completed, confirmed: done}
	if q.Resume != nil && q.Completed < len(files) && len(q.Resume.ETags) <= 10000 {
		progress.confirmed += plan(files[q.Completed].size, cfg.Encrypt).offset(len(q.Resume.ETags))
	}
	stop := progress.watch()
	defer stop()
	ctx, cancel := context.WithCancelCause(ctx)
	defer cancel(nil)
	var r *stream
	var pos int64
	for i := q.Completed; i < len(files); i++ {
		f := files[i]
		var saved *checkpoint
		if i == q.Completed {
			saved = q.Resume
		}
		err := func() error {
			var multi *multipart
			var skip int64
			if f.size > chunk {
				multi = &multipart{layout: plan(f.size, cfg.Encrypt), client: c, bucket: cfg.Bucket, file: f, keep: mirror == nil}
				defer multi.clearKey()
				committed, err := multi.prepare(ctx, cfg.Password, saved)
				if err != nil || committed {
					return err
				}
				skip = multi.offset(len(multi.state.ETags))
				if multi.keep {
					progress.report(i, done+skip, Event{"resume": multi.state})
				}
			} else if saved != nil {
				return errResume
			}
			start := f.offset + skip
			if r == nil {
				pos = start
				m.floor = int(start / info.PieceLength)
				if err := t.OpenStorage(ctx, m); err != nil {
					return errTorrent
				}
				r = &stream{ctx: ctx, t: t, m: m, offset: int(start % info.PieceLength), end: m.floor}
			}
			if start < pos {
				return errPath
			}
			if _, err := io.CopyN(io.Discard, r, start-pos); err != nil {
				return err
			}
			input := &io.LimitedReader{R: r, N: f.size - skip}
			err := q.mirrorFile(mirror, f, input, func(body io.Reader) error {
				if multi != nil {
					return multi.upload(ctx, cancel, body, func(n int, tag string) {
						var event Event
						if multi.keep {
							event = Event{"part": n, "etag": tag}
						}
						progress.report(i, done+multi.offset(n), event)
					})
				}
				size := f.size
				if cfg.Encrypt {
					var err error
					body, size, err = encrypt(body, size, cfg.Password, f.name)
					if err != nil {
						return err
					}
				}
				buf := make([]byte, size)
				if _, err := io.ReadFull(body, buf); err != nil {
					return err
				}
				_, err := c.PutObject(ctx, cfg.Bucket, f.key, bytes.NewReader(buf), size, "", "", objectOptions())
				return err
			})
			if err != nil {
				return err
			}
			if input.N != 0 {
				return io.ErrUnexpectedEOF
			}
			return nil
		}()
		if err != nil {
			return err
		}
		pos = f.offset + f.size
		done += f.size
		progress.report(i+1, done, nil)
	}
	return nil
}

type meter struct {
	send        emit
	done, total int64
	last        time.Time
}

func (m *meter) Write(p []byte) (int, error) {
	m.done += int64(len(p))
	if time.Since(m.last) > 400*time.Millisecond {
		m.last = time.Now()
		m.send(Event{"done": m.done, "total": m.total})
	}
	return len(p), nil
}

// Do not send decrypted filenames or user search terms to the bucket.
// Use at most two concurrent Argon2id operations, even for large listings.
func (q Task) resolveNames(ctx context.Context, c *minio.Core, entries []Event) {
	if q.Config.Password == "" {
		return
	}
	var group sync.WaitGroup
	work := make(chan Event)
	for range 2 {
		group.Go(func() {
			for entry := range work {
				if ctx.Err() != nil {
					continue
				}
				key := entry["key"].(string)
				var opts minio.GetObjectOptions
				if opts.SetRange(0, firstPackage-1) != nil {
					continue
				}
				obj, _, _, err := c.GetObject(ctx, q.Config.Bucket, key, opts)
				if err != nil {
					continue
				}
				_, name, err := decrypt(io.LimitReader(obj, firstPackage), q.Config.Password)
				obj.Close()
				if err == nil {
					entry["name"] = name
				}
			}
		})
	}
	for _, entry := range entries {
		if strings.HasSuffix(entry["key"].(string), suffix) {
			work <- entry
		}
	}
	close(work)
	group.Wait()
}

func (q Task) restore(ctx context.Context, c *minio.Core, root string, send emit, result Event) error {
	dir, err := outputDir(root, q.Output)
	if err != nil {
		return err
	}
	obj, meta, _, err := c.GetObject(ctx, q.Config.Bucket, q.Key, minio.GetObjectOptions{})
	if err != nil {
		return err
	}
	defer obj.Close()
	counter := &meter{send: send, total: meta.Size}
	var body io.Reader = io.TeeReader(obj, counter)
	sealed := strings.HasSuffix(q.Key, suffix)
	if sealed {
		var name string
		body, name, err = decrypt(body, q.Config.Password)
		result["name"] = name
		if err != nil {
			return errKey
		}
	}
	path := filepath.Join(dir, "data")
	out, e := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if e != nil {
		return diskError(e)
	}
	_, e = io.Copy(out, body)
	closeErr := out.Close()
	if e != nil || closeErr != nil || counter.done != meta.Size || ctx.Err() != nil {
		os.Remove(path)
		if IsDiskFull(e) || IsDiskFull(closeErr) {
			return errDiskFull
		}
		var diskErr *os.PathError
		if e != nil && sealed && !errors.As(e, &diskErr) {
			return errKey
		}
		return errDisk
	}
	return nil
}

func outputDir(root, output string) (string, error) {
	if !strings.HasPrefix(output, ".rottent-") || strings.ContainsAny(output, "/\\:") || !filepath.IsLocal(output) {
		return "", errDisk
	}
	dir := filepath.Join(root, output)
	if st, e := os.Lstat(dir); e != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return "", errDisk
	}
	return dir, nil
}
