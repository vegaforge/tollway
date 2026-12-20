package tollway

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

// A facilitator verifies a signed payment and settles it on chain, exposing
// `/verify`, `/settle` and `/supported`. Tollway calls one; it never is one.

// maxControlPlaneBytes bounds the facilitator responses this client buffers.
// Control-plane JSON is small, so a tight limit is enough. It matches
// `MAX_CONTROL_PLANE_RESPONSE_BYTES` in `@x402/core`.
const maxControlPlaneBytes = 1 << 20

// DefaultFacilitatorTimeout is the transport deadline for each facilitator
// call, matching `@x402/core`'s 90 seconds.
const DefaultFacilitatorTimeout = 90 * time.Second

// X402Payment is the agent's signed x402 payment as the gate forwards it:
// the settlement model it was produced for, and the x402 `PaymentPayload` on
// the wire, which this client sends to the facilitator unchanged.
type X402Payment struct {
	Model SettlementModel `json:"model"`
	// Payload is the x402 PaymentPayload. It is forwarded verbatim so the
	// facilitator sees the agent's own `accepted` terms.
	Payload json.RawMessage `json:"payload"`
}

// VerifyInput is a payment to check before settling it.
type VerifyInput struct {
	Payment X402Payment
	Offer   PaymentOffer
}

// VerifyResult is the outcome of checking a payment before settling it. A
// valid payment carries the payer and the nonce, the idempotency key derived
// from the signed payment.
type VerifyResult struct {
	Valid  bool
	Payer  string
	Nonce  string
	Reason string
}

// SettleInput is a verified x402 payment to settle, with the payer and nonce
// verification that produced it.
type SettleInput struct {
	Payment X402Payment
	Offer   PaymentOffer
	Payer   string
	Nonce   string
}

// SettleResult is the outcome of settling: the transaction hash, or why
// settlement failed.
type SettleResult struct {
	Settled bool
	TxHash  string
	Reason  string
}

// FacilitatorClient is the gate's view of an x402 facilitator: verify, then
// settle, plus a capability check. NewHTTPFacilitator talks to a real one and
// NewMockFacilitator runs offline.
//
// `Supported` returns the full x402 supported response mapped to
// FacilitatorCapabilities and schema-checked at the boundary, so callers can
// validate paywalls against it. `/supported` does not advertise which assets
// a facilitator will accept: that is only confirmed by the first `/verify`.
type FacilitatorClient interface {
	// IdempotencyKey is the nonce `verify` would return for this payment,
	// derived without a network call. The second result is false when it
	// cannot be derived. The gate uses it to find a settled payment in its
	// cache before verifying: once a payment settles on chain its
	// authorization nonce is spent, so verifying a retry fails.
	IdempotencyKey(payment X402Payment) (string, bool, error)
	Verify(ctx context.Context, input VerifyInput) (VerifyResult, error)
	Settle(ctx context.Context, input SettleInput) (SettleResult, error)
	Supported(ctx context.Context) (FacilitatorCapabilities, error)
}

// X402Terms are the x402 terms an offer becomes: the timeout and the
// scheme's `extra` data.
type X402Terms struct {
	// MaxTimeoutSeconds is how long the payment stays valid. Maps to
	// `PaymentRequirements.maxTimeoutSeconds`. Defaults to 60.
	MaxTimeoutSeconds int
	// Extra is scheme-specific data passed through as
	// `PaymentRequirements.extra`.
	Extra map[string]any
}

// DefaultMaxTimeoutSeconds is the default for
// `PaymentRequirements.maxTimeoutSeconds`.
const DefaultMaxTimeoutSeconds = 60

// PaymentRequirements is the x402 V2 `PaymentRequirements` object: the terms
// the gate sends in its 402 challenge, so the client signs exactly what the
// facilitator is asked to verify.
type PaymentRequirements struct {
	Scheme            string         `json:"scheme"`
	Network           string         `json:"network"`
	Amount            string         `json:"amount"`
	Asset             string         `json:"asset"`
	PayTo             string         `json:"payTo"`
	MaxTimeoutSeconds int            `json:"maxTimeoutSeconds"`
	Extra             map[string]any `json:"extra"`
}

