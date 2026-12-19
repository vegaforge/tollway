package tollway

import (
	"sync"
	"time"
)

// Reservation is a held budget spend that can be committed or released.
// A reservation is issued by a ReservationStore only when the spend fits.
type Reservation struct {
	// ID uniquely identifies the hold.
	ID string `json:"id"`
	// ExpiresAt is when the hold lapses if not settled.
	ExpiresAt time.Time `json:"expiresAt"`
	// Amount is the held amount in base units.
	Amount string `json:"amount"`
	// Asset is the asset the amount is denominated in.
	Asset string `json:"asset"`
}

// ReservationState is the lifecycle state of a reservation.
type ReservationState string

const (
	ReservationHeld      ReservationState = "held"
	ReservationCommitted ReservationState = "committed"
	ReservationReleased  ReservationState = "released"
	ReservationExpired   ReservationState = "expired"
)

// ReservationStore tracks budget holds so concurrent payments cannot jointly
// exceed a limit. Implementations must be safe for concurrent use.
type ReservationStore interface {
	// Hold reserves amount when current committed+held spend stays within limit.
	// It returns a reservation on success or ErrBudgetExceeded.
	Hold(asset, amount, limit string, now time.Time, ttl time.Duration) (Reservation, error)
	// Commit makes a held reservation final. Commit is idempotent.
	Commit(id string, now time.Time) error
	// Release gives a held reservation back. Release is idempotent for a hold
	// that was never committed.
	Release(id string, now time.Time) error
	// State returns the current state for a reservation id.
	State(id string, now time.Time) (ReservationState, bool)
}

// MemoryReservationStore is an in-memory ReservationStore safe for concurrent use.
//
// Ambiguous settlement handling: callers must only Release when settlement
// provably failed. If the settlement outcome is unknown, callers must not
// release the hold; they should Commit (to keep spend counted) or leave it
// held until expiry/recovery decides. This mirrors the TS client behavior
// where an ambiguous/unknown outcome is not treated as a safe release.
type MemoryReservationStore struct {
	mu        sync.Mutex
	next      uint64
	limit     map[string]string // asset -> limit (informational; enforced per Hold call)
	records   map[string]*reservationRecord
	committed map[string]string // asset -> committed total
}

type reservationRecord struct {
	reservation Reservation
	state       ReservationState
}

// NewMemoryReservationStore creates an empty in-memory reservation store.
func NewMemoryReservationStore() *MemoryReservationStore {
	return &MemoryReservationStore{
		limit:     map[string]string{},
		records:   map[string]*reservationRecord{},
		committed: map[string]string{},
	}
}

func (s *MemoryReservationStore) Hold(asset, amount, limit string, now time.Time, ttl time.Duration) (Reservation, error) {
	if err := validateReservationAmount(amount); err != nil {
		return Reservation{}, err
	}
	if err := validateReservationAmount(limit); err != nil {
		return Reservation{}, err
	}
	if ttl <= 0 {
		ttl = 5 * time.Minute
	}
	s.mu.Lock()
	defer s.mu.Unlock()

	s.sweepLocked(now)

	held, err := s.heldTotalLocked(asset)
	if err != nil {
		return Reservation{}, err
	}
	committed := s.committed[asset]
	if committed == "" {
		committed = "0"
	}
	projected, err := addAmountStrings(held, committed)
	if err != nil {
		return Reservation{}, err
	}
	projected, err = addAmountStrings(projected, amount)
	if err != nil {
		return Reservation{}, err
	}
	cmp, err := compareAmountStrings(projected, limit)
	if err != nil {
		return Reservation{}, err
	}
	if cmp > 0 {
		return Reservation{}, &TollwayError{Code: ErrBudgetExceeded, Message: "budget exceeded: hold would exceed limit"}
	}

	s.next++
	id := "reservation-" + u64String(s.next)
	r := Reservation{
		ID:        id,
		ExpiresAt: now.Add(ttl),
		Amount:    amount,
		Asset:     asset,
	}
	s.records[id] = &reservationRecord{reservation: r, state: ReservationHeld}
	s.limit[asset] = limit
	return r, nil
}

func (s *MemoryReservationStore) Commit(id string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.sweepLocked(now)
	rec, ok := s.records[id]
	if !ok {
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation not found"}
	}
	switch rec.state {
	case ReservationCommitted:
		return nil
	case ReservationReleased:
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation was released, so it cannot be committed"}
	case ReservationHeld:
		rec.state = ReservationCommitted
		return s.addCommittedLocked(rec.reservation.Asset, rec.reservation.Amount)
	case ReservationExpired:
		// Expired means the hold lapsed locally; committing records spend again
		// so money that may have settled is not dropped from accounting.
		rec.state = ReservationCommitted
		return s.addCommittedLocked(rec.reservation.Asset, rec.reservation.Amount)
	default:
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation in unknown state"}
	}
}

func (s *MemoryReservationStore) Release(id string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.sweepLocked(now)
	rec, ok := s.records[id]
	if !ok {
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation not found"}
	}
	switch rec.state {
	case ReservationCommitted:
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation was committed, so its spend is final and cannot be released"}
	case ReservationReleased, ReservationExpired:
		return nil
	case ReservationHeld:
		rec.state = ReservationReleased
		return nil
	default:
		return &TollwayError{Code: ErrPolicyReservation, Message: "reservation in unknown state"}
	}
}

func (s *MemoryReservationStore) State(id string, now time.Time) (ReservationState, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.sweepLocked(now)
	rec, ok := s.records[id]
	if !ok {
		return "", false
	}
	return rec.state, true
}

func (s *MemoryReservationStore) sweepLocked(now time.Time) {
	for _, rec := range s.records {
		if rec.state == ReservationHeld && !rec.reservation.ExpiresAt.After(now) {
			rec.state = ReservationExpired
		}
	}
}

func (s *MemoryReservationStore) heldTotalLocked(asset string) (string, error) {
	total := "0"
	for _, rec := range s.records {
		if rec.state != ReservationHeld || rec.reservation.Asset != asset {
			continue
		}
		var err error
		total, err = addAmountStrings(total, rec.reservation.Amount)
		if err != nil {
			return "", err
		}
	}
	return total, nil
}

func (s *MemoryReservationStore) addCommittedLocked(asset, amount string) error {
	cur := s.committed[asset]
	if cur == "" {
		cur = "0"
	}
	next, err := addAmountStrings(cur, amount)
	if err != nil {
		return err
	}
	s.committed[asset] = next
	return nil
}

func validateReservationAmount(v string) error {
	_, err := ParseAmount(v)
	return err
}

func u64String(v uint64) string {
	if v == 0 {
		return "0"
	}
	var buf [20]byte
	i := len(buf)
	for v > 0 {
		i--
		buf[i] = byte('0' + v%10)
		v /= 10
	}
	return string(buf[i:])
}
