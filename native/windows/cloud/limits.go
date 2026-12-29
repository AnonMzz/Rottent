package cloud

import "golang.org/x/time/rate"

// Anacrolix needs a bucket large enough for a complete peer request.
// Keep the limiter attached even when unlimited so live changes take effect.
func NewLimiter(bps uint32) *rate.Limiter {
	l := rate.NewLimiter(rate.Inf, 64<<10)
	SetLimit(l, bps)
	return l
}

func SetLimit(l *rate.Limiter, bps uint32) {
	limit := rate.Limit(bps)
	if bps == 0 {
		limit = rate.Inf
	}
	l.SetLimit(limit)
}