// ToPaymentRequirements builds the x402 `PaymentRequirements` for an offer.
// A dynamic-price quote rides in `extra`, so the client signs it and echoes
// it back unchanged; the facilitator ignores keys it does not read.
func ToPaymentRequirements(offer PaymentOffer, terms X402Terms) (PaymentRequirements, error) {
	network, err := NetworkToCAIP2(offer.Network)
	if err != nil {
		return PaymentRequirements{}, err
	}
	maxTimeout := terms.MaxTimeoutSeconds
	if maxTimeout == 0 {
		maxTimeout = DefaultMaxTimeoutSeconds
	}
	extra := make(map[string]any, len(terms.Extra)+1)
	for key, value := range terms.Extra {
		extra[key] = value
	}
	if offer.Quote != "" {
		extra["tollwayQuote"] = offer.Quote
	}
	return PaymentRequirements{
		Scheme:            StellarExactScheme,
		Network:           network,
		Amount:            offer.Amount,
		Asset:             offer.Asset,
		PayTo:             offer.PayTo,
		MaxTimeoutSeconds: maxTimeout,
		Extra:             extra,
	}, nil
}

// transactionOf returns the signed Stellar transaction inside a V2
// `PaymentPayload`, or ok=false when the payload carries none. The
// transaction is what the facilitator verifies, and its digest is the
// idempotency nonce.
func transactionOf(payment X402Payment) (string, bool) {
	var payload struct {
		Payload struct {
			Transaction string `json:"transaction"`
		} `json:"payload"`
	}
	if err := json.Unmarshal(payment.Payload, &payload); err != nil {
		return "", false
	}
	if payload.Payload.Transaction == "" {
		return "", false
	}
	return payload.Payload.Transaction, true
}

// DeriveNonce is a stable idempotency key for a payment. The signed
// transaction envelope is unique per payment, so its SHA-256 digest dedupes
// retries of the same payment without leaking the envelope into cache keys or
// logs. It is the base64url digest `@x402/core` produces.
func DeriveNonce(transaction string) string {
	digest := sha256.Sum256([]byte(transaction))
	return base64.RawURLEncoding.EncodeToString(digest[:])
}

// HTTPFacilitatorOptions configure NewHTTPFacilitator.
type HTTPFacilitatorOptions struct {
	X402Terms
	// AuthHeaders returns per-operation auth headers, for facilitators that
	// gate `/verify` and `/settle`. The operation is "verify", "settle" or
	// "supported".
	AuthHeaders func(operation string) (map[string]string, error)
	// Timeout is the transport deadline for each request. The deadline it
	// produces closes the connection, which the gate's own deadline cannot
	// do. Defaults to DefaultFacilitatorTimeout. A `/settle` that hits it may
	// already have reached the facilitator, so the gate holds that payment;
	// keep the hold longer than this deadline plus the authorization lifetime.
	Timeout time.Duration
	// Client is the HTTP client to use. Defaults to a client with the
	// configured timeout. The caller owns the connection lifecycle.
	Client *http.Client
}

// httpFacilitator calls a real facilitator over HTTP, speaking the x402 V2
// wire format from `@x402/core`. It maps Tollway's offer onto
// `PaymentRequirements`, forwards the agent's decoded `PaymentPayload`
// unchanged, and maps the responses back to Tollway's result shapes.
type httpFacilitator struct {
	baseURL string
	options HTTPFacilitatorOptions
	client  *http.Client
}

// NewHTTPFacilitator creates a facilitator client for the facilitator at
// baseURL (trailing slashes are stripped).
func NewHTTPFacilitator(baseURL string, options HTTPFacilitatorOptions) (FacilitatorClient, error) {
	baseURL = strings.TrimRight(baseURL, "/")
	if baseURL == "" {
		return nil, NewError(ErrFacilitatorUnavailable, "NewHTTPFacilitator: base URL is required")
	}
	timeout := options.Timeout
	if timeout == 0 {
		timeout = DefaultFacilitatorTimeout
	}
	if timeout <= 0 {
		return nil, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("NewHTTPFacilitator: timeout must be positive, got %s", timeout))
	}
	client := options.Client
	if client == nil {
		client = &http.Client{Timeout: timeout}
	}
	options.Timeout = timeout
	return &httpFacilitator{baseURL: baseURL, options: options, client: client}, nil
}

