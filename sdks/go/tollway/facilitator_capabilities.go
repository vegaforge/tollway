package tollway

import (
	"context"
	"encoding/json"
	"fmt"
	"sort"
	"strings"
	"sync"
	"time"
)

// x402 V2 wire version the gate speaks (ADR-2026-11-17).
const expectedX402Version = 2

// StellarExactScheme is the x402 scheme @x402/stellar implements.
const StellarExactScheme = "exact"

// FacilitatorKind is one (version, scheme, network) combination a
// facilitator can settle.
type FacilitatorKind struct {
	X402Version int            `json:"x402Version"`
	Scheme      string         `json:"scheme"`
	Network     string         `json:"network"`
	Extra       map[string]any `json:"extra,omitempty"`
}

// FacilitatorCapabilities is everything an x402 facilitator advertises on
// `/supported`: the kinds it settles, the extensions it understands, and its
// signer addresses per network.
//
// There is no asset list. x402 `/supported` does not say which tokens a
// facilitator accepts, so asset acceptance is only confirmed by the first
// `/verify`.
type FacilitatorCapabilities struct {
	Kinds      []FacilitatorKind   `json:"kinds"`
	Extensions []string            `json:"extensions"`
	Signers    map[string][]string `json:"signers"`
}

// ParseFacilitatorCapabilities parses a `/supported` response read from the
// wire into Tollway's type.
//
// It returns a `*TollwayError` with code `facilitator-invalid-response`
// naming the first offending field. A malformed entry is refused rather than
// dropped, so a lossy response cannot pass as a smaller valid one.
func ParseFacilitatorCapabilities(raw []byte) (FacilitatorCapabilities, error) {
	var wire struct {
		Kinds *[]struct {
			X402Version *int           `json:"x402Version"`
			Scheme      *string        `json:"scheme"`
			Network     *string        `json:"network"`
			Extra       map[string]any `json:"extra"`
		} `json:"kinds"`
		Extensions []string            `json:"extensions"`
		Signers    map[string][]string `json:"signers"`
	}
	if err := json.Unmarshal(raw, &wire); err != nil {
		return FacilitatorCapabilities{}, WrapError(
			ErrFacilitatorInvalidResp,
			"facilitator /supported body is not JSON",
			err,
		)
	}
	if wire.Kinds == nil {
		return FacilitatorCapabilities{}, NewError(ErrFacilitatorInvalidResp,
			"facilitator /supported kinds is invalid: must be an array")
	}
	out := FacilitatorCapabilities{
		Kinds:      make([]FacilitatorKind, 0, len(*wire.Kinds)),
		Extensions: wire.Extensions,
		Signers:    wire.Signers,
	}
	if out.Extensions == nil {
		out.Extensions = []string{}
	}
	if out.Signers == nil {
		out.Signers = map[string][]string{}
	}
	for i, kind := range *wire.Kinds {
		path := fmt.Sprintf("kinds[%d]", i)
		if kind.X402Version == nil {
			return FacilitatorCapabilities{}, NewError(ErrFacilitatorInvalidResp,
				fmt.Sprintf("facilitator /supported %s.x402Version is invalid: must be a positive integer", path))
		}
		if *kind.X402Version <= 0 {
			return FacilitatorCapabilities{}, NewError(ErrFacilitatorInvalidResp,
				fmt.Sprintf("facilitator /supported %s.x402Version is invalid: must be a positive integer", path))
		}
		if kind.Scheme == nil || *kind.Scheme == "" {
			return FacilitatorCapabilities{}, NewError(ErrFacilitatorInvalidResp,
				fmt.Sprintf("facilitator /supported %s.scheme is invalid: must be a non-empty string", path))
		}
		if kind.Network == nil || *kind.Network == "" {
			return FacilitatorCapabilities{}, NewError(ErrFacilitatorInvalidResp,
				fmt.Sprintf("facilitator /supported %s.network is invalid: must be a non-empty string", path))
		}
		entry := FacilitatorKind{
			X402Version: *kind.X402Version,
			Scheme:      *kind.Scheme,
			Network:     *kind.Network,
		}
		if kind.Extra != nil {
			entry.Extra = kind.Extra
		}
		out.Kinds = append(out.Kinds, entry)
	}
	return out, nil
}

