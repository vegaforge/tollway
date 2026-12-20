package tollway

import (
	"context"
	"errors"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func testCapabilities() FacilitatorCapabilities {
	return FacilitatorCapabilities{
		Kinds: []FacilitatorKind{{
			X402Version: 2,
			Scheme:      "exact",
			Network:     StellarTestnetCAIP2,
			Extra:       map[string]any{"areFeesSponsored": true},
		}},
		Extensions: []string{},
		Signers:    map[string][]string{},
	}
}

func testPaywall() PaywallTarget {
	return PaywallTarget{
		Asset:   testAsset,
		PayTo:   testPayTo,
		Network: NetworkTestnet,
		Models:  []SettlementModel{ModelX402},
		Extra:   map[string]any{"areFeesSponsored": true},
	}
}

func TestParseFacilitatorCapabilitiesValid(t *testing.T) {
	raw := `{"kinds":[{"x402Version":2,"scheme":"exact","network":"stellar:testnet","extra":{"areFeesSponsored":true}}],"extensions":["offer-receipt"],"signers":{"stellar:testnet":["ed25519"]}}`
	capabilities, err := ParseFacilitatorCapabilities([]byte(raw))
	if err != nil {
		t.Fatalf("ParseFacilitatorCapabilities: %v", err)
	}
	if len(capabilities.Kinds) != 1 || capabilities.Kinds[0].Scheme != "exact" {
		t.Fatalf("unexpected kinds: %+v", capabilities.Kinds)
	}
	if capabilities.Kinds[0].Extra["areFeesSponsored"] != true {
		t.Fatalf("extra lost: %+v", capabilities.Kinds[0].Extra)
	}
	if len(capabilities.Extensions) != 1 || capabilities.Extensions[0] != "offer-receipt" {
		t.Fatalf("unexpected extensions: %+v", capabilities.Extensions)
	}
	if len(capabilities.Signers[StellarTestnetCAIP2]) != 1 {
		t.Fatalf("unexpected signers: %+v", capabilities.Signers)
	}
}

func TestParseFacilitatorCapabilitiesDefaultsExtensionsAndSigners(t *testing.T) {
	capabilities, err := ParseFacilitatorCapabilities([]byte(`{"kinds":[]}`))
	if err != nil {
		t.Fatalf("ParseFacilitatorCapabilities: %v", err)
	}
	if capabilities.Kinds == nil || len(capabilities.Kinds) != 0 {
		t.Fatalf("kinds = %+v, want empty non-nil slice", capabilities.Kinds)
	}
	if capabilities.Extensions == nil || len(capabilities.Extensions) != 0 {
		t.Fatalf("extensions = %+v, want empty non-nil slice", capabilities.Extensions)
	}
	if capabilities.Signers == nil || len(capabilities.Signers) != 0 {
		t.Fatalf("signers = %+v, want empty non-nil map", capabilities.Signers)
	}
}

func TestParseFacilitatorCapabilitiesRejectsInvalid(t *testing.T) {
	cases := []struct {
		name string
		raw  string
		path string
	}{
		{name: "not JSON", raw: `<html>`, path: "body"},
		{name: "not object", raw: `"nope"`, path: "body"},
		{name: "null", raw: `null`, path: "kinds"},
		{name: "missing kinds", raw: `{"extensions":[]}`, path: "kinds"},
		{name: "null kinds", raw: `{"kinds":null}`, path: "kinds"},
		{name: "kinds not array", raw: `{"kinds":{}}`, path: "body"},
		{name: "fractional version", raw: `{"kinds":[{"x402Version":2.5,"scheme":"exact","network":"stellar:testnet"}]}`, path: "body"},
		{name: "zero version", raw: `{"kinds":[{"x402Version":0,"scheme":"exact","network":"stellar:testnet"}]}`, path: "kinds[0].x402Version"},
		{name: "missing version", raw: `{"kinds":[{"scheme":"exact","network":"stellar:testnet"}]}`, path: "kinds[0].x402Version"},
		{name: "missing scheme", raw: `{"kinds":[{"x402Version":2,"network":"stellar:testnet"}]}`, path: "kinds[0].scheme"},
		{name: "empty scheme", raw: `{"kinds":[{"x402Version":2,"scheme":"","network":"stellar:testnet"}]}`, path: "kinds[0].scheme"},
		{name: "missing network", raw: `{"kinds":[{"x402Version":2,"scheme":"exact"}]}`, path: "kinds[0].network"},
		{name: "malformed later entry", raw: `{"kinds":[{"x402Version":2,"scheme":"exact","network":"stellar:testnet"},{"x402Version":2,"scheme":"exact"}]}`, path: "kinds[1].network"},
		{name: "signers wrong type", raw: `{"kinds":[],"signers":{"stellar:testnet":"ed25519"}}`, path: "body"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			_, err := ParseFacilitatorCapabilities([]byte(tc.raw))
			if code := errorCode(t, err); code != ErrFacilitatorInvalidResp {
				t.Fatalf("error code = %s, want %s", code, ErrFacilitatorInvalidResp)
			}
			if !strings.Contains(err.Error(), tc.path) {
				t.Fatalf("error %q does not name %q", err.Error(), tc.path)
			}
		})
	}
}