func (f *httpFacilitator) IdempotencyKey(payment X402Payment) (string, bool, error) {
	transaction, ok := transactionOf(payment)
	if !ok {
		return "", false, nil
	}
	return DeriveNonce(transaction), true, nil
}

type facilitatorRequest struct {
	X402Version         int                 `json:"x402Version"`
	PaymentPayload      json.RawMessage     `json:"paymentPayload"`
	PaymentRequirements PaymentRequirements `json:"paymentRequirements"`
}

// do posts a facilitator request and reads the bounded response body.
// A body over the limit, or a body that is not JSON, is
// `facilitator-invalid-response`; a transport failure is
// `facilitator-unavailable` keeping the cause, so the failover client can
// tell a connection that was never made from one that was.
func (f *httpFacilitator) do(ctx context.Context, operation, method, path string, body []byte) ([]byte, int, error) {
	callCtx, cancel := context.WithTimeout(ctx, f.options.Timeout)
	defer cancel()
	var reader io.Reader
	if body != nil {
		reader = bytes.NewReader(body)
	}
	req, err := http.NewRequestWithContext(callCtx, method, f.baseURL+path, reader)
	if err != nil {
		return nil, 0, WrapError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /%s request could not be built: %s", operation, err), err)
	}
	req.Header.Set("Content-Type", "application/json")
	if f.options.AuthHeaders != nil {
		headers, err := f.options.AuthHeaders(operation)
		if err != nil {
			return nil, 0, WrapError(ErrFacilitatorUnavailable,
				fmt.Sprintf("facilitator /%s auth headers could not be built: %s", operation, err), err)
		}
		for key, value := range headers {
			req.Header.Set(key, value)
		}
	}
	resp, err := f.client.Do(req)
	if err != nil {
		return nil, 0, WrapError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /%s request failed: %s", operation, errorMessage(err)), err)
	}
	defer func() {
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, maxControlPlaneBytes))
		_ = resp.Body.Close()
	}()
	limited := io.LimitReader(resp.Body, maxControlPlaneBytes+1)
	data, err := io.ReadAll(limited)
	if err != nil {
		return nil, resp.StatusCode, WrapError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /%s response could not be read: %s", operation, errorMessage(err)), err)
	}
	if len(data) > maxControlPlaneBytes {
		return nil, resp.StatusCode, NewError(ErrFacilitatorInvalidResp,
			fmt.Sprintf("facilitator /%s response exceeded %d bytes", operation, maxControlPlaneBytes))
	}
	return data, resp.StatusCode, nil
}

