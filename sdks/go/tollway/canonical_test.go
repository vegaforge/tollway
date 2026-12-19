package tollway

import (
	"crypto/ecdsa"
	"encoding/hex"
	"math"
	"os"
	"path/filepath"
	"testing"
)

func TestCanonicalAndEd25519Vectors(t *testing.T) {
	data, err := os.ReadFile(filepath.Join(repoRoot(t), "spec", "vectors", "canonical-and-ed25519.json"))
	if err != nil {
		t.Fatalf("read canonical vectors: %v", err)
	}
	var file struct {
		Vectors []struct {
			Name               string `json:"name"`
			Input              any    `json:"input"`
			CanonicalJSON      string `json:"canonicalJson"`
			CanonicalHex       string `json:"canonicalHex"`
			SignatureBase64url string `json:"signatureBase64url"`
		} `json:"vectors"`
		ES256Vectors []struct {
			Name               string `json:"name"`
			Input              any    `json:"input"`
			CanonicalHex       string `json:"canonicalHex"`
			SignatureBase64url string `json:"signatureBase64url"`
		} `json:"es256Vectors"`
	}
	if err := unmarshalVectorJSON(data, &file); err != nil {
		t.Fatalf("decode canonical vectors: %v", err)
	}
	seed, err := hex.DecodeString("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
	if err != nil {
		t.Fatal(err)
	}
	signer, err := NewEd25519Signer("rfc8032-test2", seed)
	if err != nil {
		t.Fatal(err)
	}
	for _, vector := range file.Vectors {
		canonical, err := CanonicalJSON(vector.Input)
		if err != nil {
			t.Fatalf("%s: canonicalize: %v", vector.Name, err)
		}
		if vector.CanonicalJSON != "" && canonical != vector.CanonicalJSON {
			t.Fatalf("%s: canonical JSON = %q, want %q", vector.Name, canonical, vector.CanonicalJSON)
		}
		if vector.CanonicalHex != "" {
			raw, err := hex.DecodeString(vector.CanonicalHex)
			if err != nil {
				t.Fatalf("%s: bad vector hex: %v", vector.Name, err)
			}
			if canonical != string(raw) {
				t.Fatalf("%s: canonical JSON = %q, want hex-decoded %q", vector.Name, canonical, string(raw))
			}
		}
		signature, err := signer.Sign([]byte(canonical))
		if err != nil {
			t.Fatalf("%s: sign: %v", vector.Name, err)
		}
		if vector.SignatureBase64url != "" {
			encoded := BytesToBase64URL(signature)
			if encoded != vector.SignatureBase64url {
				t.Fatalf("%s: signature = %s, want %s", vector.Name, encoded, vector.SignatureBase64url)
			}
		}
	}

	publicKey, err := ParseES256PublicKey("YP7UuiVanTHJYet0xjVtaMBJuJI7Yfps5mliLmDyn7Y", "eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk")
	if err != nil {
		t.Fatalf("parse ES256 key: %v", err)
	}
	verifier := NewES256Verifier(map[string]*ecdsa.PublicKey{"rfc6979-a25": publicKey})
	for _, vector := range file.ES256Vectors {
		canonical, err := CanonicalJSON(vector.Input)
		if err != nil {
			t.Fatalf("%s: canonicalize: %v", vector.Name, err)
		}
		if vector.CanonicalHex != "" {
			raw, err := hex.DecodeString(vector.CanonicalHex)
			if err != nil {
				t.Fatal(err)
			}
			if canonical != string(raw) {
				t.Fatalf("%s: canonical JSON mismatch", vector.Name)
			}
		}
		signature, err := Base64URLToBytes(vector.SignatureBase64url)
		if err != nil {
			t.Fatal(err)
		}
		if !verifier.Verify(SignatureInput{
			Message:   []byte(canonical),
			Signature: signature,
			KeyID:     "rfc6979-a25",
			Algorithm: ReceiptAlgorithmES256,
		}) {
			t.Fatalf("%s: ES256 signature did not verify", vector.Name)
		}
	}
}

func TestCanonicalNumberFormatting(t *testing.T) {
	cases := []struct {
		value float64
		want  string
	}{
		{0, "0"},
		{math.Copysign(0, -1), "0"},
		{1, "1"},
		{-1, "-1"},
		{1.5, "1.5"},
		{1e20, "100000000000000000000"},
		{1e21, "1e+21"},
		{1e-6, "0.000001"},
		{1e-7, "1e-7"},
		{1.2345678901234567e-10, "1.2345678901234568e-10"},
		{1000000000000000128, "1000000000000000100"},
	}
	for _, tc := range cases {
		got, err := CanonicalJSON(tc.value)
		if err != nil {
			t.Fatalf("CanonicalJSON(%v): %v", tc.value, err)
		}
		if got != tc.want {
			t.Fatalf("CanonicalJSON(%v) = %q, want %q", tc.value, got, tc.want)
		}
	}
	if _, err := CanonicalJSON(math.NaN()); err == nil {
		t.Fatal("NaN accepted")
	}
	if _, err := CanonicalJSON(math.Inf(1)); err == nil {
		t.Fatal("Inf accepted")
	}
	if _, err := CanonicalJSON(string([]byte{0xff})); err == nil {
		t.Fatal("invalid UTF-8 accepted")
	}
}

func TestCanonicalObjectOrderingAndEscaping(t *testing.T) {
	input := map[string]any{
		"\r": "x",
		"€":  "y",
		"😂":  "z",
		"דּ":  "w",
	}
	got, err := CanonicalJSON(input)
	if err != nil {
		t.Fatal(err)
	}
	want := "{\"\\r\":\"x\",\"€\":\"y\",\"😂\":\"z\",\"דּ\":\"w\"}"
	if got != want {
		t.Fatalf("canonical = %q, want %q", got, want)
	}
	digest := SHA256Hex([]byte("abc"))
	if digest != "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" {
		t.Fatalf("SHA256Hex = %s", digest)
	}
}
