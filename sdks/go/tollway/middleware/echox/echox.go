// Package echox is an Echo binding for tollway.Gate. It is
// framework-free: callers can pass any Context implementation.
package echox

import (
	"net/http"
)

// GateHandler is the minimal surface this middleware uses from the
// main tollway package.
type GateHandler interface {
	Handle(r *http.Request) (any, error)
}

// Options configures the middleware.
type Options struct {
	Gate GateHandler
}

// Context is the subset of echo.Context the middleware needs.
type Context interface {
	Request() *http.Request
	Response() http.ResponseWriter
	JSON(code int, i any) error
	NoContent(code int) error
	Next() error
}

// MiddlewareFunc matches echo.MiddlewareFunc without importing Echo.
type MiddlewareFunc func(next func(c Context) error) func(c Context) error

// Middleware returns an Echo-compatible middleware.
func Middleware(opts Options) MiddlewareFunc {
	return func(next func(c Context) error) func(c Context) error {
		return func(c Context) error {
			_, err := opts.Gate.Handle(c.Request())
			if err != nil {
				return c.JSON(http.StatusInternalServerError, map[string]string{"error": "gate_error"})
			}
			return next(c)
		}
	}
}
