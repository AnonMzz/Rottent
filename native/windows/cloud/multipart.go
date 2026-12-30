package cloud

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"strings"
	"time"

	"github.com/minio/minio-go/v7"
)

var errResume = errors.New("Reprise S3 impossible. Vérifie le bucket, la clé et les droits de lecture des parties.")

type checkpoint struct {
	ID    string   `json:"id"`
	Salt  string   `json:"salt"`
	Check string   `json:"check"`
	ETags []string `json:"etags,omitempty"`
}

type multipart struct {
	layout
	client *minio.Core
	bucket string
	file   entry
	state  checkpoint
	enc    *segments
	keep   bool
}

func objectOptions() minio.PutObjectOptions {
	return minio.PutObjectOptions{DisableContentSha256: true, ContentType: "application/octet-stream"}
}

func (u *multipart) proof() string {
	if u.enc == nil {
		return ""
	}
	mac := hmac.New(sha256.New, u.enc.cfg.Key)
	fmt.Fprintf(mac, "Rottent resume\x00%s\x00%s\x00%s\x00%d", u.bucket, u.file.key, u.state.ID, u.size)
	return hex.EncodeToString(mac.Sum(nil))
}

// Verify the saved receipts against S3, never trust an offset from the UI.
// A crash can leave extra remote parts. PUT safely replaces those by number.
func (u *multipart) verify(ctx context.Context) (int, error) {
	n := 0
	for {
		page, err := u.client.ListObjectParts(ctx, u.bucket, u.file.key, u.state.ID, n, 1000)
		if err != nil {
			return 0, err
		}
		before := n
		for _, part := range page.ObjectParts {
			if n >= len(u.state.ETags) || part.PartNumber != n+1 || part.Size != u.encoded(n) ||
				strings.Trim(part.ETag, "\"") != u.state.ETags[n] {
				return n, nil
			}
			n++
		}
		if n == len(u.state.ETags) || !page.IsTruncated {
			return n, nil
		}
		if n == before {
			return 0, errResume
		}
	}
}

// If the last CompleteMultipartUpload succeeded just before a crash, avoid
// replacing that object. The random marker contains no filename or secret.
func (u *multipart) committed(ctx context.Context) (bool, error) {
	obj, err := u.client.StatObject(ctx, u.bucket, u.file.key, minio.StatObjectOptions{})
	if err != nil {
		switch minio.ToErrorResponse(err).Code {
		case "NoSuchKey", "NotFound":
			return false, nil
		}
		return false, err
	}
	if obj.Size != u.objectSize() || obj.Metadata.Get("X-Amz-Meta-Rottent-Upload") != u.state.Salt {
		return false, errResume
	}
	return true, nil
}

func (u *multipart) prepare(ctx context.Context, password string, saved *checkpoint) (bool, error) {
	if u.objectSize() > 5<<40 {
		return false, errPath
	}
	if saved != nil {
		salt, err := hex.DecodeString(saved.Salt)
		if !u.keep || saved.ID == "" || len(saved.ETags) > u.count() || err != nil || len(salt) != saltSize {
			return false, errResume
		}
		u.state = *saved
		if u.overhead > 0 {
			u.enc = newSegments(u.size, salt, password)
		}
		if !hmac.Equal([]byte(u.proof()), []byte(saved.Check)) {
			return false, errKey
		}
		n, err := u.verify(ctx)
		if err == nil {
			u.state.ETags = saved.ETags[:n:n]
			return false, nil
		}
		if minio.ToErrorResponse(err).Code != "NoSuchUpload" {
			return false, err
		}
		done, err := u.committed(ctx)
		if err != nil || done {
			return done, err
		}
		// The provider expired the incomplete upload. Restart this file only.
		u.clearKey()
	}
	salt := make([]byte, saltSize)
	rand.Read(salt)
	u.state = checkpoint{Salt: hex.EncodeToString(salt)}
	opts := objectOptions()
	opts.UserMetadata = map[string]string{"Rottent-Upload": u.state.Salt}
	id, err := u.client.NewMultipartUpload(ctx, u.bucket, u.file.key, opts)
	if err != nil {
		return false, err
	}
	if id == "" {
		return false, errResume
	}
	u.state.ID = id
	if u.overhead > 0 {
		u.enc = newSegments(u.size, salt, password)
	}
	u.state.Check = u.proof()
	return false, nil
}

