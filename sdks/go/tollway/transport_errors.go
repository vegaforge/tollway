package tollway

import (
	"context"
	"errors"
	"net"
	"net/url"
	"strings"
)

// TransportErrors reports whether an error from a facilitator call happened
// before or after the request left this process.
//
// A pre-send failure proves the facilitator never saw the request, so the
// call can be retried against another facilitator. Every other transport
// failure (a reset, a timeout, a 5xx answer) may have happened after the
// facilitator received the request: for `/settle` that means the payment may
// already have landed on chain.
//
// The TypeScript package words this per runtime (fetch's `TypeError` with a
// `cause.code`, Deno's connect error, Bun's `ConnectionRefused`); Go's
// `net/http` reports the same conditions as `*net.OpError` and `*net.DNSError`.

// IsPreSendFailure reports whether err proves the request was never sent.
// It walks the cause chain, because the HTTP client wraps the network error
// in a `*url.Error` and callers wrap it again in a `*TollwayError`.
func IsPreSendFailure(err error) bool {
	if err == nil {
		return false
	}
	for cursor := err; cursor != nil; {
		var dnsErr *net.DNSError
		if errors.As(cursor, &dnsErr) {
			// A DNS lookup that failed means the connection was never opened.
			return true
		}
		var opErr *net.OpError
		if errors.As(cursor, &opErr) {
			// Only `Op == "connect"` proves nothing was sent. A failure while
			// reading or writing happened after the request went out.
			if opErr.Op == "connect" {
				return true
			}
		}
		var urlErr *url.Error
		if errors.As(cursor, &urlErr) && urlErr.Err != cursor {
			cursor = urlErr.Err
			continue
		}
		cause := errors.Unwrap(cursor)
		if cause == nil {
			break
		}
		cursor = cause
	}
	return isRefusedByCode(err)
}

// isRefusedByCode matches the errno text Go uses on platforms where the
// connection refusal is not reported through `*net.OpError` (for example a
// wrapped `syscall.ECONNREFUSED` from a dialer).
func isRefusedByCode(err error) bool {
	message := strings.ToLower(rootErrorMessage(err))
	for _, code := range []string{"econnrefused", "enotfound", "eai_again", "connection refused", "no such host"} {
		if strings.Contains(message, code) {
			return true
		}
	}
	return false
}

// IsNetworkFailure reports whether err was raised by the HTTP layer rather
// than by the other side judging the request: a refused connection, a
// reset, a DNS failure, an abort or a deadline.
func IsNetworkFailure(err error) bool {
	if err == nil {
		return false
	}
	if errors.Is(err, context.DeadlineExceeded) || errors.Is(err, context.Canceled) {
		return true
	}
	var urlErr *url.Error
	if errors.As(err, &urlErr) {
		return true
	}
	var opErr *net.OpError
	if errors.As(err, &opErr) {
		return true
	}
	var dnsErr *net.DNSError
	if errors.As(err, &dnsErr) {
		return true
	}
	message := strings.ToLower(rootErrorMessage(err))
	for _, code := range []string{
		"econnrefused", "econnreset", "enotfound", "eai_again",
		"etimedout", "epipe", "connection refused", "connection reset",
		"broken pipe", "no such host", "timeout awaiting response headers",
	} {
		if strings.Contains(message, code) {
			return true
		}
	}
	return false
}

// rootErrorMessage is the message of the innermost cause, the error the
// network layer raised.
func rootErrorMessage(err error) string {
	cursor := err
	for {
		if cursor == nil {
			return ""
		}
		inner := errors.Unwrap(cursor)
		if inner == nil {
			return cursor.Error()
		}
		cursor = inner
	}
}
