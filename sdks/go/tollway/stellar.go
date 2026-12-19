package tollway

import (
	"errors"
	"fmt"
	"regexp"
	"strings"
)

const (
	StellarPubnetCAIP2   = "stellar:pubnet"
	StellarTestnetCAIP2  = "stellar:testnet"
	StellarWildcardCAIP2 = "stellar:*"

	StellarTestnetPassphrase = "Test SDF Network ; September 2015"
	StellarMainnetPassphrase = "Public Global Stellar Network ; September 2015"
)

var (
	stellarDestinationRE = regexp.MustCompile(`^(?:[GC][ABCD][A-Z2-7]{54}|M[ABCD][A-Z2-7]{67})$`)
	stellarAssetRE       = regexp.MustCompile(`^[C][ABCD][A-Z2-7]{54}$`)
	stellarCodeRE        = regexp.MustCompile(`^[A-Z0-9]{1,12}$`)
)

func IsStellarDestinationAddress(address string) bool {
	return stellarDestinationRE.MatchString(address)
}
func IsStellarAssetAddress(address string) bool { return stellarAssetRE.MatchString(address) }

func NetworkToCAIP2(network StellarNetwork) (string, error) {
	switch network {
	case NetworkTestnet:
		return StellarTestnetCAIP2, nil
	case NetworkMainnet:
		return StellarPubnetCAIP2, nil
	default:
		return "", NewError(ErrOfferNetworkMismatch, fmt.Sprintf("unknown Stellar network: %s", network))
	}
}

func CAIP2ToNetwork(caip2 string) (StellarNetwork, error) {
	switch caip2 {
	case StellarTestnetCAIP2:
		return NetworkTestnet, nil
	case StellarPubnetCAIP2:
		return NetworkMainnet, nil
	default:
		return "", NewError(ErrOfferNetworkMismatch, fmt.Sprintf("unknown Stellar CAIP-2 network: %s", caip2))
	}
}

func NetworkPassphrase(network StellarNetwork) (string, error) {
	switch network {
	case NetworkTestnet:
		return StellarTestnetPassphrase, nil
	case NetworkMainnet:
		return StellarMainnetPassphrase, nil
	default:
		return "", NewError(ErrOfferNetworkMismatch, fmt.Sprintf("unknown Stellar network: %s", network))
	}
}

// ParseAsset validates a Stellar asset identifier.
// Accepts "native", a Soroban asset contract address (C...), or "CODE:ISSUER".
func ParseAsset(asset string) (string, error) {
	if asset == "native" {
		return asset, nil
	}
	parts := strings.SplitN(asset, ":", 2)
	if len(parts) != 2 {
		if IsStellarAssetAddress(asset) {
			return asset, nil
		}
		return "", NewError(ErrInvalidReceipt, "invalid asset")
	}
	code, issuer := parts[0], parts[1]
	if !stellarCodeRE.MatchString(code) {
		return "", NewError(ErrInvalidReceipt, "invalid asset code")
	}
	if !isValidStellarAccount(issuer) {
		return "", NewError(ErrInvalidReceipt, "invalid asset issuer")
	}
	return code + ":" + issuer, nil
}

// isValidStellarAccount validates a G.../M... strkey with CRC16-XModem checksum.
func isValidStellarAccount(s string) bool {
	if !stellarDestinationRE.MatchString(s) {
		return false
	}
	decoded, err := decodeBase32Strkey(s)
	if err != nil || len(decoded) < 3 {
		return false
	}
	payload := decoded[:len(decoded)-2]
	checksum := uint16(decoded[len(decoded)-2]) | uint16(decoded[len(decoded)-1])<<8
	return crc16XModem(payload) == checksum
}

func decodeBase32Strkey(s string) ([]byte, error) {
	const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
	s = strings.ToUpper(s)
	out := make([]byte, 0, len(s)*5/8)
	var buffer uint32
	var bits uint
	for i := 0; i < len(s); i++ {
		idx := strings.IndexByte(alphabet, s[i])
		if idx < 0 || idx > 31 {
			return nil, errors.New("invalid base32")
		}
		buffer = (buffer << 5) | uint32(uint8(idx))
		bits += 5
		for bits >= 8 {
			bits -= 8
			out = append(out, byte((buffer>>bits)&0xff))
		}
	}
	return out, nil
}

func crc16XModem(data []byte) uint16 {
	var crc uint16
	for _, b := range data {
		crc ^= uint16(b) << 8
		for i := 0; i < 8; i++ {
			if crc&0x8000 != 0 {
				crc = (crc << 1) ^ 0x1021
			} else {
				crc <<= 1
			}
		}
	}
	return crc
}
