package cloud

import (
	"context"
	"fmt"
	"io/fs"
	"regexp"
	"strings"

	"github.com/minio/minio-go/v7"
)

var transferPrefix = regexp.MustCompile(`^Rottent/[0-9a-f]{32}/$`)

// Never delete by prefix. Only the acknowledged objects and the current
// object (a commit can race a cancellation) can belong to this upload.
func (q Task) purge(ctx context.Context, c *minio.Core) error {
	if !transferPrefix.MatchString(q.Prefix) || q.Completed < 0 ||
		q.Completed > len(q.Files) || len(q.Files) == 0 || q.Resume != nil && (q.Resume.ID == "" || q.Completed == len(q.Files)) {
		return errPath
	}
	keys := make([]string, min(q.Completed+1, len(q.Files)))
	for i := range keys {
		name := q.Files[i]
		if q.Config.Encrypt {
			name = fmt.Sprintf("%08d%s", i+1, suffix)
		}
		if !fs.ValidPath(name) || name == "." || strings.ContainsAny(name, "\\\x00\r\n") || len(name)+len(q.Prefix) > 1024 {
			return errPath
		}
		keys[i] = q.Prefix + name
	}
	if q.Resume != nil {
		err := c.AbortMultipartUpload(ctx, q.Config.Bucket, keys[q.Completed], q.Resume.ID)
		if err != nil && minio.ToErrorResponse(err).Code != "NoSuchUpload" {
			return err
		}
	}
	for _, key := range keys {
		err := c.RemoveObject(ctx, q.Config.Bucket, key, minio.RemoveObjectOptions{})
		if err != nil && minio.ToErrorResponse(err).Code != "NoSuchKey" {
			return err
		}
	}
	return nil
}
