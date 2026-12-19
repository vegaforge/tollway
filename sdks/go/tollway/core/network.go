// Package core provides core types for the Tollway Go SDK.
package core

// CAIP2 returns the CAIP-2 network identifier string for the given Network.
func CAIP2(n Network) string {
	switch n {
	case Testnet:
		return "stellar:testnet"
	case Mainnet:
		return "stellar:pubnet"
	}
	return ""
}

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

// IsTestnet returns true if the network is Stellar testnet.
func (n Network) IsTestnet() bool {
	return n == Testnet
}

// IsMainnet returns true if the network is Stellar mainnet.
func (n Network) IsMainnet() bool {
	return n == Mainnet
}
