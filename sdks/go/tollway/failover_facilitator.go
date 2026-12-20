package tollway

import (
	"context"
	"fmt"
	"sync"
	"time"
)

// Multi-facilitator client with health checks and safe failover.
//
// A gate that talks to a single facilitator inherits its uptime: a transport
// failure on `/verify` or `/settle` turns into a 5xx the payer sees. Fanning
// out across several facilitators is naive-dangerous for settlement because
// each facilitator picks its own transaction hash per `/settle`, so two
// facilitators that both receive the same signed payment are not idempotent
// at the network layer. Soroban's nonce prevents double on-chain settlement,
// but the second facilitator reports an opaque rejection and the payer who
// was in fact charged sees a failure.
//
// This client therefore:
//   - routes `/verify` and `/supported` freely across healthy facilitators;
//   - pins `/settle` to the first facilitator that received it, so a retry for
//     the same payment always goes to the same facilitator;
//   - classifies transport failures into pre-send (safe to retry elsewhere,
//     the pin is released) and post-send (indeterminate, surfaced as
//     `outcome-unknown`, pin stays, never retried on another facilitator);
//   - tracks per-facilitator health with consecutive-failure counters and
//     cool-downs, with half-open probes;
//   - filters facilitators by the capabilities they advertise before they are
//     eligible for a given offer.
//
// Not solved here: resolving an `outcome-unknown` payment. Until an on-chain
// nonce check is built, an `outcome-unknown` payment needs an operator or a
// later on-chain check to confirm.

// SettlementPinStore ties a payment nonce to the facilitator that first
// received its `/settle`. The in-memory implementation is enough for a
// single-process gate; a shared backend plugs in by implementing this
// interface.
type SettlementPinStore interface {
	Get(key string) (string, bool)
	// SetIfAbsent writes the pin only if none exists for this key and returns
	// the facilitator id now pinned to it, which equals facilitatorID when the
	// caller won and otherwise the existing pin.
	SetIfAbsent(key, facilitatorID string, ttl time.Duration) string
	// Release removes a pin only if it still belongs to facilitatorID, so the
	// caller cannot delete someone else's pin. Pre-send failover is the only
	// reason to call this.
	Release(key, facilitatorID string) bool
}

const (
	defaultPinTTL           = 10 * time.Minute
	defaultFailureThreshold = 3
	defaultCoolDown         = 30 * time.Second
)

// memoryPinStore is an in-process SettlementPinStore. SetIfAbsent is
// compare-and-set under the stored expiry, so a second concurrent caller
// reads the existing pin instead of overwriting it.
type memoryPinStore struct {
	mu   sync.Mutex
	now  func() time.Time
	pins map[string]pinEntry
}

type pinEntry struct {
	facilitatorID string
	expiresAt     time.Time
}

// NewMemoryPinStore returns an in-memory pin store. The clock defaults to
// time.Now; tests inject their own.
func NewMemoryPinStore(now func() time.Time) SettlementPinStore {
	if now == nil {
		now = time.Now
	}
	return &memoryPinStore{now: now, pins: map[string]pinEntry{}}
}

func (s *memoryPinStore) current(key string) (string, bool) {
	pin, ok := s.pins[key]
	if !ok {
		return "", false
	}
	if !pin.expiresAt.After(s.now()) {
		delete(s.pins, key)
		return "", false
	}
	return pin.facilitatorID, true
}

func (s *memoryPinStore) Get(key string) (string, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.current(key)
}

func (s *memoryPinStore) SetIfAbsent(key, facilitatorID string, ttl time.Duration) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if existing, ok := s.current(key); ok {
		return existing
	}
	s.pins[key] = pinEntry{facilitatorID: facilitatorID, expiresAt: s.now().Add(ttl)}
	return facilitatorID
}

func (s *memoryPinStore) Release(key, facilitatorID string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	existing, ok := s.current(key)
	if !ok || existing != facilitatorID {
		return false
	}
	delete(s.pins, key)
	return true
}

// FailoverMember is one backing facilitator inside the failover. Each carries
// a stable id (written to pins and events) and the client Tollway talks to.
// With a validator, the member is only eligible for an offer whose network
// its cached `/supported` covers.
type FailoverMember struct {
	ID        string
	Client    FacilitatorClient
	Validator *FacilitatorValidator
}