// PaywallTarget is one payment option as the capability check reads it: a
// single-option paywall fits as is, and a paywall with several options gives
// one target per option.
type PaywallTarget struct {
	Asset   string
	PayTo   string
	Network StellarNetwork
	Models  []SettlementModel
	Extra   map[string]any
}

// PaywallMismatch is one field where a paywall and the facilitator
// disagree. `Expected` is what the paywall needs and `Advertised` is what
// the facilitator offers (or, for asset and payTo, the value the paywall set).
type PaywallMismatch struct {
	Route      string
	Field      string
	Expected   string
	Advertised string
}

// PaywallValidation is the result of checking one paywall against a
// facilitator's capabilities.
type PaywallValidation struct {
	Status     string // "valid", "mismatch" or "not-applicable"
	Mismatches []PaywallMismatch
	Reason     string
}

// FindMatchingKind returns the kind a facilitator would use to settle x402 on
// a Stellar network: x402 version 2, the `exact` scheme, and the network's
// CAIP-2 id or `stellar:*`. Nil when the facilitator cannot settle that
// network. The failover client uses it to decide which facilitators are
// eligible for a payment.
func FindMatchingKind(capabilities FacilitatorCapabilities, network StellarNetwork) *FacilitatorKind {
	expectedNetwork, err := NetworkToCAIP2(network)
	if err != nil {
		return nil
	}
	for i := range capabilities.Kinds {
		kind := &capabilities.Kinds[i]
		if kind.X402Version != expectedX402Version || kind.Scheme != StellarExactScheme {
			continue
		}
		if kind.Network == expectedNetwork || kind.Network == StellarWildcardCAIP2 {
			matched := *kind
			return &matched
		}
	}
	return nil
}

// ValidatePaywall checks one paywall against a facilitator's capabilities and
// returns every mismatch:
//
//   - x402 version 2 is offered;
//   - `exact` is offered for the paywall's CAIP-2 network or `stellar:*`;
//   - the paywall's `extra.areFeesSponsored` equals the matching kind's, since
//     the @x402/stellar client refuses to pay unless they agree;
//   - `asset` is a Stellar contract address and `payTo` a valid destination.
//
// Only x402 is checked. MPP charge settles without a facilitator, so a
// paywall that does not offer x402 is `not-applicable`.
func ValidatePaywall(route string, paywall PaywallTarget, capabilities FacilitatorCapabilities) PaywallValidation {
	offersX402 := len(paywall.Models) == 0
	for _, model := range paywall.Models {
		if model == ModelX402 {
			offersX402 = true
			break
		}
	}
	if !offersX402 {
		return PaywallValidation{
			Status: "not-applicable",
			Reason: "the paywall does not offer x402, the only model a facilitator settles",
		}
	}

	var mismatches []PaywallMismatch
	add := func(field, expected, advertised string) {
		mismatches = append(mismatches, PaywallMismatch{
			Route: route, Field: field, Expected: expected, Advertised: advertised,
		})
	}

	expectedNetwork, _ := NetworkToCAIP2(paywall.Network)
	var v2 []FacilitatorKind
	var v2Exact []FacilitatorKind
	for _, kind := range capabilities.Kinds {
		if kind.X402Version == expectedX402Version {
			v2 = append(v2, kind)
			if kind.Scheme == StellarExactScheme {
				v2Exact = append(v2Exact, kind)
			}
		}
	}
	if len(v2) == 0 {
		add("x402Version", fmt.Sprint(expectedX402Version), listOrNone(kindVersions(capabilities.Kinds)))
	} else if len(v2Exact) == 0 {
		add("scheme", StellarExactScheme, listOrNone(kindSchemes(v2)))
	}

	matchingKind := FindMatchingKind(capabilities, paywall.Network)
	if len(v2Exact) > 0 && matchingKind == nil {
		add("network", fmt.Sprintf("%s or %s", expectedNetwork, StellarWildcardCAIP2),
			listOrNone(kindNetworks(v2Exact)))
	}
	if matchingKind != nil {
		wanted := paywall.Extra["areFeesSponsored"]
		offered := matchingKind.Extra["areFeesSponsored"]
		if !jsonEqual(wanted, offered) {
			add("extra.areFeesSponsored", describeFlag(wanted), describeFlag(offered))
		}
	}
	if !IsStellarAssetAddress(paywall.Asset) {
		add("asset", "a Stellar contract address (C...)", paywall.Asset)
	}
	if !IsStellarDestinationAddress(paywall.PayTo) {
		add("payTo", "a Stellar destination (G..., M... or C...)", paywall.PayTo)
	}
	if len(mismatches) > 0 {
		return PaywallValidation{Status: "mismatch", Mismatches: mismatches}
	}
	return PaywallValidation{Status: "valid"}
}

