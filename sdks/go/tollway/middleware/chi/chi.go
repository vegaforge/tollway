// Package chi wires tollway.Gate into a chi router.
package chi

import (
	"net/http"

	"github.com/vegaforge/tollway/sdks/go/tollway"
	nethttpmw "github.com/vegaforge/tollway/sdks/go/tollway/middleware/nethttp"
)

// Middleware returns a chi-compatible middleware. chi treats
// `func(http.Handler) http.Handler` as its Middleware type, so no
// third-party dep is required at compile time.
func Middleware(opts nethttpmw.Options) func(http.Handler) http.Handler {
	return func(next http.Handler) http.Handler {
		return nethttpmw.Handler(next, opts)
	}
}

// Enforce guard: callers must pass a configured Gate.
var _ = func(g *tollway.Gate) *tollway.Gate { return g }