// FailoverEvent is an observability hook, emitted for every failover and
// every indeterminate outcome.
type FailoverEvent struct {
	Type        string // "failover", "outcome-unknown", "health-changed", "capabilities-unavailable"
	Operation   string // "verify", "settle", "supported"
	Facilitator string
	From        string
	To          string
	Healthy     bool
	Reason      string
}

// FailoverFacilitatorOptions configure NewFailoverFacilitator.
type FailoverFacilitatorOptions struct {
	// Facilitators, in preferred order. At least one, unique ids.
	Facilitators []FailoverMember
	// Pins defaults to an in-memory store sized for a single process. A
	// multi-process gate passes a shared-backend implementation.
	Pins SettlementPinStore
	// PinTTL is how long a pin lives. Longer than the longest reasonable
	// settle retry window. Defaults to defaultPinTTL.
	PinTTL time.Duration
	// FailureThreshold is the consecutive failures that flip a facilitator
	// unhealthy. Defaults to 3.
	FailureThreshold int
	// CoolDown is how long an unhealthy facilitator stays out of rotation.
	// Defaults to 30 seconds.
	CoolDown time.Duration
	// Clock for health and pins. Defaults to time.Now.
	Clock func() time.Time
	// OnEvent receives every failover and every indeterminate outcome.
	OnEvent func(event FailoverEvent)
}

// FailoverFacilitator is a multi-facilitator FacilitatorClient.
// NewHTTPFacilitator can be swapped for this value without touching the gate.
type FailoverFacilitator struct {
	options FailoverFacilitatorOptions
	pins    SettlementPinStore
	clock   func() time.Time
	emit    func(FailoverEvent)

	mu     sync.Mutex
	health map[string]*healthState
}

type healthState struct {
	consecutiveFailures int
	cooldownUntil       time.Time
	healthy             bool
}

// errorKind groups what a facilitator call returned. Only pre-send is safe to
// retry on another facilitator.
type errorKind int

const (
	errorPreSend errorKind = iota
	errorOutcomeUnknown
)

// NewFailoverFacilitator validates the member list and returns a client that
// routes each call across the configured facilitators.
func NewFailoverFacilitator(options FailoverFacilitatorOptions) (*FailoverFacilitator, error) {
	if len(options.Facilitators) == 0 {
		return nil, NewError(ErrPaymentFailed,
			"NewFailoverFacilitator: at least one facilitator must be provided")
	}
	seen := make(map[string]struct{}, len(options.Facilitators))
	for _, member := range options.Facilitators {
		if member.Client == nil {
			return nil, NewError(ErrPaymentFailed,
				fmt.Sprintf("NewFailoverFacilitator: facilitator %q has no client", member.ID))
		}
		if _, dup := seen[member.ID]; dup {
			return nil, NewError(ErrPaymentFailed,
				fmt.Sprintf("NewFailoverFacilitator: duplicate facilitator id %s", member.ID))
		}
		seen[member.ID] = struct{}{}
	}
	clock := options.Clock
	if clock == nil {
		clock = time.Now
	}
	pins := options.Pins
	if pins == nil {
		pins = NewMemoryPinStore(clock)
	}
	if options.PinTTL == 0 {
		options.PinTTL = defaultPinTTL
	}
	if options.FailureThreshold == 0 {
		options.FailureThreshold = defaultFailureThreshold
	}
	if options.CoolDown == 0 {
		options.CoolDown = defaultCoolDown
	}
	emit := options.OnEvent
	if emit == nil {
		emit = func(FailoverEvent) {}
	}
	health := make(map[string]*healthState, len(options.Facilitators))
	for _, member := range options.Facilitators {
		health[member.ID] = &healthState{healthy: true}
	}
	options.Clock = clock
	return &FailoverFacilitator{options: options, pins: pins, clock: clock, emit: emit, health: health}, nil
}

// isUsable reports whether this facilitator is in rotation right now,
// counting cool-down expiry. A cool-down that has elapsed lets the next call
// through as a half-open probe.
func (f *FailoverFacilitator) isUsable(id string) bool {
	state, ok := f.health[id]
	if !ok {
		return false
	}
	if state.healthy {
		return true
	}
	if state.cooldownUntil.Before(f.clock()) || state.cooldownUntil.Equal(f.clock()) {
		state.healthy = true
		state.consecutiveFailures = 0
		f.emit(FailoverEvent{Type: "health-changed", Facilitator: id, Healthy: true})
		return true
	}
	return false
}