func TestFindMatchingKind(t *testing.T) {
	capabilities := testCapabilities()
	if kind := FindMatchingKind(capabilities, NetworkTestnet); kind == nil || kind.Network != StellarTestnetCAIP2 {
		t.Fatalf("testnet kind not found: %+v", kind)
	}
	if FindMatchingKind(capabilities, NetworkMainnet) != nil {
		t.Fatalf("mainnet must not match a testnet kind")
	}
	wildcard := testCapabilities()
	wildcard.Kinds[0].Network = StellarWildcardCAIP2
	if FindMatchingKind(wildcard, NetworkMainnet) == nil {
		t.Fatalf("wildcard must match mainnet")
	}
	wrongScheme := testCapabilities()
	wrongScheme.Kinds[0].Scheme = "upto"
	if FindMatchingKind(wrongScheme, NetworkTestnet) != nil {
		t.Fatalf("non-exact scheme must not match")
	}
	wrongVersion := testCapabilities()
	wrongVersion.Kinds[0].X402Version = 1
	if FindMatchingKind(wrongVersion, NetworkTestnet) != nil {
		t.Fatalf("x402 version 1 must not match")
	}
}

func TestValidatePaywallValid(t *testing.T) {
	result := ValidatePaywall("GET /quotes", testPaywall(), testCapabilities())
	if result.Status != "valid" || len(result.Mismatches) != 0 {
		t.Fatalf("unexpected validation: %+v", result)
	}
}

func TestValidatePaywallModelsOmittedChecksX402(t *testing.T) {
	paywall := testPaywall()
	paywall.Models = nil
	result := ValidatePaywall("GET /quotes", paywall, testCapabilities())
	if result.Status != "valid" {
		t.Fatalf("models omitted must validate x402, got %+v", result)
	}
}

func TestValidatePaywallNotApplicableToMPPOnly(t *testing.T) {
	paywall := testPaywall()
	paywall.Models = []SettlementModel{ModelMPPCharge}
	result := ValidatePaywall("GET /quotes", paywall, testCapabilities())
	if result.Status != "not-applicable" || result.Reason == "" {
		t.Fatalf("unexpected validation: %+v", result)
	}
}

func TestValidatePaywallMismatches(t *testing.T) {
	cases := []struct {
		name      string
		mutate    func(*PaywallTarget, *FacilitatorCapabilities)
		field     string
		advertise string
	}{
		{
			name:   "EVM-only facilitator",
			mutate: func(_ *PaywallTarget, c *FacilitatorCapabilities) { c.Kinds[0].Network = "eip155:8453" },
			field:  "network",
		},
		{
			name:   "x402 version 1 only",
			mutate: func(_ *PaywallTarget, c *FacilitatorCapabilities) { c.Kinds[0].X402Version = 1 },
			field:  "x402Version",
		},
		{
			name:   "wrong scheme",
			mutate: func(_ *PaywallTarget, c *FacilitatorCapabilities) { c.Kinds[0].Scheme = "upto" },
			field:  "scheme",
		},
		{
			name:   "fees flag differs",
			mutate: func(p *PaywallTarget, _ *FacilitatorCapabilities) { p.Extra = nil },
			field:  "extra.areFeesSponsored",
		},
		{
			name: "paywall sets fees flag facilitator omits",
			mutate: func(p *PaywallTarget, c *FacilitatorCapabilities) {
				c.Kinds[0].Extra = nil
				p.Extra = map[string]any{"areFeesSponsored": true}
			},
			field: "extra.areFeesSponsored",
		},
		{
			name: "CODE:ISSUER asset",
			mutate: func(p *PaywallTarget, _ *FacilitatorCapabilities) {
				p.Asset = "USDC:" + testPayTo
			},
			field: "asset",
		},
		{
			name:   "invalid payTo",
			mutate: func(p *PaywallTarget, _ *FacilitatorCapabilities) { p.PayTo = "not-an-address" },
			field:  "payTo",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			paywall := testPaywall()
			capabilities := testCapabilities()
			tc.mutate(&paywall, &capabilities)
			result := ValidatePaywall("GET /quotes", paywall, capabilities)
			if result.Status != "mismatch" {
				t.Fatalf("status = %s, want mismatch (%+v)", result.Status, result)
			}
			if len(result.Mismatches) == 0 || result.Mismatches[0].Field != tc.field {
				t.Fatalf("mismatches = %+v, want first field %s", result.Mismatches, tc.field)
			}
			if result.Mismatches[0].Route != "GET /quotes" {
				t.Fatalf("route = %q", result.Mismatches[0].Route)
			}
		})
	}
}

