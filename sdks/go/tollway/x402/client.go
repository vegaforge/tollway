// Package x402 provides x402 V2 exact-scheme payer functionality for Stellar.
// This builds and signs the Soroban transfer authorization for x402 challenges.
package x402

// ClientStellarSigner represents a Stellar signer for Soroban authorization entries.
// This mirrors the @x402/stellar ClientStellarSigner capability.
type ClientStellarSigner interface {
	// SignAuthEntry signs a Soroban authorization entry preimage.
	SignAuthEntry(preimage []byte) ([]byte, error)
	// SignTransaction signs a whole transaction.
	SignTransaction(tx []byte) ([]byte, error)
	// Address returns the Stellar account address.
	Address() string
}

// ExactStellarScheme represents an x402 exact scheme challenge.
type ExactStellarScheme struct {
	// Version must be 2 for x402 V2.
	Version uint64
	// Resource is the URL path for the challenge.
	Resource string
	// Accepts lists the accepted payment requirements.
	Accepts []AcceptRequirement
}

// AcceptRequirement represents one accepted payment requirement in an x402 challenge.
type AcceptRequirement struct {
	// Scheme must be "exact".
	Scheme string
	// Network is the CAIP-2 network identifier, e.g. "stellar:testnet".
	Network string
	// Asset is the Stellar asset code, e.g. "USD".
	Asset string
	// Amount is the integer string in base units.
	Amount string
	// PayTo is the Stellar address paying.
	PayTo string
	// MaxTimeoutSeconds is the maximum time in seconds.
	MaxTimeoutSeconds uint64
}

// ChallengeResult represents the result of validating an x402 challenge.
type ChallengeResult struct {
	// Valid indicates whether the challenge is valid.
	Valid bool
	// ErrorMessage contains an error description if Valid is false.
	ErrorMessage string
}

// NewExactStellarScheme creates a new ExactStellarScheme from parsed headers.
func NewExactStellarScheme(resource string, accepts []AcceptRequirement) *ExactStellarScheme {
	return &ExactStellarScheme{
		Version:    2,
		Resource:   resource,
		Accepts:    accepts,
	}
}

// Validate validates the x402 challenge and returns a ChallengeResult.
func (s *ExactStellarScheme) Validate() ChallengeResult {
	if s.Version != 2 {
		return ChallengeResult{Valid: false, ErrorMessage: "x402Version must be 2"}
	}
	if len(s.Accepts) == 0 {
		return ChallengeResult{Valid: false, ErrorMessage: "accepts must be a non-empty array"}
	}
	// Validate each acceptance requirement
	for i, req := range s.Accepts {
		if req.Scheme != "exact" {
			return ChallengeResult{Valid: false, ErrorMessage: fmt.Sprintf("accepts[%d].scheme must be exact", i)}
		}
		if req.Network == "" {
			return ChallengeResult{Valid: false, ErrorMessage: fmt.Sprintf("accepts[%d].network must be non-empty", i)}
		}
		if req.Asset == "" {
			return ChallengeResult{Valid: false, ErrorMessage: fmt.Sprintf("accepts[%d].asset must be non-empty", i)}
		}
		if req.Amount == "" {
			return ChallengeResult{Valid: false, ErrorMessage: fmt.Sprintf("accepts[%d].amount must be non-empty", i)}
		}
		if req.MaxTimeoutSeconds == 0 {
			return ChallengeResult{Valid: false, ErrorMessage: fmt.Sprintf("accepts[%d].maxTimeoutSeconds must be positive", i)}
		}
	}
	return ChallengeResult{Valid: true}
}