func (f *httpFacilitator) Verify(ctx context.Context, input VerifyInput) (VerifyResult, error) {
	transaction, ok := transactionOf(input.Payment)
	if !ok {
		return VerifyResult{Valid: false, Reason: "payment payload carries no transaction"}, nil
	}
	requirements, err := ToPaymentRequirements(input.Offer, f.options.X402Terms)
	if err != nil {
		return VerifyResult{}, err
	}
	body, err := json.Marshal(facilitatorRequest{
		X402Version:         2,
		PaymentPayload:      input.Payment.Payload,
		PaymentRequirements: requirements,
	})
	if err != nil {
		return VerifyResult{}, WrapError(ErrFacilitatorUnavailable,
			"facilitator /verify request body could not be encoded", err)
	}
	data, status, err := f.do(ctx, "verify", http.MethodPost, "/verify", body)
	if err != nil {
		return VerifyResult{}, err
	}
	if status < 200 || status >= 300 {
		// A structured rejection (often a 4xx with an `isValid: false` body)
		// is a declined payment, not a transport failure.
		if rejection, found := parseVerifyRejection(data); found {
			return rejection, nil
		}
		return VerifyResult{}, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /verify failed (%d): %s", status, responseExcerpt(data)))
	}
	var response struct {
		IsValid        *bool  `json:"isValid"`
		InvalidReason  string `json:"invalidReason"`
		InvalidMessage string `json:"invalidMessage"`
		Payer          string `json:"payer"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return VerifyResult{}, WrapError(ErrFacilitatorInvalidResp,
			"facilitator /verify returned a body that is not JSON", err)
	}
	if response.IsValid == nil {
		return VerifyResult{}, NewError(ErrFacilitatorInvalidResp,
			"facilitator /verify isValid is invalid: must be a boolean")
	}
	if !*response.IsValid {
		return VerifyResult{
			Valid:  false,
			Reason: reasonOr(response.InvalidReason, response.InvalidMessage, "payment rejected"),
		}, nil
	}
	if response.Payer == "" {
		return VerifyResult{Valid: false, Reason: "facilitator verified the payment but returned no payer"}, nil
	}
	return VerifyResult{Valid: true, Payer: response.Payer, Nonce: DeriveNonce(transaction)}, nil
}

func (f *httpFacilitator) Settle(ctx context.Context, input SettleInput) (SettleResult, error) {
	if _, ok := transactionOf(input.Payment); !ok {
		return SettleResult{Settled: false, Reason: "payment payload carries no transaction"}, nil
	}
	requirements, err := ToPaymentRequirements(input.Offer, f.options.X402Terms)
	if err != nil {
		return SettleResult{}, err
	}
	body, err := json.Marshal(facilitatorRequest{
		X402Version:         2,
		PaymentPayload:      input.Payment.Payload,
		PaymentRequirements: requirements,
	})
	if err != nil {
		return SettleResult{}, WrapError(ErrFacilitatorUnavailable,
			"facilitator /settle request body could not be encoded", err)
	}
	data, status, err := f.do(ctx, "settle", http.MethodPost, "/settle", body)
	if err != nil {
		return SettleResult{}, err
	}
	if status < 200 || status >= 300 {
		if rejection, found := parseSettleRejection(data); found {
			return rejection, nil
		}
		return SettleResult{}, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /settle failed (%d): %s", status, responseExcerpt(data)))
	}
	var response struct {
		Success      *bool  `json:"success"`
		ErrorReason  string `json:"errorReason"`
		ErrorMessage string `json:"errorMessage"`
		Transaction  string `json:"transaction"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return SettleResult{}, WrapError(ErrFacilitatorInvalidResp,
			"facilitator /settle returned a body that is not JSON", err)
	}
	if response.Success == nil {
		return SettleResult{}, NewError(ErrFacilitatorInvalidResp,
			"facilitator /settle success is invalid: must be a boolean")
	}
	if !*response.Success {
		return SettleResult{
			Settled: false,
			Reason:  reasonOr(response.ErrorReason, response.ErrorMessage, "settlement rejected"),
		}, nil
	}
	if response.Transaction == "" {
		return SettleResult{}, NewError(ErrFacilitatorInvalidResp,
			"facilitator /settle transaction is invalid: must be a non-empty string")
	}
	return SettleResult{Settled: true, TxHash: response.Transaction}, nil
}

func (f *httpFacilitator) Supported(ctx context.Context) (FacilitatorCapabilities, error) {
	data, status, err := f.do(ctx, "supported", http.MethodGet, "/supported", nil)
	if err != nil {
		return FacilitatorCapabilities{}, err
	}
	if status < 200 || status >= 300 {
		return FacilitatorCapabilities{}, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("facilitator /supported failed (%d): %s", status, responseExcerpt(data)))
	}
	// Parse at the boundary into Tollway's type. A malformed body throws
	// `facilitator-invalid-response` naming the field.
	return ParseFacilitatorCapabilities(data)
}

// parseVerifyRejection turns an error-status body that carries `isValid`
// into a declined payment, the way `VerifyError` does in `@x402/core`.
func parseVerifyRejection(data []byte) (VerifyResult, bool) {
	var response struct {
		IsValid        *bool  `json:"isValid"`
		InvalidReason  string `json:"invalidReason"`
		InvalidMessage string `json:"invalidMessage"`
	}
	if err := json.Unmarshal(data, &response); err != nil || response.IsValid == nil {
		return VerifyResult{}, false
	}
	return VerifyResult{
		Valid:  false,
		Reason: reasonOr(response.InvalidReason, response.InvalidMessage, "payment rejected"),
	}, true
}

