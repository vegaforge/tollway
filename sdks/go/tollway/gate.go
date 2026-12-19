package tollway

import (
	"errors"
	"net/http"
	"time"
)

// Gate is the framework-agnostic paywall. Challenge → verify → settle →
// cache → issue receipt. See docs/NOTES_470_476.md for the design brief.
type Gate struct {
	Verifier   Verifier
	Prices     *Table
	ReceiptTTL time.Duration
	Issuer     ReceiptIssuer
	Cache      ReceiptCache
}

// Verifier validates a receipt presented on an incoming request.
type Verifier interface {
	Verify(r *http.Request) (*Receipt, error)
}

// ReceiptIssuer mints a receipt after a successful settlement.
type ReceiptIssuer interface {
	Issue(req *http.Request, price Price) (*Receipt, error)
}

// ReceiptCache gives Gate a quick path to recognise a replayed receipt.
type ReceiptCache interface {
	Seen(id string) bool
	Record(id string, ttl time.Duration)
}

// Response is the outcome of Gate.Handle. Exactly one of Receipt or
// Challenge is set; Receipt means "let the request through."
type Response struct {
	Receipt   *Receipt
	Challenge *Challenge
}

// Handle runs the pipeline. Callers are a framework middleware that
// translates this into the framework's own types (see middleware/*).
func (g *Gate) Handle(r *http.Request) (*Response, error) {
	if g.Verifier == nil || g.Prices == nil || g.Issuer == nil {
		return nil, errors.New("tollway: gate not fully configured")
	}
	price, ok := g.Prices.Lookup(r.Method, r.URL.Path)
	if !ok {
		return &Response{Receipt: nil, Challenge: nil}, nil
	}
	if rcpt, err := g.Verifier.Verify(r); err == nil && rcpt != nil {
		if g.Cache != nil && g.Cache.Seen(rcpt.ID) {
			return nil, ErrReceiptReplayed
		}
		if g.Cache != nil {
			g.Cache.Record(rcpt.ID, g.ReceiptTTL)
		}
		return &Response{Receipt: rcpt}, nil
	}
	return &Response{Challenge: NewChallenge(price)}, nil
}

// Errors returned by the gate pipeline.
var (
	ErrReceiptMissing  = errors.New("tollway: receipt missing")
	ErrReceiptInvalid  = errors.New("tollway: receipt invalid")
	ErrReceiptExpired  = errors.New("tollway: receipt expired")
	ErrReceiptReplayed = errors.New("tollway: receipt replayed")
)
