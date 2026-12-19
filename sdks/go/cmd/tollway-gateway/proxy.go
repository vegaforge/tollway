package main

import (
	"encoding/json"
	"net/http"
	"net/http/httputil"
	"net/url"
	"strings"
	"time"
)

// PaymentVerifier decides whether a request carries a valid payment for its route.
// It returns the receipt id to forward upstream. A false result means the
// request is refused and never reaches the upstream.
type PaymentVerifier interface {
	Verify(r *http.Request, route Route) (receiptID string, ok bool)
}

// denyAll refuses every request. It is the default until a facilitator-backed
// verifier is wired in, so an unconfigured gateway cannot serve paid routes for free.
type denyAll struct{}

func (denyAll) Verify(*http.Request, Route) (string, bool) { return "", false }

// NewHandler returns the gateway handler for cfg. Requests that match no route
// are refused with 404. Matching requests without a verified payment get 402.
func NewHandler(cfg *Config, verifier PaymentVerifier, upstreamTimeout time.Duration) (http.Handler, error) {
	target, err := url.Parse(cfg.Upstream)
	if err != nil {
		return nil, err
	}
	if verifier == nil {
		verifier = denyAll{}
	}
	proxy := httputil.NewSingleHostReverseProxy(target)
	proxy.Transport = &http.Transport{
		ResponseHeaderTimeout: upstreamTimeout,
		IdleConnTimeout:       90 * time.Second,
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		route, ok := matchRoute(cfg.Routes, r)
		if !ok {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "no_route"})
			return
		}
		r.Body = http.MaxBytesReader(w, r.Body, cfg.MaxBodyBytes)
		receiptID, paid := verifier.Verify(r, route)
		if !paid {
			w.Header().Set("Content-Type", "application/json")
			w.Header().Set("X-Tollway-Price", route.Price)
			writeJSON(w, http.StatusPaymentRequired, map[string]string{
				"error": "payment_required",
				"price": route.Price,
			})
			return
		}
		r.Header.Set(cfg.ReceiptHeader, receiptID)
		proxy.ServeHTTP(w, r)
	}), nil
}

// matchRoute returns the first route whose method and path prefix match r.
func matchRoute(routes []Route, r *http.Request) (Route, bool) {
	for _, route := range routes {
		if r.Method == route.Method && strings.HasPrefix(r.URL.Path, route.PathPrefix) {
			return route, true
		}
	}
	return Route{}, false
}

func writeJSON(w http.ResponseWriter, status int, body any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(body)
}
