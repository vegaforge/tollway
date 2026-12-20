package tollway

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

const (
	testAsset = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA"
	testPayTo = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN"
)

func testOffer() PaymentOffer {
	return PaymentOffer{
		Resource: "https://api.example.com/quotes/latest",
		Amount:   "10000",
		Asset:    testAsset,
		PayTo:    testPayTo,
		Network:  NetworkTestnet,
		Models:   []SettlementModel{ModelX402},
	}
}

func testPayment() X402Payment {
	return X402Payment{
		Model:   ModelX402,
		Payload: json.RawMessage(`{"x402Version":2,"accepted":{"scheme":"exact"},"payload":{"transaction":"AAAA-base64-stellar-tx"}}`),
	}
}

func jsonHandler(status int, body string, calls *atomic.Int32) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if calls != nil {
			calls.Add(1)
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		_, _ = io.WriteString(w, body)
	}
}

func errorCode(t *testing.T, err error) ErrorCode {
	t.Helper()
	if err == nil {
		t.Fatalf("expected an error, got nil")
	}
	var te *TollwayError
	if !errors.As(err, &te) {
		t.Fatalf("expected *TollwayError, got %T: %v", err, err)
	}
	return te.Code
}

func TestHTTPFacilitatorVerifyShapeAndValidResponse(t *testing.T) {
	var gotMethod, gotPath string
	var gotBody map[string]json.RawMessage
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotMethod = r.Method
		gotPath = r.URL.Path
		data, err := io.ReadAll(r.Body)
		if err != nil {
			t.Fatalf("read body: %v", err)
		}
		if err := json.Unmarshal(data, &gotBody); err != nil {
			t.Fatalf("request body is not JSON: %v", err)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = io.WriteString(w, `{"isValid":true,"payer":"GPAYER"}`)
	}))
	defer server.Close()

	client, err := NewHTTPFacilitator(server.URL+"/", HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	payment := testPayment()
	result, err := client.Verify(context.Background(), VerifyInput{Payment: payment, Offer: testOffer()})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if !result.Valid || result.Payer != "GPAYER" || result.Nonce == "" {
		t.Fatalf("unexpected verify result: %+v", result)
	}
	if gotMethod != http.MethodPost || gotPath != "/verify" {
		t.Fatalf("unexpected request: %s %s", gotMethod, gotPath)
	}
	var version float64
	if err := json.Unmarshal(gotBody["x402Version"], &version); err != nil || version != 2 {
		t.Fatalf("x402Version = %s (%v), want 2", gotBody["x402Version"], err)
	}
	var requirements map[string]any
	if err := json.Unmarshal(gotBody["paymentRequirements"], &requirements); err != nil {
		t.Fatalf("paymentRequirements: %v", err)
	}
	for key, want := range map[string]any{
		"scheme":            "exact",
		"network":           StellarTestnetCAIP2,
		"asset":             testAsset,
		"amount":            "10000",
		"payTo":             testPayTo,
		"maxTimeoutSeconds": float64(DefaultMaxTimeoutSeconds),
	} {
		if requirements[key] != want {
			t.Fatalf("paymentRequirements[%q] = %v, want %v", key, requirements[key], want)
		}
	}
	var sentPayload any
	if err := json.Unmarshal(gotBody["paymentPayload"], &sentPayload); err != nil {
		t.Fatalf("paymentPayload: %v", err)
	}
	wantPayload := map[string]any{
		"x402Version": float64(2),
		"accepted":    map[string]any{"scheme": "exact"},
		"payload":     map[string]any{"transaction": "AAAA-base64-stellar-tx"},
	}
	if len(sentPayload.(map[string]any)) != len(wantPayload) {
		t.Fatalf("paymentPayload changed: %v", sentPayload)
	}
}

func TestHTTPFacilitatorVerifyRejectsWithoutTransaction(t *testing.T) {
	var calls atomic.Int32
	server := httptest.NewServer(jsonHandler(200, `{"isValid":true,"payer":"GPAYER"}`, &calls))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	payment := X402Payment{Model: ModelX402, Payload: json.RawMessage(`{"payload":{}}`)}
	result, err := client.Verify(context.Background(), VerifyInput{Payment: payment, Offer: testOffer()})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if result.Valid || result.Reason != "payment payload carries no transaction" {
		t.Fatalf("unexpected result: %+v", result)
	}
	if calls.Load() != 0 {
		t.Fatalf("facilitator was called %d times, want 0", calls.Load())
	}
}

