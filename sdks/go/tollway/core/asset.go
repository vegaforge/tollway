// Package core provides core types for the Tollway Go SDK.
package core

// AssetCode represents a Stellar asset code matching SEP-24.
// Asset codes are 4-12 character alphabetic strings (or the native Stellar
// lumen code "XLM").
type AssetCode string

// ParseAsset tries to parse an asset code from a string.
// Returns an error if the asset code is invalid.
func ParseAsset(code string) (AssetCode, error) {
	inner := []byte(code)
	// XLM is the native lumen code
	if string(inner) == "XLM" || string(inner) == "xlm" {
		return AssetCode("XLM"), nil
	}
	// Asset codes must be 4-12 alphabetic characters
	if len(inner) >= 4 && len(inner) <= 12 && isAlpha(inner) {
		return AssetCode(string(inner)), nil
	}
	return AssetCode(""), InvalidAssetError{}
}

// isAlpha checks if all bytes are alphabetic ASCII letters.
func isAlpha(b []byte) bool {
	for i := 0; i < len(b); i++ {
		if (b[i] < 'A' || b[i] > 'Z') && (b[i] < 'a' || b[i] > 'z') {
			return false
		}
	}
	return len(b) > 0
}

// FormatAsset formats an AssetCode into its string representation.
func (a AssetCode) FormatAsset() string {
	return string(a)
}

// InvalidAssetError is returned when an asset code is invalid.
type InvalidAssetError struct{}

func (e InvalidAssetError) Error() string {
	return "invalid-asset: asset code must be 4-12 alphabetic characters or XLM"
}
