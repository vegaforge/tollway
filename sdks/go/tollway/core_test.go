package tollway

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func TestErrorCodesMatchSpec(t *testing.T) {
	root := repoRoot(t)
	b, err := os.ReadFile(filepath.Join(root, "spec", "errors.json"))
	if err != nil {
		t.Fatalf("read spec/errors.json: %v", err)
	}
	var spec struct {
		Codes []string `json:"codes"`
	}
	if err := json.Unmarshal(b, &spec); err != nil {
		t.Fatalf("parse spec/errors.json: %v", err)
	}
	got := make([]string, 0, len(AllErrorCodes))
	for _, c := range AllErrorCodes {
		got = append(got, string(c))
	}
	if !reflect.DeepEqual(got, spec.Codes) {
		t.Fatalf("error codes mismatch\n got: %v\nwant: %v", got, spec.Codes)
	}
}

func TestParseAmount(t *testing.T) {
	valid := []string{"0", "1", "10000000", "999999999999999999999"}
	for _, v := range valid {
		got, err := ParseAmount(v)
		if err != nil {
			t.Fatalf("ParseAmount(%q) unexpected error: %v", v, err)
		}
		if got != v {
			t.Fatalf("ParseAmount(%q) round trip = %q", v, got)
		}
	}
	invalid := []string{"", " 1", "1 ", "+1", "-1", "1.0", "1e3", "01", "00", "0x10", "abc", "1 2"}
	for _, v := range invalid {
		if _, err := ParseAmount(v); err == nil {
			t.Fatalf("ParseAmount(%q) expected error", v)
		} else if te, ok := err.(*TollwayError); !ok || te.Code != ErrInvalidAmount {
			t.Fatalf("ParseAmount(%q) expected invalid-amount, got %v", v, err)
		}
	}
}

func FuzzParseAmountRoundTrip(f *testing.F) {
	seeds := []string{"0", "1", "10", "10000000", "12345678901234567890"}
	for _, s := range seeds {
		f.Add(s)
	}
	f.Fuzz(func(t *testing.T, s string) {
		got, err := ParseAmount(s)
		if err != nil {
			return
		}
		if got != s {
			t.Fatalf("round trip mismatch: %q -> %q", s, got)
		}
		got2, err2 := ParseAmount(got)
		if err2 != nil || got2 != got {
			t.Fatalf("second parse mismatch: %q %v", got, err2)
		}
	})
}

func TestCAIP2NetworkMapping(t *testing.T) {
	cases := []struct {
		network StellarNetwork
		caip2   string
		pass    string
	}{
		{NetworkTestnet, StellarTestnetCAIP2, StellarTestnetPassphrase},
		{NetworkMainnet, StellarPubnetCAIP2, StellarMainnetPassphrase},
	}
	for _, c := range cases {
		got, err := NetworkToCAIP2(c.network)
		if err != nil || got != c.caip2 {
			t.Fatalf("NetworkToCAIP2(%s)=%q,%v", c.network, got, err)
		}
		net, err := CAIP2ToNetwork(c.caip2)
		if err != nil || net != c.network {
			t.Fatalf("CAIP2ToNetwork(%s)=%q,%v", c.caip2, net, err)
		}
		pass, err := NetworkPassphrase(c.network)
		if err != nil || pass != c.pass {
			t.Fatalf("NetworkPassphrase(%s)=%q,%v", c.network, pass, err)
		}
	}
	if _, err := CAIP2ToNetwork("stellar:unknown"); err == nil {
		t.Fatalf("expected unknown caip2 error")
	}
	if _, err := NetworkToCAIP2("nope"); err == nil {
		t.Fatalf("expected unknown network error")
	}
}

func TestParseAsset(t *testing.T) {
	valid := []string{
		"native",
		"CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
		"USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
	}
	for _, v := range valid {
		got, err := ParseAsset(v)
		if err != nil {
			t.Fatalf("ParseAsset(%q) unexpected error: %v", v, err)
		}
		if got != v {
			t.Fatalf("ParseAsset(%q)=%q", v, got)
		}
	}
	invalid := []string{"", "NOPE", "USDC:not-an-issuer", "bad:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN"}
	for _, v := range invalid {
		if _, err := ParseAsset(v); err == nil {
			t.Fatalf("ParseAsset(%q) expected error", v)
		}
	}
}

func FuzzParseAssetRoundTrip(f *testing.F) {
	for _, s := range []string{"native", "USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN"} {
		f.Add(s)
	}
	f.Fuzz(func(t *testing.T, s string) {
		got, err := ParseAsset(s)
		if err != nil {
			return
		}
		got2, err2 := ParseAsset(got)
		if err2 != nil || got2 != got {
			t.Fatalf("asset round trip mismatch: %q -> %q (%v)", s, got, err2)
		}
	})
}

func TestBase64Helpers(t *testing.T) {
	raw := []byte("hello")
	b64 := BytesToBase64Std(raw)
	if b64 != "aGVsbG8=" {
		t.Fatalf("std base64: %s", b64)
	}
	dec, err := Base64StdToBytes(b64)
	if err != nil || string(dec) != "hello" {
		t.Fatalf("std decode: %q %v", dec, err)
	}
	if _, err := Base64StdToBytes("aGVsbG8-"); err == nil {
		t.Fatalf("expected base64url reject")
	}
	b64u := BytesToBase64URL(raw)
	if b64u != "aGVsbG8" {
		t.Fatalf("base64url: %s", b64u)
	}
	dec2, err := Base64URLToBytes(b64u)
	if err != nil || string(dec2) != "hello" {
		t.Fatalf("base64url decode: %q %v", dec2, err)
	}
	if _, err := Base64URLToBytes("aGVsbG8+"); err == nil {
		t.Fatalf("expected std alphabet reject")
	}
}
