package tollway

import (
	"crypto/ed25519"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func verifierFromVectorKeys(t *testing.T, rawKeys map[string]any) *KeySetVerifier {
	t.Helper()
	keys := make(map[string]VerifierKey, len(rawKeys))
	if _, isJWK := rawKeys["kty"]; isJWK {
		keyID, _ := rawKeys["kid"].(string)
		x, _ := rawKeys["x"].(string)
		y, _ := rawKeys["y"].(string)
		publicKey, err := ParseES256PublicKey(x, y)
		if err != nil {
			t.Fatalf("es256 key %s: %v", keyID, err)
		}
		keys[keyID] = VerifierKey{ECDSA: publicKey}
		return NewKeySetVerifier(keys)
	}
	for keyID, raw := range rawKeys {
		switch value := raw.(type) {
		case string:
			publicKey, err := NewEd25519VerifierFromBase64(map[string]string{keyID: value})
			if err != nil {
				t.Fatalf("ed25519 key %s: %v", keyID, err)
			}
			public := publicKey.keys[keyID]
			var copied ed25519.PublicKey = append([]byte(nil), public...)
			keys[keyID] = VerifierKey{Ed25519: copied}
		case map[string]any:
			x, _ := value["x"].(string)
			y, _ := value["y"].(string)
			publicKey, err := ParseES256PublicKey(x, y)
			if err != nil {
				t.Fatalf("es256 key %s: %v", keyID, err)
			}
			keys[keyID] = VerifierKey{ECDSA: publicKey}
		default:
			t.Fatalf("unsupported key material for %s: %T", keyID, raw)
		}
	}
	return NewKeySetVerifier(keys)
}

func TestReceiptVectors(t *testing.T) {
	data, err := os.ReadFile(filepath.Join(repoRoot(t), "spec", "vectors", "receipts.json"))
	if err != nil {
		t.Fatalf("read receipt vectors: %v", err)
	}
	var file struct {
		Vectors []struct {
			Name  string `json:"name"`
			Why   string `json:"why"`
			Input struct {
				Body      any            `json:"body"`
				Signed    any            `json:"signed"`
				Keys      map[string]any `json:"keys"`
				Now       string         `json:"now"`
				Signature map[string]any `json:"signature"`
			} `json:"input"`
			Expected struct {
				Valid   bool   `json:"valid"`
				Reason  string `json:"reason"`
				Receipt any    `json:"receipt"`
			} `json:"expected"`
		} `json:"vectors"`
	}
	if err := unmarshalVectorJSON(data, &file); err != nil {
		t.Fatalf("decode receipt vectors: %v", err)
	}
	now := time.Date(2026, 12, 18, 12, 0, 0, 0, time.UTC)
	seen := map[string]bool{}
	for _, vector := range file.Vectors {
		seen[vector.Name] = true
		verifier := verifierFromVectorKeys(t, vector.Input.Keys)
		nowTime := now
		if vector.Input.Now != "" {
			parsed, err := time.Parse(time.RFC3339Nano, vector.Input.Now)
			if err != nil {
				t.Fatalf("%s: bad now: %v", vector.Name, err)
			}
			nowTime = parsed
		}
		candidate := vector.Input.Signed
		if candidate == nil {
			candidate = map[string]any{
				"receipt":   vector.Input.Body,
				"signature": vector.Input.Signature,
			}
		}
		verification := VerifyReceipt(candidate, verifier, nowTime)
		if verification.Valid != vector.Expected.Valid {
			t.Fatalf("%s: valid = %v, want %v (reason %q)", vector.Name, verification.Valid, vector.Expected.Valid, verification.Reason)
		}
		if !vector.Expected.Valid && verification.Reason != vector.Expected.Reason {
			t.Fatalf("%s: reason = %q, want %q", vector.Name, verification.Reason, vector.Expected.Reason)
		}
		if vector.Expected.Valid {
			if verification.Receipt == nil {
				t.Fatalf("%s: missing verified receipt", vector.Name)
			}
		}
	}

	required := []string{
		"v1-valid-ed25519", "v2-valid-ed25519", "tampered-amount", "wrong-trusted-key",
		"unknown-version", "bad-signature-encoding", "high-s-es256-rejected",
	}
	for _, name := range required {
		if !seen[name] {
			t.Fatalf("missing receipt vector %s", name)
		}
	}
}

func TestSignReceiptMatchesEd25519Vectors(t *testing.T) {
	data, err := os.ReadFile(filepath.Join(repoRoot(t), "spec", "vectors", "receipts.json"))
	if err != nil {
		t.Fatal(err)
	}
	var file struct {
		Vectors []struct {
			Name  string `json:"name"`
			Input struct {
				Body      ReceiptBody `json:"body"`
				Signature struct {
					KeyID     string `json:"keyId"`
					Algorithm string `json:"algorithm"`
					Value     string `json:"value"`
				} `json:"signature"`
			} `json:"input"`
		} `json:"vectors"`
	}
	if err := unmarshalVectorJSON(data, &file); err != nil {
		t.Fatal(err)
	}
	seed := make([]byte, ed25519.SeedSize)
	for i := range seed {
		seed[i] = byte(i)
	}
	var test2Seed = []byte{
		0x4c, 0xcd, 0x08, 0x9b, 0x28, 0xff, 0x96, 0xda,
		0x9d, 0xb6, 0xc3, 0x46, 0xec, 0x11, 0x4e, 0x0f,
		0x5b, 0x8a, 0x31, 0x9f, 0x35, 0xab, 0xa6, 0x24,
		0xda, 0x8c, 0xf6, 0xed, 0x4f, 0xb8, 0xa6, 0xfb,
	}
	signer, err := NewEd25519Signer("rfc8032-test2", test2Seed)
	if err != nil {
		t.Fatal(err)
	}
	for _, vector := range file.Vectors {
		if vector.Name != "v1-valid-ed25519" && vector.Name != "v2-valid-ed25519" {
			continue
		}
		signed, err := SignReceipt(vector.Input.Body, signer)
		if err != nil {
			t.Fatalf("%s: sign: %v", vector.Name, err)
		}
		if signed.Signature.Value != vector.Input.Signature.Value {
			t.Fatalf("%s: signature = %s, want %s", vector.Name, signed.Signature.Value, vector.Input.Signature.Value)
		}
		if signed.Signature.Algorithm != vector.Input.Signature.Algorithm || signed.Signature.KeyID != vector.Input.Signature.KeyID {
			t.Fatalf("%s: signature metadata = %+v", vector.Name, signed.Signature)
		}
	}
}

func TestReceiptExpiryAndAlgorithmValidation(t *testing.T) {
	seed := make([]byte, ed25519.SeedSize)
	for i := range seed {
		seed[i] = byte(i + 1)
	}
	signer, err := NewEd25519Signer("key-1", seed)
	if err != nil {
		t.Fatal(err)
	}
	body := ReceiptBody{
		Version:  2,
		ID:       "receipt-1",
		Payer:    "GPAYER",
		Payee:    "GPAYEE",
		Amount:   "100",
		Asset:    "USDC",
		Resource: "https://example.com/resource",
		Model:    ModelX402,
		Settlement: SettlementRef{
			Kind:   "transaction",
			TxHash: "0xabc",
		},
		Network:   NetworkTestnet,
		IssuedAt:  "2026-01-01T00:00:00Z",
		OfferHash: stringPointer("offer"),
		Method:    stringPointer("GET"),
		ExpiresAt: stringPointer("2026-01-01T01:00:00Z"),
	}
	signed, err := SignReceipt(body, signer)
	if err != nil {
		t.Fatalf("sign receipt: %v", err)
	}
	verifier := NewEd25519Verifier(map[string]ed25519.PublicKey{"key-1": signer.PublicKey()})
	issued, _ := time.Parse(time.RFC3339, body.IssuedAt)
	if result := VerifyReceipt(signed, verifier, issued); !result.Valid {
		t.Fatalf("issued time rejected: %s", result.Reason)
	}
	beforeExpiry, _ := time.Parse(time.RFC3339, "2026-01-01T00:59:59Z")
	if result := VerifyReceipt(signed, verifier, beforeExpiry); !result.Valid {
		t.Fatalf("before expiry rejected: %s", result.Reason)
	}
	atExpiry, _ := time.Parse(time.RFC3339, *body.ExpiresAt)
	if result := VerifyReceipt(signed, verifier, atExpiry); result.Valid || result.Reason != "receipt expired" {
		t.Fatalf("expiry boundary result = %+v", result)
	}

	algorithmSigner, err := NewEd25519SignerWithAlgorithm("key-1", ReceiptAlgorithmEdDSA, seed)
	if err != nil {
		t.Fatal(err)
	}
	signedEdDSA, err := SignReceipt(body, algorithmSigner)
	if err != nil {
		t.Fatal(err)
	}
	if signedEdDSA.Signature.Algorithm != ReceiptAlgorithmEdDSA {
		t.Fatalf("algorithm = %s", signedEdDSA.Signature.Algorithm)
	}
	if result := VerifyReceipt(signedEdDSA, verifier, issued); !result.Valid {
		t.Fatalf("EdDSA signature rejected: %s", result.Reason)
	}
	if _, err := NewEd25519SignerWithAlgorithm("key-1", "ES256", seed); err == nil {
		t.Fatal("Ed25519 signer accepted ES256")
	}
	if _, err := NewEd25519Signer("key-1", []byte{1, 2, 3}); err == nil {
		t.Fatal("short Ed25519 seed accepted")
	}
	if result := VerifyReceipt(signed, nil, issued); result.Valid || result.Reason != "a verifier is required" {
		t.Fatalf("nil verifier result = %+v", result)
	}
}

func stringPointer(value string) *string {
	return &value
}
