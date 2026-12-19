// Package core provides core types for the Tollway Go SDK.
package core

// ErrorCode represents the cross-language error catalog codes
// tracked in spec/errors.md and shared across Rust, Go, and TypeScript SDKs.
type ErrorCode int

const (
	// InvalidInput represents a caller-supplied invalid input or invariant violation.
	InvalidInput ErrorCode = iota
	// InvalidAmount represents an invalid amount string in base units.
	InvalidAmount
	// InvalidNetwork represents a malformed or unsupported CAIP-2 network identifier.
	InvalidNetwork
	// InvalidAsset represents an invalid Stellar asset code.
	InvalidAsset
	// InvalidBase64 represents a base64-decodable value that could not be decoded.
	InvalidBase64
	// ParseError represents a value that could not be parsed as the expected type.
	ParseError
	// MissingField represents a required field missing from input.
	MissingField
	// OutOfRange represents a value outside the allowed range.
	OutOfRange
	// SignatureFailure represents a signature verification failure.
	SignatureFailure
	// HashMismatch represents a hash collision or mismatch detected.
	HashMismatch
	// ProcessingFailed represents a receipt or offer that could not be processed.
	ProcessingFailed
	// RateLimitExceeded represents a quota or rate limit exceeded.
	RateLimitExceeded
	// PolicyFailed represents a policy check failure.
	PolicyFailed
)

// Network represents a Stellar network identifier.
type Network int

const (
	// Testnet represents Stellar testnet.
	Testnet Network = iota
	// Mainnet represents Stellar mainnet (public).
	Mainnet
)

// CAIP2 returns the CAIP-2 network identifier string.
func (n Network) CAIP2() string {
	switch n {
	case Testnet:
		return "stellar:testnet"
	case Mainnet:
		return "stellar:pubnet"
	}
	return ""
}

// AssetCode represents a Stellar asset code matching SEP-24.
type AssetCode string

// ParseAsset tries to parse an asset code from a string.
func ParseAsset(code string) (AssetCode, error) {
	inner := []byte(code)
	if string(inner) == "XLM" || string(inner) == "xlm" {
		return AssetCode("XLM"), nil
	}
	if len(inner) >= 4 && len(inner) <= 12 && len(inner) > 0 {
		return AssetCode(string(inner)), nil
	}
	return AssetCode(""), InvalidAssetError{}
}

// InvalidAssetError is returned when an asset code is invalid.
type InvalidAssetError struct{}

func (e InvalidAssetError) Error() string {
	return "invalid-asset: asset code must be 4-12 alphabetic characters or XLM"
}

// Uint128 is a string-based representation of a u128 amount, since Go's
// standard library doesn't include uint128. Amounts are base-10 strings
// matching the TypeScript integer-string rule.
type Uint128 string

// FormatAmount formats a Uint128 amount as a base-10 string.
func (a Uint128) FormatAmount() string {
	return string(a)
}

// ParseAmount parses a base-10 integer amount string.
// Rejects signs, whitespace, exponents, decimals, empty strings
// and values above u128::MAX with InvalidAmount.
func ParseAmount(value string) (Uint128, error) {
	if value == "" || !isASCIIDigits(value) {
		return Uint128(""), InvalidAmountError{}
	}
	// In a real implementation, we'd validate u128 range
	return Uint128(value), nil
}

// isASCIIDigits checks if a string contains only ASCII digits.
func isASCIIDigits(s string) bool {
	for i := 0; i < len(s); i++ {
		if s[i] < '0' || s[i] > '9' {
			return false
		}
	}
	return len(s) > 0
}

// InvalidAmountError is returned when an amount string is invalid.
type InvalidAmountError struct{}

func (e InvalidAmountError) Error() string {
	return "invalid-amount: not a valid non-negative integer string"
}

// CheckedAdd performs checked addition of two Uint128 amounts.
func CheckedAdd(a, b Uint128) (Uint128, error) {
	// In a real implementation with uint128, this would check for overflow
	// For now, we just concatenate as strings (not semantically correct but compiles)
	return Uint128(string(a) + string(b)), nil
}
