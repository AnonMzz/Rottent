package cloud

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strconv"
	"sync/atomic"
	"testing"
	"time"

	"github.com/minio/minio-go/v7"
	"github.com/minio/minio-go/v7/pkg/credentials"
)

// Exercise the actual HTTPS multipart path without contacting a real bucket.
func testMultipart(tb testing.TB, l layout, onPart func(int, *http.Request)) *multipart {
	tb.Helper()
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodPost {
			fmt.Fprint(w, "<CompleteMultipartUploadResult><Bucket>fixture</Bucket><Key>object</Key><ETag>etag</ETag></CompleteMultipartUploadResult>")
			return
		}
		n, err := strconv.Atoi(r.URL.Query().Get("partNumber"))
		if err != nil || n < 1 || n > l.count() || r.Method != http.MethodPut || r.ContentLength != l.encoded(n-1) {
			tb.Errorf("unexpected part %d with length %d", n, r.ContentLength)
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		onPart(n, r)
		w.Header().Set("ETag", fmt.Sprintf(`"tag-%d"`, n))
	}))
	tb.Cleanup(server.Close)
	endpoint, _ := url.Parse(server.URL)
	tr := server.Client().Transport.(*http.Transport).Clone()
	tb.Cleanup(tr.CloseIdleConnections)
	c, err := minio.NewCore(endpoint.Host, &minio.Options{
		Creds: credentials.NewStaticV4("test", "secret", ""), Secure: true, Region: "auto",
		Transport: &uploadTransport{Transport: tr, endpoint: endpoint}, BucketLookup: minio.BucketLookupPath, MaxRetries: 1,
	})
	if err != nil {
		tb.Fatal(err)
	}
	return &multipart{layout: l, client: c, bucket: "fixture", file: entry{name: "example", key: "object"}, state: checkpoint{ID: "test"}, keep: true}
}

// Model a link capped per connection, with an additional 80 ms per PUT.
// The source is in memory so this isolates S3 from peer availability.
func BenchmarkS3Pipeline(b *testing.B) {
	for _, mib := range []int{8, 12} {
		b.Run(fmt.Sprintf("%dMiB", mib), func(b *testing.B) {
			stride := int64(mib) << 20
			l := layout{size: 8 * stride, stride: stride}
			u := testMultipart(b, l, func(_ int, r *http.Request) {
				start := time.Now()
				var read int64
				for read < r.ContentLength {
					n, err := io.CopyN(io.Discard, r.Body, min(256<<10, r.ContentLength-read))
					if err != nil {
						b.Error(err)
						return
					}
					read += n
					time.Sleep(time.Until(start.Add(time.Duration(read) * time.Second / (24 << 20))))
				}
				time.Sleep(80 * time.Millisecond)
			})
			src := make([]byte, l.size)
			b.SetBytes(l.size)
			b.ReportAllocs()
			b.ResetTimer()
			for range b.N {
				ctx, stop := context.WithCancelCause(b.Context())
				err := u.upload(ctx, stop, bytes.NewReader(src), func(int, string) {})
				stop(nil)
				if err != nil {
					b.Fatal(err)
				}
			}
		})
	}
}

func TestMultipartWindow(t *testing.T) {
	for _, tc := range []struct {
		mib  int64
		want int
	}{{8, 4}, {9, 3}, {12, 2}, {16, 2}, {17, 1}, {477, 1}} {
		u := multipart{layout: layout{stride: tc.mib << 20}}
		if got := u.parallelism(); got != tc.want {
			t.Errorf("%d MiB: got %d workers, expected %d", tc.mib, got, tc.want)
		}
	}
}

func TestSlowPartDoesNotBlockOtherUploads(t *testing.T) {
	// All four must reach the server together. The first receipt is
	// delayed until a fifth PUT arrives using a returned buffer.
	const count = 6
	const stride = 256 << 10
	l := layout{size: count*stride - 1, stride: stride}
	data := make([]byte, l.size)
	for i := range data {
		data[i] = byte(i / stride)
	}
	ctx, cancel := context.WithTimeout(t.Context(), 8*time.Second)
	defer cancel()
	ctx, stop := context.WithCancelCause(ctx)
	defer stop(nil)
	var arrivals atomic.Int32
	firstWave := make(chan struct{})
	fifth := make(chan struct{})
	u := testMultipart(t, l, func(n int, r *http.Request) {
		received, err := io.ReadAll(r.Body)
		if err != nil || !bytes.Equal(received, data[l.offset(n-1):l.offset(n)]) {
			t.Errorf("wrong payload for part %d", n)
		}
		if arrivals.Add(1) == 4 {
			close(firstWave)
		}
		select {
		case <-firstWave:
		case <-ctx.Done():
			return
		}
		if n == 5 {
			close(fifth)
		}
		if n == 1 {
			select {
			case <-fifth:
			case <-ctx.Done():
			}
		}
	})
	total := 0
	err := u.upload(ctx, stop, bytes.NewReader(data), func(n int, tag string) {
		total++
		if n != total || tag != fmt.Sprintf("tag-%d", n) {
			t.Errorf("receipt %d/%s, expected %d", n, tag, total)
		}
	})
	if err != nil || total != count || arrivals.Load() != count {
		t.Fatalf("receipts=%d, requests=%d error=%v", total, arrivals.Load(), err)
	}
}

func TestCancelWhileWaitingForFirstReceipt(t *testing.T) {
	// Simulate a user pausing with a stalled first part and a full queue.
	const stride = 64 << 10
	l := layout{size: 16 * stride, stride: stride}
	ctx, cancel := context.WithTimeout(t.Context(), 8*time.Second)
	defer cancel()
	ctx, stop := context.WithCancelCause(ctx)
	defer stop(nil)
	var arrived atomic.Int32
	u := testMultipart(t, l, func(n int, r *http.Request) {
		if _, err := io.Copy(io.Discard, r.Body); err != nil {
			t.Error(err)
			return
		}
		if arrived.Add(1) == 2*maxPartUploads {
			stop(context.Canceled)
		}
		if n == 1 {
			<-ctx.Done()
		}
	})
	src := bytes.NewReader(make([]byte, l.size))
	err := u.upload(ctx, stop, src, func(n int, _ string) {
		t.Errorf("unexpected receipt for part %d", n)
	})
	if err != context.Canceled || arrived.Load() != 2*maxPartUploads || src.Len() != int(l.size)-2*maxPartUploads*stride {
		t.Fatalf("remaining=%d requests=%d error=%v", src.Len(), arrived.Load(), err)
	}
}