func TestDescribeMismatches(t *testing.T) {
	got := DescribeMismatches([]PaywallMismatch{{
		Route: "GET /quotes", Field: "network", Expected: "stellar:testnet", Advertised: "eip155:8453",
	}})
	if got != `route="GET /quotes" field=network expected=stellar:testnet advertised=eip155:8453` {
		t.Fatalf("DescribeMismatches = %q", got)
	}
}

type stubFacilitator struct {
	calls      atomic.Int32
	supported  func(context.Context) (FacilitatorCapabilities, error)
	verifyFunc func(context.Context, VerifyInput) (VerifyResult, error)
	settleFunc func(context.Context, SettleInput) (SettleResult, error)
}

func (s *stubFacilitator) IdempotencyKey(X402Payment) (string, bool, error) {
	return "", false, nil
}
func (s *stubFacilitator) Verify(ctx context.Context, input VerifyInput) (VerifyResult, error) {
	if s.verifyFunc != nil {
		return s.verifyFunc(ctx, input)
	}
	return VerifyResult{}, nil
}
func (s *stubFacilitator) Settle(ctx context.Context, input SettleInput) (SettleResult, error) {
	if s.settleFunc != nil {
		return s.settleFunc(ctx, input)
	}
	return SettleResult{}, nil
}
func (s *stubFacilitator) Supported(ctx context.Context) (FacilitatorCapabilities, error) {
	s.calls.Add(1)
	if s.supported != nil {
		return s.supported(ctx)
	}
	return testCapabilities(), nil
}

func TestFacilitatorValidatorFailMode(t *testing.T) {
	stub := &stubFacilitator{supported: func(context.Context) (FacilitatorCapabilities, error) {
		return testCapabilities(), nil
	}}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	bad := testPaywall()
	bad.PayTo = "not-an-address"
	_, err = validator.Check(context.Background(), map[string]PaywallTarget{
		"GET /quotes":   testPaywall(),
		"GET /payments": bad,
	})
	if code := errorCode(t, err); code != ErrFacilitatorUnsupported {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnsupported)
	}
	if !strings.Contains(err.Error(), "GET /payments") || !strings.Contains(err.Error(), "payTo") {
		t.Fatalf("error does not name the route and field: %v", err)
	}
}

func TestFacilitatorValidatorFailModeUnavailable(t *testing.T) {
	stub := &stubFacilitator{supported: func(context.Context) (FacilitatorCapabilities, error) {
		return FacilitatorCapabilities{}, errors.New("connection refused")
	}}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	_, err = validator.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": testPaywall()})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
}

func TestFacilitatorValidatorValid(t *testing.T) {
	stub := &stubFacilitator{}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	report, err := validator.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": testPaywall()})
	if err != nil {
		t.Fatalf("Check: %v", err)
	}
	if report.Status != "ok" || len(report.Mismatches) != 0 || report.Routes["GET /quotes"].Status != "valid" {
		t.Fatalf("unexpected report: %+v", report)
	}
}

