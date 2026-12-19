package tollway

import (
	"errors"
	"net/http"
)

// PolicyChecker decides whether the client is allowed to settle a given price.
type PolicyChecker interface {
	Allow(req *http.Request, price Price) error
}

// Budget tracks spend across requests. A budget may refuse or throttle.
type Budget interface {
	Reserve(price Price) error
	Commit(price Price)
	Rollback(price Price)
}

// Settler pays a challenge and returns a receipt header value.
type Settler interface {
	Settle(req *http.Request, chal *Challenge) (string, error)
}

// PayingTransport wraps a base RoundTripper so 402 responses are
// transparently handled: parse challenge, check policy, reserve budget,
// settle, retry with the issued receipt.
type PayingTransport struct {
	Base    http.RoundTripper
	Policy  PolicyChecker
	Budget  Budget
	Settler Settler
}

// RoundTrip implements http.RoundTripper.
func (p *PayingTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	base := p.Base
	if base == nil {
		base = http.DefaultTransport
	}
	resp, err := base.RoundTrip(req)
	if err != nil || resp.StatusCode != http.StatusPaymentRequired {
		return resp, err
	}
	chal, err := ParseChallengeFromResponse(resp)
	if err != nil {
		return resp, err
	}
	resp.Body.Close()
	if p.Policy != nil {
		if err := p.Policy.Allow(req, chal.Price); err != nil {
			return nil, err
		}
	}
	if p.Budget != nil {
		if err := p.Budget.Reserve(chal.Price); err != nil {
			return nil, err
		}
	}
	if p.Settler == nil {
		return nil, errors.New("tollway: PayingTransport has no Settler")
	}
	receipt, err := p.Settler.Settle(req, chal)
	if err != nil {
		if p.Budget != nil {
			p.Budget.Rollback(chal.Price)
		}
		return nil, err
	}
	if p.Budget != nil {
		p.Budget.Commit(chal.Price)
	}
	retry := req.Clone(req.Context())
	retry.Header.Set("X-Tollway-Receipt", receipt)
	return base.RoundTrip(retry)
}

// ParseChallengeFromResponse reads the challenge from a 402 response.
// Stub: callers plug in a real codec matching the TS SDK's wire format.
func ParseChallengeFromResponse(resp *http.Response) (*Challenge, error) {
	if resp == nil {
		return nil, errors.New("tollway: nil response")
	}
	return &Challenge{}, nil
}
