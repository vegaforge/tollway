// Package policy provides the policy engine with budget periods, rolling windows,
// rate limits, and quarantine support for the Tollway Go SDK.
package policy

import "time"

// Budget represents a budget with a period and limits.
type Budget struct {
	// Amount is the total budget in base units.
	Amount Uint128
	// Period is the budget period duration.
	Period time.Duration
	// Remaining is the remaining budget.
	Remaining Uint128
}

// RollingWindow represents a rolling time window for rate limiting.
type RollingWindow struct {
	// Window is the duration of the rolling window.
	Window time.Duration
	// Count is the number of operations in the window.
	Count uint64
	// ResetAt is when the window resets.
	ResetAt time.Time
}

// RateLimit represents a rate limit configuration.
type RateLimit struct {
	// MaxRequests is the maximum number of requests allowed.
	MaxRequests uint64
	// Per is the time period for the rate limit.
	Per time.Duration
	// CurrentCount is the current request count in the period.
	CurrentCount uint64
}

// Quarantine represents a quarantined state for a channel or resource.
type Quarantine struct {
	// Reason is the reason for quarantine.
	Reason string
	// QuarantinedAt is when the quarantine was initiated.
	QuarantinedAt time.Time
	// Duration is how long the quarantine lasts.
	Duration time.Duration
	// IsActive returns true if the quarantine is still active.
	IsActive() bool
}

// IsActive returns true if the quarantine is still active.
func (q Quarantine) IsActive() bool {
	return time.Now().Before(q.QuarantinedAt.Add(q.Duration))
}

// Policy represents the overall policy configuration.
type Policy struct {
	// Budget is the total budget for the policy.
	Budget Budget
	// RateLimit is the rate limit configuration.
	RateLimit RateLimit
	// Quarantine is the quarantine state.
	Quarantine Quarantine
	// Window is the rolling window for rate limiting.
	Window RollingWindow
}

// Validate checks the policy configuration and returns an error if invalid.
func (p Policy) Validate() error {
	if string(p.Budget.Amount) == "" {
		return errEmptyBudget
	}
	if p.Budget.Period <= 0 {
		return errInvalidPeriod
	}
	if p.RateLimit.MaxRequests == 0 {
		return errMaxRequestsZero
	}
	if p.RateLimit.Per <= 0 {
		return errInvalidRatePeriod
	}
	return nil
}

var (
	errEmptyBudget = "policy: budget amount must not be empty"
	errInvalidPeriod = "policy: budget period must be positive"
	errMaxRequestsZero = "policy: rate limit max requests must be positive"
	errInvalidRatePeriod = "policy: rate limit period must be positive"
)
