package main

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

const validConfig = `{
  "listen": ":8080",
  "upstream": "http://127.0.0.1:9999",
  "receiptHeader": "X-Tollway-Receipt",
  "signerKeyEnv": "TOLLWAY_SIGNER_KEY",
  "routes": [{"method": "GET", "pathPrefix": "/v1/paid", "price": "10000"}],
  "timeouts": {"readHeader": "5s", "upstream": "10s", "shutdown": "15s"},
  "maxBodyBytes": 1048576
}`

type allowAll struct{ receipt string }

func (a allowAll) Verify(*http.Request, Route) (string, bool) { return a.receipt, true }

func TestParseConfigRejectsUnknownFields(t *testing.T) {
	bad := strings.Replace(validConfig, `"listen"`, `"listn": ":8080", "listen"`, 1)
	if _, err := ParseConfig([]byte(bad)); err == nil {
		t.Fatal("expected unknown field to be rejected")
	}
}

func TestParseConfigAcceptsValidConfig(t *testing.T) {
	cfg, err := ParseConfig([]byte(validConfig))
	if err != nil {
		t.Fatalf("valid config rejected: %v", err)
	}
	if len(cfg.Routes) != 1 {
		t.Fatalf("routes = %d, want 1", len(cfg.Routes))
	}
}

func TestUnpaidRequestNeverReachesUpstream(t *testing.T) {
	upstreamHit := false
	upstream := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {
		upstreamHit = true
	}))
	defer upstream.Close()

	cfg, _ := ParseConfig([]byte(strings.Replace(validConfig, "http://127.0.0.1:9999", upstream.URL, 1)))
	h, err := NewHandler(cfg, nil, 5*time.Second)
	if err != nil {
		t.Fatal(err)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/v1/paid/x", nil))

	if rec.Code != http.StatusPaymentRequired {
		t.Fatalf("status = %d, want 402", rec.Code)
	}
	if upstreamHit {
		t.Fatal("unpaid request reached the upstream")
	}
}

func TestPaidRequestForwardsReceiptHeader(t *testing.T) {
	var got string
	upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		got = r.Header.Get("X-Tollway-Receipt")
		w.WriteHeader(http.StatusOK)
	}))
	defer upstream.Close()

	cfg, _ := ParseConfig([]byte(strings.Replace(validConfig, "http://127.0.0.1:9999", upstream.URL, 1)))
	h, _ := NewHandler(cfg, allowAll{receipt: "rcpt-123"}, 5*time.Second)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/v1/paid/x", nil))

	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200", rec.Code)
	}
	if got != "rcpt-123" {
		t.Fatalf("upstream receipt header = %q, want rcpt-123", got)
	}
}

func TestUnknownRouteIsNotFound(t *testing.T) {
	cfg, _ := ParseConfig([]byte(validConfig))
	h, _ := NewHandler(cfg, allowAll{receipt: "r"}, 5*time.Second)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/v1/paid/x", nil))
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404", rec.Code)
	}
}