func TestHTTPFacilitatorVerifyRejectionsAndInvalidResponses(t *testing.T) {
	cases := []struct {
		name    string
		status  int
		body    string
		valid   bool
		reason  string
		wantErr ErrorCode
	}{
		{name: "200 invalid", status: 200, body: `{"isValid":false,"invalidReason":"insufficient_funds"}`, reason: "insufficient_funds"},
		{name: "402 invalid", status: 402, body: `{"isValid":false,"invalidReason":"expired"}`, reason: "expired"},
		{name: "valid without payer", status: 200, body: `{"isValid":true}`, reason: "no payer"},
		{name: "missing isValid", status: 200, body: `{"payer":"GPAYER"}`, wantErr: ErrFacilitatorInvalidResp},
		{name: "non-boolean isValid", status: 200, body: `{"isValid":"yes"}`, wantErr: ErrFacilitatorInvalidResp},
		{name: "not JSON", status: 200, body: `<html>error</html>`, wantErr: ErrFacilitatorInvalidResp},
		{name: "unstructured 500", status: 500, body: `upstream boom`, wantErr: ErrFacilitatorUnavailable},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			server := httptest.NewServer(jsonHandler(tc.status, tc.body, nil))
			defer server.Close()
			client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
			if err != nil {
				t.Fatalf("NewHTTPFacilitator: %v", err)
			}
			result, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
			if tc.wantErr != "" {
				if code := errorCode(t, err); code != tc.wantErr {
					t.Fatalf("error code = %s, want %s", code, tc.wantErr)
				}
				return
			}
			if err != nil {
				t.Fatalf("Verify: %v", err)
			}
			if result.Valid != tc.valid {
				t.Fatalf("Valid = %v, want %v", result.Valid, tc.valid)
			}
			if tc.reason != "" && !strings.Contains(result.Reason, tc.reason) {
				t.Fatalf("Reason = %q, want to contain %q", result.Reason, tc.reason)
			}
		})
	}
}

func TestHTTPFacilitatorMainnetCAIP2(t *testing.T) {
	var got map[string]any
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		data, _ := io.ReadAll(r.Body)
		var envelope struct {
			PaymentRequirements map[string]any `json:"paymentRequirements"`
		}
		_ = json.Unmarshal(data, &envelope)
		got = envelope.PaymentRequirements
		_, _ = io.WriteString(w, `{"isValid":true,"payer":"GPAYER"}`)
	}))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	offer := testOffer()
	offer.Network = NetworkMainnet
	if _, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: offer}); err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if got["network"] != StellarPubnetCAIP2 {
		t.Fatalf("network = %v, want %s", got["network"], StellarPubnetCAIP2)
	}
}

func TestHTTPFacilitatorVerifyEmitsNonceStableAcrossCalls(t *testing.T) {
	server := httptest.NewServer(jsonHandler(200, `{"isValid":true,"payer":"GPAYER"}`, nil))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	first, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if err != nil {
		t.Fatalf("first Verify: %v", err)
	}
	second, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if err != nil {
		t.Fatalf("second Verify: %v", err)
	}
	if first.Nonce == "" || first.Nonce != second.Nonce {
		t.Fatalf("nonces differ: %q vs %q", first.Nonce, second.Nonce)
	}
}

func TestHTTPFacilitatorSettle(t *testing.T) {
	var gotPath string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotPath = r.URL.Path
		_, _ = io.WriteString(w, `{"success":true,"transaction":"TXHASH"}`)
	}))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	result, err := client.Settle(context.Background(), SettleInput{
		Payment: testPayment(), Offer: testOffer(), Payer: "GPAYER", Nonce: "n",
	})
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if !result.Settled || result.TxHash != "TXHASH" || gotPath != "/settle" {
		t.Fatalf("unexpected settle result %+v at %s", result, gotPath)
	}
}

func TestHTTPFacilitatorSettleRejectionsAndInvalidResponses(t *testing.T) {
	cases := []struct {
		name    string
		status  int
		body    string
		settled bool
		reason  string
		wantErr ErrorCode
	}{
		{name: "402 rejection", status: 402, body: `{"success":false,"errorReason":"settlement_failed"}`, reason: "settlement_failed"},
		{name: "missing success", status: 200, body: `{"transaction":"TX"}`, wantErr: ErrFacilitatorInvalidResp},
		{name: "success without transaction", status: 200, body: `{"success":true}`, wantErr: ErrFacilitatorInvalidResp},
		{name: "not JSON", status: 200, body: `nope`, wantErr: ErrFacilitatorInvalidResp},
		{name: "unstructured 500", status: 500, body: `boom`, wantErr: ErrFacilitatorUnavailable},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			server := httptest.NewServer(jsonHandler(tc.status, tc.body, nil))
			defer server.Close()
			client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
			if err != nil {
				t.Fatalf("NewHTTPFacilitator: %v", err)
			}
			result, err := client.Settle(context.Background(), SettleInput{
				Payment: testPayment(), Offer: testOffer(), Payer: "GPAYER", Nonce: "n",
			})
			if tc.wantErr != "" {
				if code := errorCode(t, err); code != tc.wantErr {
					t.Fatalf("error code = %s, want %s", code, tc.wantErr)
				}
				return
			}
			if err != nil {
				t.Fatalf("Settle: %v", err)
			}
			if result.Settled != tc.settled || result.Reason != tc.reason {
				t.Fatalf("unexpected result: %+v", result)
			}
		})
	}
}

