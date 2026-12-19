// Package ginx is a Gin binding for tollway.Gate. It is framework-free:
// the gin.Context interface is reproduced here as a tiny interface so
// callers can pass any value that satisfies it.
package ginx

import (
	"net/http"
)

// GateHandler is the minimal surface this middleware uses from the
// main tollway package. Keeping it as an interface avoids an import
// cycle during the gradual Go SDK roll-out.
type GateHandler interface {
	Handle(r *http.Request) (any, error)
}

// Options configures the middleware.
type Options struct {
	Gate GateHandler
}

// HandlerFunc matches gin.HandlerFunc without importing Gin.
type HandlerFunc func(c Context)

// Context is the subset of gin.Context the middleware needs.
type Context interface {
	Request() *http.Request
	Writer() http.ResponseWriter
	Next()
	AbortWithStatusJSON(code int, obj any)
}

// Middleware returns a Gin-compatible middleware.
func Middleware(opts Options) HandlerFunc {
	return func(c Context) {
		_, err := opts.Gate.Handle(c.Request())
		if err != nil {
			c.AbortWithStatusJSON(http.StatusInternalServerError, map[string]string{"error": "gate_error"})
			return
		}
		c.Next()
	}
}
