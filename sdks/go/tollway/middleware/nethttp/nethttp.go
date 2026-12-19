// Package nethttp wires tollway.Gate into a plain net/http handler.
package nethttp

import (
	"encoding/json"
	"net/http"

	"github.com/vegaforge/tollway/sdks/go/tollway"
)

// Options configures the middleware. OnError is optional; if nil, the
// middleware writes a 500 with a terse JSON body.
type Options struct {
	Gate    *tollway.Gate
	OnError func(w http.ResponseWriter, r *http.Request, err error)
}

// Handler wraps next so paid routes go through the gate.
func Handler(next http.Handler, opts Options) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		resp, err := opts.Gate.Handle(r)
		if err != nil {
			if opts.OnError != nil {
				opts.OnError(w, r, err)
				return
			}
			http.Error(w, `{"error":"gate_error"}`, http.StatusInternalServerError)
			return
		}
		if resp.Challenge != nil {
			w.Header().Set("Content-Type", "application/json")
			w.WriteHeader(http.StatusPaymentRequired)
			_ = json.NewEncoder(w).Encode(resp.Challenge)
			return
		}
		next.ServeHTTP(w, r)
	})
}