func TestFacilitatorValidatorWarnMode(t *testing.T) {
	var reports []FacilitatorCheckReport
	stub := &stubFacilitator{}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{
		Mode:   ValidationWarn,
		OnWarn: func(report FacilitatorCheckReport) { reports = append(reports, report) },
	})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	bad := testPaywall()
	bad.PayTo = "not-an-address"
	report, err := validator.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": bad})
	if err != nil {
		t.Fatalf("warn mode must not fail: %v", err)
	}
	if report.Status != "mismatch" || len(reports) != 1 {
		t.Fatalf("unexpected report %+v and callbacks %+v", report, reports)
	}
	stub.supported = func(context.Context) (FacilitatorCapabilities, error) {
		return FacilitatorCapabilities{}, errors.New("unavailable")
	}
	validator2, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{
		Mode:   ValidationWarn,
		OnWarn: func(report FacilitatorCheckReport) { reports = append(reports, report) },
	})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	report, err = validator2.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": testPaywall()})
	if err != nil {
		t.Fatalf("warn mode must not fail when unavailable: %v", err)
	}
	if report.Status != "unavailable" || len(reports) != 2 {
		t.Fatalf("unexpected report %+v and callbacks %+v", report, reports)
	}
}

func TestFacilitatorValidatorWarnModeValidDoesNotCallOnWarn(t *testing.T) {
	called := false
	stub := &stubFacilitator{}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{
		Mode:   ValidationWarn,
		OnWarn: func(FacilitatorCheckReport) { called = true },
	})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	if _, err := validator.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": testPaywall()}); err != nil {
		t.Fatalf("Check: %v", err)
	}
	if called {
		t.Fatalf("OnWarn must not run when every route is valid")
	}
}

func TestFacilitatorValidatorOffModeSkipsFacilitator(t *testing.T) {
	stub := &stubFacilitator{}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{Mode: ValidationOff})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	report, err := validator.Check(context.Background(), map[string]PaywallTarget{"GET /quotes": {}})
	if err != nil {
		t.Fatalf("Check: %v", err)
	}
	if report.Status != "skipped" || stub.calls.Load() != 0 {
		t.Fatalf("unexpected report %+v or calls %d", report, stub.calls.Load())
	}
}

func TestFacilitatorValidatorCachesForTTLAndRefreshes(t *testing.T) {
	now := time.Date(2026, 12, 20, 12, 0, 0, 0, time.UTC)
	stub := &stubFacilitator{}
	validator, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{
		TTL:   time.Minute,
		Clock: func() time.Time { return now },
	})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	ctx := context.Background()
	if _, err := validator.GetCapabilities(ctx); err != nil {
		t.Fatalf("GetCapabilities: %v", err)
	}
	if _, err := validator.GetCapabilities(ctx); err != nil {
		t.Fatalf("GetCapabilities: %v", err)
	}
	if stub.calls.Load() != 1 {
		t.Fatalf("within TTL: calls = %d, want 1", stub.calls.Load())
	}
	now = now.Add(time.Minute)
	if _, err := validator.GetCapabilities(ctx); err != nil {
		t.Fatalf("GetCapabilities: %v", err)
	}
	if stub.calls.Load() != 2 {
		t.Fatalf("after TTL: calls = %d, want 2", stub.calls.Load())
	}
	validator.Refresh()
	// A refresh drops the cache, so the next call fetches again even within TTL.
	stub.supported = func(context.Context) (FacilitatorCapabilities, error) {
		capabilities := testCapabilities()
		capabilities.Kinds = nil
		return capabilities, nil
	}
	if _, err := validator.GetCapabilities(ctx); err != nil {
		t.Fatalf("GetCapabilities: %v", err)
	}
	if stub.calls.Load() != 3 {
		t.Fatalf("after Refresh: calls = %d, want 3", stub.calls.Load())
	}
}

func TestFacilitatorValidatorInvalidOptions(t *testing.T) {
	if _, err := NewFacilitatorValidator(nil, FacilitatorValidatorOptions{}); errorCode(t, err) != ErrFacilitatorUnavailable {
		t.Fatalf("nil facilitator must fail")
	}
	stub := &stubFacilitator{}
	if _, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{Mode: "bogus"}); errorCode(t, err) != ErrFacilitatorUnavailable {
		t.Fatalf("unknown mode must fail")
	}
	if _, err := NewFacilitatorValidator(stub, FacilitatorValidatorOptions{TTL: -time.Second}); errorCode(t, err) != ErrFacilitatorUnavailable {
		t.Fatalf("negative ttl must fail")
	}
}