// parseSettleRejection turns an error-status body that carries `success`
// into a failed settlement, the way `SettleError` does in `@x402/core`.
func parseSettleRejection(data []byte) (SettleResult, bool) {
	var response struct {
		Success      *bool  `json:"success"`
		ErrorReason  string `json:"errorReason"`
		ErrorMessage string `json:"errorMessage"`
	}
	if err := json.Unmarshal(data, &response); err != nil || response.Success == nil {
		return SettleResult{}, false
	}
	return SettleResult{
		Settled: false,
		Reason:  reasonOr(response.ErrorReason, response.ErrorMessage, "settlement rejected"),
	}, true
}

// reasonOr returns the first non-empty candidate, falling back to the last.
func reasonOr(candidates ...string) string {
	for _, candidate := range candidates {
		if candidate != "" {
			return candidate
		}
	}
	return "unknown reason"
}

func responseExcerpt(data []byte) string {
	compact := strings.Join(strings.Fields(string(data)), " ")
	if compact == "" {
		return "<empty response>"
	}
	const limit = 200
	if len(compact) <= limit {
		return compact
	}
	return compact[:limit-3] + "..."
}

func errorMessage(err error) string {
	if err == nil {
		return ""
	}
	return err.Error()
}

// MockFacilitator is the offline facilitator for tests and the demo. Any
// payload with a transaction is valid; payer, nonce and tx hash are derived
// from it, so runs and retries are deterministic with no network.
type MockFacilitator struct {
	// AcceptsMockPayments marks this client the way `createMockFacilitator`
	// does, so the gate can skip its local pre-validation for it. It must
	// never be set on a client that talks to a real facilitator.
	AcceptsMockPayments bool
	// Capabilities is what Supported answers. Defaults to v2 `exact` on every
	// Stellar network with sponsored fees.
	Capabilities *FacilitatorCapabilities
}

// NewMockFacilitator returns an offline facilitator for tests and MOCK_MODE.
func NewMockFacilitator() *MockFacilitator { return &MockFacilitator{AcceptsMockPayments: true} }

func (m *MockFacilitator) IdempotencyKey(payment X402Payment) (string, bool, error) {
	transaction, ok := transactionOf(payment)
	if !ok {
		return "", false, nil
	}
	return mockHex(transaction, 32), true, nil
}

func (m *MockFacilitator) Verify(_ context.Context, input VerifyInput) (VerifyResult, error) {
	transaction, ok := transactionOf(input.Payment)
	if !ok {
		return VerifyResult{Valid: false, Reason: "payment payload carries no transaction"}, nil
	}
	return VerifyResult{Valid: true, Payer: mockAccount(transaction), Nonce: mockHex(transaction, 32)}, nil
}

func (m *MockFacilitator) Settle(_ context.Context, input SettleInput) (SettleResult, error) {
	return SettleResult{
		Settled: true,
		TxHash:  mockHex(input.Nonce+":"+input.Offer.Resource, 64),
	}, nil
}

func (m *MockFacilitator) Supported(_ context.Context) (FacilitatorCapabilities, error) {
	if m.Capabilities != nil {
		return *m.Capabilities, nil
	}
	return FacilitatorCapabilities{
		Kinds: []FacilitatorKind{{
			X402Version: expectedX402Version,
			Scheme:      StellarExactScheme,
			Network:     StellarWildcardCAIP2,
			Extra:       map[string]any{"areFeesSponsored": true},
		}},
		Extensions: []string{},
		Signers:    map[string][]string{},
	}, nil
}

// mockHex returns a lowercase hex string of the requested length, derived
// only from the input, the way the TypeScript mock facilitator derives stable
// tx hashes and account ids. It is not cryptographic and is only for the mock.
func mockHex(input string, length int) string {
	var out strings.Builder
	for round := 0; out.Len() < length; round++ {
		hash := uint32(0x811c9dc5)
		for _, char := range input + ":" + fmt.Sprint(round) {
			hash ^= uint32(char)
			hash *= 0x01000193
		}
		fmt.Fprintf(&out, "%08x", hash)
	}
	return out.String()[:length]
}

// mockAccount derives a stable fake payer address from a transaction, the
// way the TypeScript mock facilitator does, so tests are deterministic.
func mockAccount(seed string) string {
	return "G" + strings.ToUpper(mockHex(seed, 55))
}
