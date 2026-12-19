package tollway

import (
	"crypto/rand"
	"encoding/hex"
	"time"
)

// Receipt is what Gate issues after a successful settlement. It is the
// token a caller presents on follow-up requests.
type Receipt struct {
	ID        string
	Path      string
	Method    string
	Asset     string
	Amount    string
	IssuedAt  time.Time
	ExpiresAt time.Time
	Signature []byte
}

// Challenge tells the client how to pay and come back.
type Challenge struct {
	Nonce   string
	Price   Price
	Expires time.Time
}

// NewChallenge mints a fresh challenge for a given price.
func NewChallenge(p Price) *Challenge {
	return &Challenge{
		Nonce:   newNonce(),
		Price:   p,
		Expires: time.Now().Add(60 * time.Second),
	}
}

func newNonce() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}