func kindVersions(kinds []FacilitatorKind) []string {
	out := make([]string, 0, len(kinds))
	for _, kind := range kinds {
		out = append(out, fmt.Sprint(kind.X402Version))
	}
	return out
}

func kindSchemes(kinds []FacilitatorKind) []string {
	out := make([]string, 0, len(kinds))
	for _, kind := range kinds {
		out = append(out, kind.Scheme)
	}
	return out
}

func kindNetworks(kinds []FacilitatorKind) []string {
	out := make([]string, 0, len(kinds))
	for _, kind := range kinds {
		out = append(out, kind.Network)
	}
	return out
}

func listOrNone(values []string) string {
	seen := make(map[string]struct{}, len(values))
	unique := make([]string, 0, len(values))
	for _, value := range values {
		if _, ok := seen[value]; ok {
			continue
		}
		seen[value] = struct{}{}
		unique = append(unique, value)
	}
	if len(unique) == 0 {
		return "none"
	}
	sort.Strings(unique)
	return strings.Join(unique, ",")
}

func describeFlag(value any) string {
	if value == nil {
		return "unset"
	}
	return fmt.Sprint(value)
}

func jsonEqual(a, b any) bool {
	if a == nil && b == nil {
		return true
	}
	if a == nil || b == nil {
		return false
	}
	left, errA := json.Marshal(a)
	right, errB := json.Marshal(b)
	if errA != nil || errB != nil {
		return false
	}
	return string(left) == string(right)
}

// FacilitatorCheckReport is the result of checking a set of routes against
// one facilitator. Status is "ok", "mismatch", "unavailable" or "skipped".
type FacilitatorCheckReport struct {
	Status     string
	Routes     map[string]PaywallValidation
	Mismatches []PaywallMismatch
	Reason     string
}

// DescribeMismatches renders one line per mismatch, for logs and error
// messages.
func DescribeMismatches(mismatches []PaywallMismatch) string {
	parts := make([]string, 0, len(mismatches))
	for _, mismatch := range mismatches {
		parts = append(parts, fmt.Sprintf("route=%q field=%s expected=%s advertised=%s",
			mismatch.Route, mismatch.Field, mismatch.Expected, mismatch.Advertised))
	}
	return strings.Join(parts, "; ")
}

// ValidationMode is what to do when the capability check finds a problem.
//
// "fail" (the default) throws before the service starts serving, because the
// alternative is that the first paying agent discovers the misconfiguration.
// "warn" passes the report to OnWarn and resolves. "off" skips the check.
type ValidationMode string

const (
	ValidationFail ValidationMode = "fail"
	ValidationWarn ValidationMode = "warn"
	ValidationOff  ValidationMode = "off"
)

// FacilitatorValidatorOptions configures NewFacilitatorValidator.
type FacilitatorValidatorOptions struct {
	// Mode defaults to ValidationFail.
	Mode ValidationMode
	// TTL is how long a `/supported` response is reused. Defaults to one
	// minute, so a facilitator deploy that drops a network shows up in the
	// next check after a minute without a restart.
	TTL time.Duration
	// OnWarn is called with the report when a route mismatches or the
	// facilitator is unavailable, in ValidationWarn mode only.
	OnWarn func(report FacilitatorCheckReport)
	// Clock for the TTL cache. Defaults to time.Now; tests inject their own.
	Clock func() time.Time
}

// FacilitatorValidator checks paywalls against one facilitator, with
// `/supported` cached for a TTL.
type FacilitatorValidator struct {
	mu          sync.Mutex
	facilitator FacilitatorClient
	mode        ValidationMode
	ttl         time.Duration
	onWarn      func(FacilitatorCheckReport)
	clock       func() time.Time
	cache       *cachedCapabilities
	inflight    chan struct{}
	generation  int
}

type cachedCapabilities struct {
	capabilities FacilitatorCapabilities
	fetchedAt    time.Time
}