func TestHTTPFacilitatorSettleRejectsWithoutTransaction(t *testing.T) {
	var calls atomic.Int32
	server := httptest.NewServer(jsonHandler(200, `{"success":true,"transaction":"TX"}`, &calls))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	payment := X402Payment{Model: ModelX402, Payload: json.RawMessage(`{"payload":{}}`)}
	result, err := client.Settle(context.Background(), SettleInput{Payment: payment, Offer: testOffer(), Nonce: "n"})
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if result.Settled || !strings.Contains(result.Reason, "no transaction") {
		t.Fatalf("unexpected result: %+v", result)
	}
	if calls.Load() != 0 {
		t.Fatalf("facilitator was called %d times, want 0", calls.Load())
	}
}

func TestHTTPFacilitatorSupported(t *testing.T) {
	var method, path string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		method, path = r.Method, r.URL.Path
		_, _ = io.WriteString(w, `{"kinds":[{"x402Version":2,"scheme":"exact","network":"stellar:testnet","extra":{"areFeesSponsored":true}}],"extensions":["offer-receipt"],"signers":{"stellar:testnet":["ed25519"]}}`)
	}))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	capabilities, err := client.Supported(context.Background())
	if err != nil {
		t.Fatalf("Supported: %v", err)
	}
	if method != http.MethodGet || path != "/supported" {
		t.Fatalf("unexpected request: %s %s", method, path)
	}
	if len(capabilities.Kinds) != 1 || capabilities.Kinds[0].Network != StellarTestnetCAIP2 {
		t.Fatalf("unexpected kinds: %+v", capabilities.Kinds)
	}
	if len(capabilities.Extensions) != 1 || capabilities.Extensions[0] != "offer-receipt" {
		t.Fatalf("unexpected extensions: %+v", capabilities.Extensions)
	}
	if len(capabilities.Signers["stellar:testnet"]) != 1 {
		t.Fatalf("unexpected signers: %+v", capabilities.Signers)
	}
}

func TestHTTPFacilitatorSupportedInvalidBody(t *testing.T) {
	server := httptest.NewServer(jsonHandler(200, `{"kinds":"nope"}`, nil))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	if code := errorCode(t, func() error {
		_, err := client.Supported(context.Background())
		return err
	}()); code != ErrFacilitatorInvalidResp {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorInvalidResp)
	}
}

func TestHTTPFacilitatorAuthHeaders(t *testing.T) {
	var gotAuth string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotAuth = r.Header.Get("Authorization")
		_, _ = io.WriteString(w, `{"isValid":true,"payer":"GPAYER"}`)
	}))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{
		AuthHeaders: func(operation string) (map[string]string, error) {
			return map[string]string{"Authorization": "Bearer " + operation}, nil
		},
	})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	if _, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()}); err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if gotAuth != "Bearer verify" {
		t.Fatalf("Authorization = %q, want Bearer verify", gotAuth)
	}
}

func TestHTTPFacilitatorAuthHeaderError(t *testing.T) {
	server := httptest.NewServer(jsonHandler(200, `{"isValid":true,"payer":"GPAYER"}`, nil))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{
		AuthHeaders: func(string) (map[string]string, error) {
			return nil, errors.New("no credentials")
		},
	})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	_, err = client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
}

func TestHTTPFacilitatorBoundsResponseBody(t *testing.T) {
	body := `{"isValid":true,"payer":"` + strings.Repeat("A", maxControlPlaneBytes) + `"}`
	server := httptest.NewServer(jsonHandler(200, body, nil))
	defer server.Close()
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	_, err = client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if code := errorCode(t, err); code != ErrFacilitatorInvalidResp {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorInvalidResp)
	}
}

func TestHTTPFacilitatorTransportFailure(t *testing.T) {
	server := httptest.NewServer(jsonHandler(200, `{}`, nil))
	url := server.URL
	server.Close()
	client, err := NewHTTPFacilitator(url, HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	_, err = client.Settle(context.Background(), SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "n"})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
	if !IsPreSendFailure(err) {
		t.Fatalf("a refused connection must count as pre-send: %v", err)
	}
}

func TestHTTPFacilitatorTimesOutUsingConfiguredTimeout(t *testing.T) {
	release := make(chan struct{})
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	defer server.Close()
	defer close(release)
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{Timeout: 20 * time.Millisecond})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	started := time.Now()
	_, err = client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
	if elapsed := time.Since(started); elapsed > 2*time.Second {
		t.Fatalf("Verify waited %s, want the configured timeout", elapsed)
	}
}

