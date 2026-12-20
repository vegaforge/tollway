package tollway

import (
	"context"
	"errors"
	"net"
	"sync"
	"testing"
	"time"
)

func preSendError() error {
	return &net.OpError{Op: "dial", Net: "tcp", Err: errors.New("connection refused")}
}

func postSendError() error {
	return errors.New("connection reset by peer")
}

func TestNewFailoverFacilitatorValidation(t *testing.T) {
	if _, err := NewFailoverFacilitator(FailoverFacilitatorOptions{}); err == nil {
		t.Fatalf("empty facilitator list must fail")
	}
	stub := &stubFacilitator{}
	if _, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: nil}},
	}); err == nil {
		t.Fatalf("nil client must fail")
	}
	if _, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: stub}, {ID: "a", Client: stub}},
	}); err == nil {
		t.Fatalf("duplicate ids must fail")
	}
}

func TestFailoverVerifyUsesFirstSuccessAndEmitsFailover(t *testing.T) {
	var events []FailoverEvent
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{}, preSendError()
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		OnEvent:      func(event FailoverEvent) { events = append(events, event) },
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	result, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if !result.Valid || result.Payer != "GPAYER" {
		t.Fatalf("unexpected result: %+v", result)
	}
	if len(events) != 1 || events[0].Type != "failover" || events[0].From != "a" || events[0].To != "b" {
		t.Fatalf("unexpected events: %+v", events)
	}
}

func TestFailoverVerifyReturnsRejectionWithoutTryingAnother(t *testing.T) {
	callsB := 0
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: false, Reason: "insufficient_funds"}, nil
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		callsB++
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	result, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if result.Valid || result.Reason != "insufficient_funds" || callsB != 0 {
		t.Fatalf("unexpected result %+v or calls to b %d", result, callsB)
	}
}

func TestFailoverVerifyUnavailableWhenAllFail(t *testing.T) {
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{}, preSendError()
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{}, preSendError()
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	_, err = client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()})
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
}

func TestFailoverFiltersByCapabilities(t *testing.T) {
	valid, err := NewFacilitatorValidator(&stubFacilitator{}, FacilitatorValidatorOptions{})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	// This validator's capabilities only cover testnet.
	mainnetOffer := testOffer()
	mainnetOffer.Network = NetworkMainnet
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		t.Errorf("incompatible member must not be called")
		return VerifyResult{}, nil
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{
			{ID: "a", Client: first, Validator: valid},
			{ID: "b", Client: second},
		},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	result, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: mainnetOffer})
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if !result.Valid {
		t.Fatalf("unexpected result: %+v", result)
	}
}

func TestFailoverExcludesMemberWhoseCapabilitiesAreUnavailable(t *testing.T) {
	var events []FailoverEvent
	validator, err := NewFacilitatorValidator(&stubFacilitator{
		supported: func(context.Context) (FacilitatorCapabilities, error) {
			return FacilitatorCapabilities{}, errors.New("supported unavailable")
		},
	}, FacilitatorValidatorOptions{})
	if err != nil {
		t.Fatalf("NewFacilitatorValidator: %v", err)
	}
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		t.Errorf("member with unknown capabilities must not be called")
		return VerifyResult{}, nil
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{
			{ID: "a", Client: first, Validator: validator},
			{ID: "b", Client: second},
		},
		OnEvent: func(event FailoverEvent) { events = append(events, event) },
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	if _, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()}); err != nil {
		t.Fatalf("Verify: %v", err)
	}
	found := false
	for _, event := range events {
		if event.Type == "capabilities-unavailable" && event.Facilitator == "a" {
			found = true
		}
	}
	if !found {
		t.Fatalf("expected capabilities-unavailable event, got %+v", events)
	}
}

func TestFailoverSettleFailsOverOnPreSendFailure(t *testing.T) {
	var callsA, callsB int
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsA++
		return SettleResult{}, preSendError()
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsB++
		return SettleResult{Settled: true, TxHash: "TX-B"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Payer: "GPAYER", Nonce: "nonce-1"}
	result, err := client.Settle(context.Background(), input)
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if !result.Settled || result.TxHash != "TX-B" {
		t.Fatalf("unexpected result: %+v", result)
	}
	if callsA != 1 || callsB != 1 {
		t.Fatalf("calls a=%d b=%d, want 1 each", callsA, callsB)
	}
	pinned, ok := client.pins.Get(pinKey(input.Payment, input.Nonce))
	if !ok || pinned != "b" {
		t.Fatalf("pin = %q (%v), want b", pinned, ok)
	}
}

func TestFailoverSettlePreSendExhaustionReturnsUnavailable(t *testing.T) {
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{}, preSendError()
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{}, preSendError()
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-2"}
	_, err = client.Settle(context.Background(), input)
	if code := errorCode(t, err); code != ErrFacilitatorUnavailable {
		t.Fatalf("error code = %s, want %s", code, ErrFacilitatorUnavailable)
	}
	if _, ok := client.pins.Get(pinKey(input.Payment, input.Nonce)); ok {
		t.Fatalf("pin must be released after every pre-send failure")
	}
}

