// Command tollway-gateway is a reverse proxy that charges per request for any
// upstream HTTP API, with routes and prices read from a JSON config file (#478).
//
// Status: routing, strict config validation, health endpoints, graceful shutdown
// and the body size limit are implemented. Payment verification is not: the
// default verifier refuses every request, so paid routes return 402 until a
// facilitator-backed verifier is wired in (depends on #476 and #472).
package main

import (
	"context"
	"flag"
	"log"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"
)

func main() {
	configPath := flag.String("config", "tollway-gateway.json", "path to the JSON config file")
	flag.Parse()

	cfg, err := LoadConfig(*configPath)
	if err != nil {
		log.Fatalf("tollway-gateway: %v", err)
	}
	if _, err := cfg.SignerKey(); err != nil {
		log.Fatalf("tollway-gateway: %v", err)
	}

	upstreamTimeout, _ := time.ParseDuration(cfg.Timeouts.Upstream)
	readHeaderTimeout, _ := time.ParseDuration(cfg.Timeouts.ReadHeader)
	shutdownTimeout, _ := time.ParseDuration(cfg.Timeouts.Shutdown)

	handler, err := NewHandler(cfg, nil, upstreamTimeout)
	if err != nil {
		log.Fatalf("tollway-gateway: %v", err)
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/healthz", func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	})
	mux.HandleFunc("/readyz", func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	})
	mux.Handle("/", handler)

	srv := &http.Server{
		Addr:              cfg.Listen,
		Handler:           mux,
		ReadHeaderTimeout: readHeaderTimeout,
		ReadTimeout:       2 * upstreamTimeout,
		WriteTimeout:      2 * upstreamTimeout,
	}

	stop := make(chan os.Signal, 1)
	signal.Notify(stop, syscall.SIGINT, syscall.SIGTERM)
	go func() {
		<-stop
		ctx, cancel := context.WithTimeout(context.Background(), shutdownTimeout)
		defer cancel()
		if err := srv.Shutdown(ctx); err != nil {
			log.Printf("tollway-gateway: shutdown: %v", err)
		}
	}()

	log.Printf("tollway-gateway listening on %s", cfg.Listen)
	if err := srv.ListenAndServe(); err != nil && err != http.ErrServerClosed {
		log.Fatalf("tollway-gateway: %v", err)
	}
}