func TestHTTPFacilitatorTimesOutWithCustomClient(t *testing.T) {
	release := make(chan struct{})
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	defer server.Close()
	defer close(release)
	client, err := NewHTTPFacilitator(server.URL, HTTPFacilitatorOptions{
		Timeout: 20 * time.Millisecond,
		Client:  &http.Client{},
	})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	_, err = client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
}

func TestNewHTTPFacilitatorValidation(t *testing.T) {
	if _, err := NewHTTPFacilitator("", HTTPFacilitatorOptions{}); errorCode(t, err) != ErrFacilitatorUnavailable {
		t.Fatalf("empty URL must fail with facilitator-unavailable")
	}
	if _, err := NewHTTPFacilitator("https://facilitator.test", HTTPFacilitatorOptions{Timeout: -time.Second}); errorCode(t, err) != ErrFacilitatorUnavailable {
		t.Fatalf("negative timeout must fail with facilitator-unavailable")
	}
}

func TestHTTPFacilitatorIdempotencyKey(t *testing.T) {
	client, err := NewHTTPFacilitator("https://facilitator.test", HTTPFacilitatorOptions{})
	if err != nil {
		t.Fatalf("NewHTTPFacilitator: %v", err)
	}
	first, ok, err := client.IdempotencyKey(testPayment())
	if err != nil || !ok || first == "" {
		t.Fatalf("IdempotencyKey = %q, %v, %v", first, ok, err)
	}
	second, ok, err := client.IdempotencyKey(testPayment())
	if err != nil || !ok || first != second {
		t.Fatalf("IdempotencyKey is not stable: %q vs %q (%v)", first, second, err)
	}
	missing, ok, err := client.IdempotencyKey(X402Payment{Model: ModelX402, Payload: json.RawMessage(`{"payload":{}}`)})
	if err != nil || ok || missing != "" {
		t.Fatalf("IdempotencyKey without transaction = %q, %v, %v", missing, ok, err)
	}
}

func TestDeriveNonceIsBase64URLDigest(t *testing.T) {
	got := DeriveNonce("transaction")
	if got != DeriveNonce("transaction") {
		t.Fatalf("DeriveNonce is not stable")
	}
	if got == DeriveNonce("other") {
		t.Fatalf("different transactions must derive different nonces")
	}
	if strings.ContainsAny(got, "+/=") {
		t.Fatalf("DeriveNonce is not base64url without padding: %q", got)
	}
}

func TestToPaymentRequirements(t *testing.T) {
	offer := testOffer()
	offer.Quote = "quote-1"
	requirements, err := ToPaymentRequirements(offer, X402Terms{
		MaxTimeoutSeconds: 30,
		Extra:             map[string]any{"areFeesSponsored": true},
	})
	if err != nil {
		t.Fatalf("ToPaymentRequirements: %v", err)
	}
	if requirements.Scheme != StellarExactScheme || requirements.Network != StellarTestnetCAIP2 {
		t.Fatalf("unexpected requirements: %+v", requirements)
	}
	if requirements.MaxTimeoutSeconds != 30 {
		t.Fatalf("MaxTimeoutSeconds = %d, want 30", requirements.MaxTimeoutSeconds)
	}
	if requirements.Extra["areFeesSponsored"] != true || requirements.Extra["tollwayQuote"] != "quote-1" {
		t.Fatalf("unexpected extra: %+v", requirements.Extra)
	}
	offer.Network = "unknown"
	if _, err := ToPaymentRequirements(offer, X402Terms{}); err == nil {
		t.Fatalf("unknown network must fail")
	}
}

func TestMockFacilitator(t *testing.T) {
	mock := NewMockFacilitator()
	if !mock.AcceptsMockPayments {
		t.Fatalf("NewMockFacilitator must accept mock payments")
	}
	payment := testPayment()
	verified, err := mock.Verify(context.Background(), VerifyInput{Payment: payment, Offer: testOffer()})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if !verified.Valid || verified.Payer == "" || verified.Nonce != mockHex("AAAA-base64-stellar-tx", 32) {
		t.Fatalf("unexpected verify result: %+v", verified)
	}
	settled, err := mock.Settle(context.Background(), SettleInput{
		Payment: payment, Offer: testOffer(), Payer: verified.Payer, Nonce: verified.Nonce,
	})
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if !settled.Settled || settled.TxHash != mockHex(verified.Nonce+":"+testOffer().Resource, 64) {
		t.Fatalf("unexpected settle result: %+v", settled)
	}
	capabilities, err := mock.Supported(context.Background())
	if err != nil {
		t.Fatalf("Supported: %v", err)
	}
	if FindMatchingKind(capabilities, NetworkTestnet) == nil {
		t.Fatalf("mock facilitator must cover testnet")
	}
}