func TestFailoverSettleOutcomeUnknownKeepsPinAndDoesNotFailover(t *testing.T) {
	var events []FailoverEvent
	callsB := 0
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{}, postSendError()
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsB++
		return SettleResult{Settled: true, TxHash: "TX-B"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		OnEvent:      func(event FailoverEvent) { events = append(events, event) },
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-3"}
	_, err = client.Settle(context.Background(), input)
	if code := errorCode(t, err); code != ErrOutcomeUnknown {
		t.Fatalf("error code = %s, want %s", code, ErrOutcomeUnknown)
	}
	if callsB != 0 {
		t.Fatalf("second facilitator was called %d times, want 0", callsB)
	}
	pinned, ok := client.pins.Get(pinKey(input.Payment, input.Nonce))
	if !ok || pinned != "a" {
		t.Fatalf("pin = %q (%v), want a", pinned, ok)
	}
	if len(events) != 1 || events[0].Type != "outcome-unknown" || events[0].Facilitator != "a" {
		t.Fatalf("unexpected events: %+v", events)
	}
}

func TestFailoverSettleTreatsMalformedResponseAsOutcomeUnknown(t *testing.T) {
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{}, NewError(ErrFacilitatorInvalidResp, "bad body")
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	_, err = client.Settle(context.Background(), SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-4"})
	if code := errorCode(t, err); code != ErrOutcomeUnknown {
		t.Fatalf("error code = %s, want %s", code, ErrOutcomeUnknown)
	}
}

func TestFailoverSettlePinsFirstReceiverAndReusesPin(t *testing.T) {
	var callsA, callsB int
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsA++
		return SettleResult{Settled: true, TxHash: "TX-A"}, nil
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsB++
		return SettleResult{Settled: true, TxHash: "TX-B"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-5"}
	for i := 0; i < 2; i++ {
		result, err := client.Settle(context.Background(), input)
		if err != nil {
			t.Fatalf("Settle %d: %v", i, err)
		}
		if result.TxHash != "TX-A" {
			t.Fatalf("Settle %d went to the wrong facilitator: %+v", i, result)
		}
	}
	if callsA != 2 || callsB != 0 {
		t.Fatalf("calls a=%d b=%d, want 2 and 0", callsA, callsB)
	}
}

func TestFailoverSettleStructuredRejectionKeepsPin(t *testing.T) {
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{Settled: false, Reason: "settlement_failed"}, nil
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		t.Errorf("rejection must not fail over")
		return SettleResult{}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-6"}
	result, err := client.Settle(context.Background(), input)
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if result.Settled || result.Reason != "settlement_failed" {
		t.Fatalf("unexpected result: %+v", result)
	}
	if pinned, ok := client.pins.Get(pinKey(input.Payment, input.Nonce)); !ok || pinned != "a" {
		t.Fatalf("pin = %q (%v), want a", pinned, ok)
	}
}

func TestFailoverSettleHonoursExistingPinEvenWhenUnhealthy(t *testing.T) {
	now := time.Date(2026, 12, 20, 12, 0, 0, 0, time.UTC)
	var callsB int
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{Settled: true, TxHash: "TX-A"}, nil
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsB++
		return SettleResult{Settled: true, TxHash: "TX-B"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		Clock:        func() time.Time { return now },
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-7"}
	if _, err := client.Settle(context.Background(), input); err != nil {
		t.Fatalf("Settle: %v", err)
	}
	// Trip a into cool-down.
	client.mu.Lock()
	client.onFailure("a")
	client.onFailure("a")
	client.onFailure("a")
	client.mu.Unlock()
	if client.isUsable("a") {
		t.Fatalf("a must be unhealthy after the failure threshold")
	}
	result, err := client.Settle(context.Background(), input)
	if err != nil {
		t.Fatalf("Settle on existing pin: %v", err)
	}
	if result.TxHash != "TX-A" || callsB != 0 {
		t.Fatalf("existing pin was not honoured: %+v, callsB=%d", result, callsB)
	}
}

func TestFailoverSettleHandsOffToPinWinner(t *testing.T) {
	store := NewMemoryPinStore(nil)
	input := SettleInput{Payment: testPayment(), Offer: testOffer(), Nonce: "nonce-8"}
	key := pinKey(input.Payment, input.Nonce)
	if winner := store.SetIfAbsent(key, "b", time.Minute); winner != "b" {
		t.Fatalf("SetIfAbsent = %q, want b", winner)
	}
	var callsA int
	first := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		callsA++
		return SettleResult{Settled: true, TxHash: "TX-A"}, nil
	}}
	second := &stubFacilitator{settleFunc: func(context.Context, SettleInput) (SettleResult, error) {
		return SettleResult{Settled: true, TxHash: "TX-B"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		Pins:         store,
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	result, err := client.Settle(context.Background(), input)
	if err != nil {
		t.Fatalf("Settle: %v", err)
	}
	if result.TxHash != "TX-B" || callsA != 0 {
		t.Fatalf("did not hand off to pin winner: %+v, callsA=%d", result, callsA)
	}
}

func TestMemoryPinStoreOwnershipAndExpiry(t *testing.T) {
	now := time.Date(2026, 12, 20, 12, 0, 0, 0, time.UTC)
	store := NewMemoryPinStore(func() time.Time { return now })
	if _, ok := store.Get("key"); ok {
		t.Fatalf("empty store returned a pin")
	}
	if winner := store.SetIfAbsent("key", "a", time.Minute); winner != "a" {
		t.Fatalf("first SetIfAbsent = %q, want a", winner)
	}
	if winner := store.SetIfAbsent("key", "b", time.Minute); winner != "a" {
		t.Fatalf("second SetIfAbsent = %q, want existing pin a", winner)
	}
	if store.Release("key", "b") {
		t.Fatalf("b must not release a's pin")
	}
	if pinned, ok := store.Get("key"); !ok || pinned != "a" {
		t.Fatalf("pin = %q (%v), want a", pinned, ok)
	}
	if !store.Release("key", "a") {
		t.Fatalf("owner must be able to release its pin")
	}
	if _, ok := store.Get("key"); ok {
		t.Fatalf("released pin still exists")
	}
	store.SetIfAbsent("key", "a", time.Minute)
	now = now.Add(time.Minute)
	if _, ok := store.Get("key"); ok {
		t.Fatalf("expired pin still exists")
	}
}

func TestFailoverHealthThresholdCooldownAndProbe(t *testing.T) {
	now := time.Date(2026, 12, 20, 12, 0, 0, 0, time.UTC)
	var events []FailoverEvent
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{}, postSendError()
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators:     []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		FailureThreshold: 3,
		CoolDown:         30 * time.Second,
		Clock:            func() time.Time { return now },
		OnEvent:          func(event FailoverEvent) { events = append(events, event) },
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	for i := 0; i < 3; i++ {
		if _, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()}); err != nil {
			t.Fatalf("Verify %d: %v", i, err)
		}
	}
	if client.isUsable("a") {
		t.Fatalf("a must be unhealthy after 3 consecutive failures")
	}
	now = now.Add(30 * time.Second)
	if !client.isUsable("a") {
		t.Fatalf("a must be usable after the cool-down")
	}
	found := false
	for _, event := range events {
		if event.Type == "health-changed" && event.Facilitator == "a" && !event.Healthy {
			found = true
		}
	}
	if !found {
		t.Fatalf("expected an unhealthy health-changed event, got %+v", events)
	}
}

func TestFailoverSuccessClearsConsecutiveFailures(t *testing.T) {
	fail := true
	var mu sync.Mutex
	first := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		mu.Lock()
		defer mu.Unlock()
		if fail {
			return VerifyResult{}, postSendError()
		}
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	second := &stubFacilitator{verifyFunc: func(context.Context, VerifyInput) (VerifyResult, error) {
		return VerifyResult{Valid: true, Payer: "GPAYER"}, nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators:     []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
		FailureThreshold: 3,
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	for i := 0; i < 2; i++ {
		if _, err := client.Verify(context.Background(), VerifyInput{Payment: testPayment(), Offer: testOffer()}); err != nil {
			t.Fatalf("Verify %d: %v", i, err)
		}
	}
	mu.Lock()
	fail = false
	mu.Unlock()
	client.mu.Lock()
	client.onSuccess("a")
	client.mu.Unlock()
	if client.health["a"].consecutiveFailures != 0 || !client.health["a"].healthy {
		t.Fatalf("success did not reset health: %+v", client.health["a"])
	}
}

func TestFailoverSupported(t *testing.T) {
	first := &stubFacilitator{supported: func(context.Context) (FacilitatorCapabilities, error) {
		return FacilitatorCapabilities{}, postSendError()
	}}
	second := &stubFacilitator{supported: func(context.Context) (FacilitatorCapabilities, error) {
		return testCapabilities(), nil
	}}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	capabilities, err := client.Supported(context.Background())
	if err != nil {
		t.Fatalf("Supported: %v", err)
	}
	if FindMatchingKind(capabilities, NetworkTestnet) == nil {
		t.Fatalf("unexpected capabilities: %+v", capabilities)
	}
}

func TestFailoverIdempotencyKeyUsesFirstAvailable(t *testing.T) {
	first := &stubFacilitator{}
	second := &stubFacilitator{}
	client, err := NewFailoverFacilitator(FailoverFacilitatorOptions{
		Facilitators: []FailoverMember{{ID: "a", Client: first}, {ID: "b", Client: second}},
	})
	if err != nil {
		t.Fatalf("NewFailoverFacilitator: %v", err)
	}
	key, ok, err := client.IdempotencyKey(testPayment())
	if err != nil || ok || key != "" {
		t.Fatalf("IdempotencyKey = %q, %v, %v", key, ok, err)
	}
}