func (u *multipart) clearKey() {
	if u.enc != nil {
		clear(u.enc.cfg.Key)
	}
}

type receipt struct {
	tag string
	err error
}

// Bound buffered payloads per transfer to 32 MiB plus encryption overhead.
// Larger parts still stream from the torrent, even for multi-terabyte files.
const maxPartUploads = 4

func (u *multipart) parallelism() int {
	return min(maxPartUploads, max(1, int((32<<20)/u.stride)))
}

// Return the buffer as soon as its PUT finishes. Only the receipts wait for
// earlier parts, so a slow request can't leave the other connections idle.
func (u *multipart) upload(ctx context.Context, stop context.CancelCauseFunc, src io.Reader, ack func(int, string)) (err error) {
	if !u.keep {
		defer func() {
			if err != nil {
				cleanup, cancel := context.WithTimeout(context.Background(), 8*time.Second)
				defer cancel()
				_ = u.client.AbortMultipartUpload(cleanup, u.bucket, u.file.key, u.state.ID)
			}
		}()
	}
	var parts []minio.CompletePart
	for i, tag := range u.state.ETags {
		parts = append(parts, minio.CompletePart{PartNumber: i + 1, ETag: tag})
	}
	put := func(i int, body io.Reader) receipt {
		p, e := u.client.PutObjectPart(ctx, u.bucket, u.file.key, u.state.ID, i+1, body, u.encoded(i), minio.PutObjectPartOptions{DisableContentSha256: true})
		tag := strings.Trim(p.ETag, "\"")
		if e == nil && (tag == "" || len(tag) > 128) {
			e = errResume
		}
		return receipt{tag, e}
	}
	accept := func(tag string) {
		next := len(parts) + 1
		parts = append(parts, minio.CompletePart{PartNumber: next, ETag: tag})
		ack(next, tag)
	}
	parallel := u.parallelism()
	free := make(chan []byte, parallel)
	allocated := 0
	// Bound out-of-order work as well as RAM. If a PUT stalls, a restart
	// will only need to replay a small number of unconfirmed parts.
	pending := make(chan struct{}, 2*parallel)
	var previous chan struct{}
	// Serialize receipt delivery, not network requests. Save the first
	// receipt immediately, even when the next torrent read is blocked.
	defer func() {
		if err != nil {
			stop(err)
		}
		if previous != nil {
			<-previous
		}
		if err != nil && context.Cause(ctx) != nil {
			err = context.Cause(ctx)
		}
	}()
	for i := len(parts); i < u.count(); i++ {
		if e := context.Cause(ctx); e != nil {
			return e
		}
		body := io.LimitReader(src, u.length(i))
		if u.enc != nil {
			body, err = u.enc.encryptPart(i, body, u.file.name)
			if err != nil {
				return err
			}
		}
		if parallel == 1 {
			result := put(i, body)
			if result.err != nil {
				return result.err
			}
			accept(result.tag)
			continue
		}
		select {
		case pending <- struct{}{}:
		case <-ctx.Done():
			return context.Cause(ctx)
		}
		var b []byte
		// Prefer a returned buffer over allocating another one when the
		// torrent is slower than S3. Only the final part can be shorter.
		select {
		case b = <-free:
		default:
			if allocated < parallel {
				b = make([]byte, u.encoded(i))
				allocated++
			} else {
				select {
				case b = <-free:
				case <-ctx.Done():
					return context.Cause(ctx)
				}
			}
		}
		b = b[:u.encoded(i)]
		if _, e := io.ReadFull(body, b); e != nil {
			return e
		}
		prior, ready := previous, make(chan struct{})
		previous = ready
		go func() {
			defer close(ready)
			result := put(i, bytes.NewReader(b))
			if result.err != nil {
				stop(result.err)
			}
			free <- b
			if prior != nil {
				<-prior
			}
			if ctx.Err() == nil && len(parts) == i {
				accept(result.tag)
			}
			<-pending
		}()
	}
	if previous != nil {
		<-previous
	}
	if e := context.Cause(ctx); e != nil {
		return e
	}
	_, err = u.client.CompleteMultipartUpload(ctx, u.bucket, u.file.key, u.state.ID, parts, objectOptions())
	return err
}
