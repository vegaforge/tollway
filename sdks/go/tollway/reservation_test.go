package tollway

import (
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestReservationConcurrentHoldNoOverspend(t *testing.T) {
	store := NewMemoryReservationStore()
	now := time.Unix(100, 0)
	limit := "10"
	amount := "1"
	asset := "native"

	var okCount atomic.Int32
	var wg sync.WaitGroup
	for i := 0; i < 100; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			r, err := store.Hold(asset, amount, limit, now, time.Minute)
			if err == nil {
				if err2 := store.Commit(r.ID, now); err2 != nil {
					t.Errorf("commit: %v", err2)
					return
				}
				okCount.Add(1)
				return
			}
			te, ok := err.(*TollwayError)
			if !ok || te.Code != ErrBudgetExceeded {
				t.Errorf("expected budget-exceeded, got %v", err)
			}
		}()
	}
	wg.Wait()

	if got := okCount.Load(); got != 10 {
		t.Fatalf("commits=%d want 10", got)
	}
}

func TestReservationReleaseOnFailedSettlement(t *testing.T) {
	store := NewMemoryReservationStore()
	now := time.Unix(100, 0)
	r, err := store.Hold("native", "10", "10", now, time.Minute)
	if err != nil {
		t.Fatalf("hold: %v", err)
	}
	if err := store.Release(r.ID, now); err != nil {
		t.Fatalf("release: %v", err)
	}
	if err := store.Release(r.ID, now); err != nil {
		t.Fatalf("release idempotent: %v", err)
	}
	r2, err := store.Hold("native", "10", "10", now, time.Minute)
	if err != nil {
		t.Fatalf("hold after release: %v", err)
	}
	if r2.ID == r.ID {
		t.Fatalf("expected new reservation")
	}
}

func TestReservationCommitIdempotent(t *testing.T) {
	store := NewMemoryReservationStore()
	now := time.Unix(100, 0)
	r, err := store.Hold("native", "5", "10", now, time.Minute)
	if err != nil {
		t.Fatalf("hold: %v", err)
	}
	if err := store.Commit(r.ID, now); err != nil {
		t.Fatalf("commit: %v", err)
	}
	if err := store.Commit(r.ID, now); err != nil {
		t.Fatalf("commit idempotent: %v", err)
	}
	st, ok := store.State(r.ID, now)
	if !ok || st != ReservationCommitted {
		t.Fatalf("state=%v ok=%v", st, ok)
	}
}

func TestReservationExpiryRecovery(t *testing.T) {
	store := NewMemoryReservationStore()
	now := time.Unix(100, 0)
	r, err := store.Hold("native", "10", "10", now, time.Minute)
	if err != nil {
		t.Fatalf("hold: %v", err)
	}
	// "Crash" between hold and commit: no commit/release call.
	later := now.Add(2 * time.Minute)
	st, ok := store.State(r.ID, later)
	if !ok || st != ReservationExpired {
		t.Fatalf("state after expiry=%v ok=%v", st, ok)
	}
	// Expired hold no longer blocks budget.
	r2, err := store.Hold("native", "10", "10", later, time.Minute)
	if err != nil {
		t.Fatalf("hold after expiry: %v", err)
	}
	// Recovery path: if settlement actually happened, commit is allowed after
	// expiry to keep spend counted (ambiguous/crash recovery).
	if err := store.Commit(r2.ID, later.Add(3*time.Minute)); err != nil {
		t.Fatalf("commit after expiry recovery: %v", err)
	}
	st2, _ := store.State(r2.ID, later.Add(3*time.Minute))
	if st2 != ReservationCommitted {
		t.Fatalf("state=%v", st2)
	}
}

func TestReservationAmbiguousOutcomeNotReleased(t *testing.T) {
	// This test documents the contract: ambiguous outcomes must not be released.
	// We model ambiguity by leaving the hold unresolved (no Release). The hold
	// remains until expiry/commit recovery, preventing overspend.
	store := NewMemoryReservationStore()
	now := time.Unix(100, 0)
	_, err := store.Hold("native", "10", "10", now, time.Minute)
	if err != nil {
		t.Fatalf("hold: %v", err)
	}
	// Unknown outcome: caller does NOT release.
	_, err = store.Hold("native", "1", "10", now, time.Minute)
	if err == nil {
		t.Fatalf("expected budget exceeded while ambiguous hold is active")
	}
}

func FuzzReservationAmountValidation(f *testing.F) {
	for _, s := range []string{"0", "1", "10", "99999999999999999999"} {
		f.Add(s)
	}
	f.Fuzz(func(t *testing.T, amount string) {
		store := NewMemoryReservationStore()
		now := time.Unix(100, 0)
		r, err := store.Hold("native", amount, "99999999999999999999", now, time.Minute)
		if err != nil {
			return
		}
		_ = store.Commit(r.ID, now)
	})
}
