package tollway

import (
	"bytes"
	"testing"
)

// Native fuzz targets for the parsers in this package that read untrusted input.
// Properties checked: no panic, and where a canonical form exists, it is stable.
// Run locally with: go test -run=^$ -fuzz=FuzzParseAmount -fuzztime=30s ./sdks/go/tollway

func FuzzParseAmount(f *testing.F) {
	for _, seed := range []string{"0", "1", "10000000", "922337203685477580700", "", "-1", "+1", " 1", "1.0", "1e3"} {
		f.Add(seed)
	}
	f.Fuzz(func(t *testing.T, s string) {
		canonical, err := ParseAmount(s)
		if err != nil {
			return
		}
		again, err := ParseAmount(canonical)
		if err != nil {
			t.Fatalf("canonical form %q rejected: %v", canonical, err)
		}
		if again != canonical {
			t.Fatalf("canonical form not stable: %q -> %q", canonical, again)
		}
	})
}

func FuzzBase64URLRoundTrip(f *testing.F) {
	for _, seed := range []string{"", "AQID", "AQI", "_-8", "+/==", "a"} {
		f.Add(seed)
	}
	f.Fuzz(func(t *testing.T, s string) {
		decoded, err := Base64URLToBytes(s)
		if err != nil {
			return
		}
		reencoded := BytesToBase64URL(decoded)
		again, err := Base64URLToBytes(reencoded)
		if err != nil {
			t.Fatalf("re-encoded %q failed to decode: %v", reencoded, err)
		}
		if !bytes.Equal(again, decoded) {
			t.Fatalf("round trip changed bytes for input %q", s)
		}
	})
}

func FuzzBase64StdNoPanic(f *testing.F) {
	for _, seed := range []string{"", "AQID", "AQ==", "%%%"} {
		f.Add(seed)
	}
	f.Fuzz(func(t *testing.T, s string) {
		decoded, err := Base64StdToBytes(s)
		if err != nil {
			return
		}
		if len(decoded) > len(s) {
			t.Fatalf("decoded %d bytes from %d input bytes", len(decoded), len(s))
		}
	})
}

func FuzzStellarAddressChecks(f *testing.F) {
	for _, seed := range []string{"", "G", "GABC", "CABC", "not-an-address"} {
		f.Add(seed)
	}
	f.Fuzz(func(t *testing.T, s string) {
		_ = IsStellarDestinationAddress(s)
		_ = IsStellarAssetAddress(s)
		_, _ = ParseAsset(s)
		_, _ = CAIP2ToNetwork(s)
	})
}