func (f *FailoverFacilitator) onSuccess(id string) {
	state, ok := f.health[id]
	if !ok {
		return
	}
	if !state.healthy {
		state.healthy = true
		f.emit(FailoverEvent{Type: "health-changed", Facilitator: id, Healthy: true})
	}
	state.consecutiveFailures = 0
}

func (f *FailoverFacilitator) onFailure(id string) {
	state, ok := f.health[id]
	if !ok {
		return
	}
	state.consecutiveFailures++
	if state.consecutiveFailures >= f.options.FailureThreshold && state.healthy {
		state.healthy = false
		state.cooldownUntil = f.clock().Add(f.options.CoolDown)
		f.emit(FailoverEvent{Type: "health-changed", Facilitator: id, Healthy: false})
	}
}

func (f *FailoverFacilitator) member(id string) *FailoverMember {
	for i := range f.options.Facilitators {
		if f.options.Facilitators[i].ID == id {
			return &f.options.Facilitators[i]
		}
	}
	return nil
}

// eligible returns the usable members, narrowed to those whose cached
// `/supported` covers the offer's network when a validator is configured.
func (f *FailoverFacilitator) eligible(ctx context.Context, offer *PaymentOffer) ([]FailoverMember, error) {
	f.mu.Lock()
	usable := make([]FailoverMember, 0, len(f.options.Facilitators))
	for _, member := range f.options.Facilitators {
		if f.isUsable(member.ID) {
			usable = append(usable, member)
		}
	}
	f.mu.Unlock()
	if offer == nil {
		return usable, nil
	}
	eligible := make([]FailoverMember, 0, len(usable))
	for _, member := range usable {
		if member.Validator == nil {
			eligible = append(eligible, member)
			continue
		}
		capabilities, err := member.Validator.GetCapabilities(ctx)
		if err != nil {
			// Unknown capabilities are not "supports everything": leave the
			// member out of this call and say why. Its health is judged by
			// the calls it actually answers.
			f.emit(FailoverEvent{
				Type:        "capabilities-unavailable",
				Facilitator: member.ID,
				Reason:      err.Error(),
			})
			continue
		}
		if FindMatchingKind(capabilities, offer.Network) != nil {
			eligible = append(eligible, member)
		}
	}
	return eligible, nil
}

// firstSuccess walks eligible members in order and returns the first
// success. Failover for `/verify` and `/supported` is always safe: neither
// has side effects.
func (f *FailoverFacilitator) firstSuccess(
	ctx context.Context,
	operation string,
	offer *PaymentOffer,
	call func(member FailoverMember) error,
) error {
	eligible, err := f.eligible(ctx, offer)
	if err != nil {
		return err
	}
	if len(eligible) == 0 {
		return NewError(ErrFacilitatorUnavailable,
			fmt.Sprintf("no facilitator eligible for %s: all unhealthy or incompatible", operation))
	}
	var lastErr error
	for i, member := range eligible {
		if err := call(member); err != nil {
			f.mu.Lock()
			f.onFailure(member.ID)
			f.mu.Unlock()
			lastErr = err
			if i+1 < len(eligible) {
				f.emit(FailoverEvent{
					Type: "failover", Operation: operation,
					From: member.ID, To: eligible[i+1].ID, Reason: err.Error(),
				})
			}
			continue
		}
		f.mu.Lock()
		f.onSuccess(member.ID)
		f.mu.Unlock()
		return nil
	}
	return WrapError(ErrFacilitatorUnavailable,
		fmt.Sprintf("every eligible facilitator failed %s: %s", operation, errorMessage(lastErr)), lastErr)
}

// IdempotencyKey asks each member in turn until one can derive the key.
func (f *FailoverFacilitator) IdempotencyKey(payment X402Payment) (string, bool, error) {
	for i := range f.options.Facilitators {
		key, ok, err := f.options.Facilitators[i].Client.IdempotencyKey(payment)
		if err != nil {
			return "", false, err
		}
		if ok {
			return key, true, nil
		}
	}
	return "", false, nil
}