// NewFacilitatorValidator builds a validator for one facilitator. Run Check
// at startup, before serving, and again whenever you want to notice a
// facilitator change.
func NewFacilitatorValidator(facilitator FacilitatorClient, options FacilitatorValidatorOptions) (*FacilitatorValidator, error) {
	if facilitator == nil {
		return nil, NewError(ErrFacilitatorUnavailable, "NewFacilitatorValidator: facilitator is required")
	}
	mode := options.Mode
	if mode == "" {
		mode = ValidationFail
	}
	if mode != ValidationFail && mode != ValidationWarn && mode != ValidationOff {
		return nil, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("NewFacilitatorValidator: unknown mode %q", mode))
	}
	ttl := options.TTL
	if ttl == 0 {
		ttl = time.Minute
	}
	if ttl <= 0 {
		return nil, NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("NewFacilitatorValidator: ttl must be positive, got %s", ttl))
	}
	clock := options.Clock
	if clock == nil {
		clock = time.Now
	}
	return &FacilitatorValidator{
		facilitator: facilitator,
		mode:        mode,
		ttl:         ttl,
		onWarn:      options.OnWarn,
		clock:       clock,
	}, nil
}

// GetCapabilities returns the cached capabilities, fetched when the cache is
// empty or stale. Concurrent callers share one request instead of each
// hitting `/supported`.
func (v *FacilitatorValidator) GetCapabilities(ctx context.Context) (FacilitatorCapabilities, error) {
	v.mu.Lock()
	if v.cache != nil && v.clock().Sub(v.cache.fetchedAt) < v.ttl {
		cached := v.cache.capabilities
		v.mu.Unlock()
		return cached, nil
	}
	if v.inflight != nil {
		wait := v.inflight
		v.mu.Unlock()
		<-wait
		return v.GetCapabilities(ctx)
	}
	started := v.generation
	wait := make(chan struct{})
	v.inflight = wait
	v.mu.Unlock()

	capabilities, err := v.facilitator.Supported(ctx)

	v.mu.Lock()
	defer v.mu.Unlock()
	if started == v.generation && err == nil {
		v.cache = &cachedCapabilities{capabilities: capabilities, fetchedAt: v.clock()}
	}
	if v.inflight == wait {
		v.inflight = nil
	}
	close(wait)
	return capabilities, err
}

// Refresh drops the cache, so the next call reads `/supported` again.
func (v *FacilitatorValidator) Refresh() {
	v.mu.Lock()
	defer v.mu.Unlock()
	v.generation++
	v.cache = nil
	v.inflight = nil
}

// Check validates every route, keyed by a label for the report such as
// "GET /quotes". It throws in fail mode, calls OnWarn in warn mode.
func (v *FacilitatorValidator) Check(ctx context.Context, routes map[string]PaywallTarget) (FacilitatorCheckReport, error) {
	if v.mode == ValidationOff {
		return FacilitatorCheckReport{Status: "skipped"}, nil
	}
	capabilities, err := v.GetCapabilities(ctx)
	if err != nil {
		// Unavailable is its own outcome: never a pass, and in fail mode the
		// service does not start, rather than treating the facilitator as
		// supporting everything.
		report := FacilitatorCheckReport{Status: "unavailable", Reason: err.Error()}
		if v.mode == ValidationFail {
			return report, WrapError(ErrFacilitatorUnavailable,
				fmt.Sprintf("facilitator capabilities are unavailable: %s", report.Reason), err)
		}
		if v.onWarn != nil {
			v.onWarn(report)
		}
		return report, nil
	}

	routeNames := make([]string, 0, len(routes))
	for name := range routes {
		routeNames = append(routeNames, name)
	}
	sort.Strings(routeNames)

	results := make(map[string]PaywallValidation, len(routes))
	var mismatches []PaywallMismatch
	for _, name := range routeNames {
		result := ValidatePaywall(name, routes[name], capabilities)
		results[name] = result
		mismatches = append(mismatches, result.Mismatches...)
	}
	report := FacilitatorCheckReport{Routes: results, Mismatches: mismatches}
	if len(mismatches) > 0 {
		report.Status = "mismatch"
	} else {
		report.Status = "ok"
	}
	if report.Status == "mismatch" {
		if v.mode == ValidationFail {
			return report, NewError(ErrFacilitatorUnsupported,
				"facilitator does not support every paywall: "+DescribeMismatches(mismatches))
		}
		if v.onWarn != nil {
			v.onWarn(report)
		}
	}
	return report, nil
}
