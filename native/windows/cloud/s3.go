package cloud

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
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
)

type Config struct {
	Endpoint, Region, Bucket, Access, Secret, Password string
	Encrypt                                            bool
}
type Task struct {
	Mirror                                 string
	Volume                                 uint
	Config                                 Config
	Action, Key, Prefix, After, Output, ID string
	Multi                                  bool
	Source                                 Source
	Completed                              int
}
type Event = map[string]any
type emit func(Event)

var (
	errPiece   = errors.New("Torrent incompatible avec S3 (morceaux de 32 Mio maximum).")
	errPath    = errors.New("Nom de fichier, taille ou chemin du torrent incompatible avec S3.")
	errTorrent = errors.New("Impossible de lire ce torrent. Vérifie le lien et les sources.")
	errDisk    = errors.New("Écriture impossible. Vérifie le dossier et l’espace disponible.")
)

// Only the configured HTTPS host is used. On Windows the caller supplies the
// VPN dialer. The Linux helper already runs inside the filtered guest.
func Run(ctx context.Context, task Task, client *torrent.Client, transport *http.Transport, root string, send emit) {
	result := Event{"finished": true}
	err := task.run(ctx, client, transport, root, send, result)
	if err != nil {
		// Do not surface arbitrary server responses, presigned URLs or credentials.
		switch err {
		case errKey, errPiece, errPath, errTorrent, errDisk:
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
				result["error"] = "Opération S3 impossible. Vérifie la connexion VPN, le point d’accès et le bucket."
			}
		}
	}
	send(result)
}

func (q Task) run(ctx context.Context, client *torrent.Client, transport *http.Transport, root string, send emit, result Event) error {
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
	c, err := minio.NewCore(u.Host, &minio.Options{
		Creds: credentials.NewStaticV4(cfg.Access, cfg.Secret, ""), Secure: true,
		Region: cfg.Region, Transport: transport, BucketLookup: minio.BucketLookupPath, MaxRetries: 3,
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
	case "delete":
		ctx, cancel := context.WithTimeout(ctx, 60*time.Second)
		defer cancel()
		return c.RemoveObject(ctx, cfg.Bucket, q.Key, minio.RemoveObjectOptions{})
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
			settings.LocalServiceDiscovery = nil
			client, err = torrent.NewClient(settings)
			if err != nil {
				return errTorrent
			}
			defer client.Close()
		}
		return q.upload(ctx, c, client, root, send)
	}
	return errPath
}

func (q Task) upload(ctx context.Context, c *minio.Core, client *torrent.Client, root string, send emit) error {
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
	var total int64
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
		total += f.Length()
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
	report := func(n int, partial int64) {
		send(Event{"name": t.Name(), "total": total, "done": done + partial, "completed": n})
	}
	report(q.Completed, 0)
	if q.Completed == len(files) {
		return nil
	}
	start := files[q.Completed].offset
	m.floor = int(start / info.PieceLength)
	if err := t.OpenStorage(ctx, m); err != nil {
		return errTorrent
	}
	r := &stream{ctx: ctx, t: t, m: m, offset: int(start % info.PieceLength), end: m.floor}
	for i := q.Completed; i < len(files); i++ {
		f := files[i]
		if f.offset < start {
			return errPath
		}
		if _, e := io.CopyN(io.Discard, r, f.offset-start); e != nil {
			return e
		}
		input := &io.LimitedReader{R: r, N: f.size}
		// Report verified bytes during a slow part as well as part acknowledgements.
		var last time.Time
		src := io.TeeReader(input, progressWriter(func() {
			if time.Since(last) > 750*time.Millisecond {
				report(i, f.size-input.N)
				last = time.Now()
			}
		}))
		err := q.mirrorFile(mirror, f, src, func(body io.Reader) error {
			size := f.size
			if cfg.Encrypt {
				body, size, e = encrypt(body, size, cfg.Password, f.name)
				if e != nil {
					return e
				}
			}
			if err := put(ctx, c, cfg.Bucket, f.key, body, size, func() { report(i, f.size-input.N) }); err != nil {
				return err
			}
			if input.N != 0 {
				return io.ErrUnexpectedEOF
			}
			return nil
		})
		if err != nil {
			return err
		}
		start = f.offset + f.size
		done += f.size
		report(i+1, 0)
	}
	return nil
}

// Equal-sized parts, except for the last. For very large objects stream
// directly into each request rather than growing RAM with the object size.
func put(ctx context.Context, c *minio.Core, bucket, key string, r io.Reader, size int64, progress func()) error {
	const chunk = 8 << 20
	if size > 5<<40 {
		return errPath
	}
	opts := minio.PutObjectOptions{DisableContentSha256: true, ContentType: "application/octet-stream"}
	if size <= chunk {
		b := make([]byte, size)
		if _, e := io.ReadFull(r, b); e != nil {
			return e
		}
		_, e := c.PutObject(ctx, bucket, key, bytes.NewReader(b), size, "", "", opts)
		return e
	}
	partSize := max(int64(chunk), ((size+9999)/10000+(1<<20)-1)>>20<<20)
	id, e := c.NewMultipartUpload(ctx, bucket, key, opts)
	if e != nil {
		return e
	}
	complete := false
	defer func() {
		if !complete {
			cleanup, cancel := context.WithTimeout(context.Background(), 8*time.Second)
			defer cancel()
			_ = c.AbortMultipartUpload(cleanup, bucket, key, id)
		}
	}()
	var parts []minio.CompletePart
	buf := make([]byte, min(partSize, chunk))
	for size > 0 {
		n := min(partSize, size)
		var part io.Reader = io.LimitReader(r, n)
		if n <= int64(len(buf)) {
			if _, e := io.ReadFull(part, buf[:n]); e != nil {
				return e
			}
			part = bytes.NewReader(buf[:n])
		}
		num := len(parts) + 1
		p, e := c.PutObjectPart(ctx, bucket, key, id, num, part, n, minio.PutObjectPartOptions{DisableContentSha256: true})
		if e != nil {
			return e
		}
		parts = append(parts, minio.CompletePart{PartNumber: num, ETag: p.ETag})
		size -= n
		progress()
	}
	_, e = c.CompleteMultipartUpload(ctx, bucket, key, id, parts, opts)
	complete = e == nil
	return e
}

type progressWriter func()

func (w progressWriter) Write(b []byte) (int, error) { w(); return len(b), nil }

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
	// S3 keys are untrusted. Only the UI can allocate an output directory.
	if !strings.HasPrefix(q.Output, ".rottent-") || strings.ContainsAny(q.Output, "/\\:") || !filepath.IsLocal(q.Output) {
		return errDisk
	}
	dir := filepath.Join(root, q.Output)
	if st, e := os.Lstat(dir); e != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return errDisk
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
		return errDisk
	}
	_, e = io.Copy(out, body)
	closeErr := out.Close()
	if e != nil || closeErr != nil || counter.done != meta.Size || ctx.Err() != nil {
		os.Remove(path)
		var diskErr *os.PathError
		if e != nil && sealed && !errors.As(e, &diskErr) {
			return errKey
		}
		return errDisk
	}
	return nil
}