// Verify fans out across healthy facilitators; a deliberate rejection from
// the first one that answers is returned as-is.
func (f *FailoverFacilitator) Verify(ctx context.Context, input VerifyInput) (VerifyResult, error) {
	var result VerifyResult
	var callErr error
	err := f.firstSuccess(ctx, "verify", &input.Offer, func(member FailoverMember) error {
		res, err := member.Client.Verify(ctx, input)
		if err != nil {
			return err
		}
		result = res
		callErr = nil
		return nil
	})
	if err != nil {
		return VerifyResult{}, err
	}
	return result, callErr
}

// Supported fans out across healthy facilitators.
func (f *FailoverFacilitator) Supported(ctx context.Context) (FacilitatorCapabilities, error) {
	var result FacilitatorCapabilities
	err := f.firstSuccess(ctx, "supported", nil, func(member FailoverMember) error {
		res, err := member.Client.Supported(ctx)
		if err != nil {
			return err
		}
		result = res
		return nil
	})
	if err != nil {
		return FacilitatorCapabilities{}, err
	}
	return result, nil
}

// pinKey is the same key the settlement cache uses: the model and the
// signed-payment nonce.
func pinKey(payment X402Payment, nonce string) string {
	return string(payment.Model) + ":" + nonce
}

// Settle honours an existing pin, otherwise claims one per member and only
// fails over when the request provably never left this process.
func (f *FailoverFacilitator) Settle(ctx context.Context, input SettleInput) (SettleResult, error) {
	key := pinKey(input.Payment, input.Nonce)
	if existing, ok := f.pins.Get(key); ok {
		pinned := f.member(existing)
		if pinned == nil {
			return SettleResult{}, NewError(ErrPaymentFailed,
				fmt.Sprintf("pinned facilitator %s is not configured in this failover set", existing))
		}
		// Honour the pin even when the member is unhealthy: the payer is
		// already in flight with it and no other facilitator may be asked.
		return pinned.Client.Settle(ctx, input)
	}
	eligible, err := f.eligible(ctx, &input.Offer)
	if err != nil {
		return SettleResult{}, err
	}
	if len(eligible) == 0 {
		return SettleResult{}, NewError(ErrFacilitatorUnavailable,
			"no facilitator eligible for settle: all unhealthy or incompatible")
	}
	var lastErr error
	for _, member := range eligible {
		winner := f.pins.SetIfAbsent(key, member.ID, f.options.PinTTL)
		if winner != member.ID {
			// Another process claimed the pin between our Get and our
			// SetIfAbsent. Hand the request to the winner, as if the pin was
			// there all along.
			winned := f.member(winner)
			if winned == nil {
				return SettleResult{}, NewError(ErrPaymentFailed,
					fmt.Sprintf("pin returned facilitator %s which is not configured", winner))
			}
			return winned.Client.Settle(ctx, input)
		}
		result, err := member.Client.Settle(ctx, input)
		if err == nil {
			f.mu.Lock()
			f.onSuccess(member.ID)
			f.mu.Unlock()
			return result, nil
		}
		lastErr = err
		f.mu.Lock()
		f.onFailure(member.ID)
		f.mu.Unlock()
		if IsPreSendFailure(err) {
			// The request never left our side. Release the pin so the next
			// facilitator can own it, emit a failover event, and continue.
			f.pins.Release(key, member.ID)
			f.emit(FailoverEvent{
				Type: "failover", Operation: "settle",
				From: member.ID, Reason: err.Error(),
			})
			continue
		}
		// Indeterminate: the pin stays, there is no retry elsewhere, and the
		// outcome is surfaced with a distinct code so an adapter answers with
		// a Retry-After rather than a plain settlement failure.
		f.emit(FailoverEvent{
			Type: "outcome-unknown", Facilitator: member.ID, Operation: "settle", Reason: err.Error(),
		})
		return SettleResult{}, WrapError(ErrOutcomeUnknown,
			fmt.Sprintf("settlement outcome unknown on %s: %s", member.ID, err.Error()), err)
	}
	// Every attempt failed before sending, so nothing can land. The cause
	// keeps that provable for the gate.
	return SettleResult{}, WrapError(ErrFacilitatorUnavailable,
		fmt.Sprintf("every eligible facilitator failed settle: %s", errorMessage(lastErr)), lastErr)
}
