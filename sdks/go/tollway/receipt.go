package tollway

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"math/big"
	"sort"
	"strings"
	"time"
)

const (
	ReceiptAlgorithmEd25519 = "Ed25519"
	ReceiptAlgorithmEdDSA   = "EdDSA"
	ReceiptAlgorithmES256   = "ES256"
)

type SettlementRef struct {
	Kind      string `json:"kind"`
	TxHash    string `json:"txHash,omitempty"`
	ChannelID string `json:"channelId,omitempty"`
	Sequence  *int64 `json:"sequence,omitempty"`
}

type ReceiptBody struct {
	Version    int             `json:"version"`
	ID         string          `json:"id"`
	Payer      string          `json:"payer"`
	Payee      string          `json:"payee"`
	Amount     string          `json:"amount"`
	Asset      string          `json:"asset"`
	Resource   string          `json:"resource"`
	Model      SettlementModel `json:"model"`
	Settlement SettlementRef   `json:"settlement"`
	Network    StellarNetwork  `json:"network"`
	IssuedAt   string          `json:"issuedAt"`
	OfferHash  *string         `json:"offerHash,omitempty"`
	Method     *string         `json:"method,omitempty"`
	ExpiresAt  *string         `json:"expiresAt,omitempty"`
}

type ReceiptSignature struct {
	KeyID     string `json:"keyId"`
	Algorithm string `json:"algorithm"`
	Value     string `json:"value"`
}

type SignedReceipt struct {
	Receipt   ReceiptBody      `json:"receipt"`
	Signature ReceiptSignature `json:"signature"`
}

type SignatureInput struct {
	Message   []byte
	Signature []byte
	KeyID     string
	Algorithm string
}

type ReceiptSigner interface {
	KeyID() string
	Algorithm() string
	Sign(message []byte) ([]byte, error)
}

type ReceiptVerifier interface {
	Verify(input SignatureInput) bool
}

type ReceiptVerification struct {
	Valid   bool
	Receipt *SignedReceipt
	Reason  string
}

type schemaIssue struct {
	Path    string
	Message string
}

func formatSchemaIssues(issues []schemaIssue) string {
	parts := make([]string, 0, len(issues))
	for _, issue := range issues {
		path := issue.Path
		if path == "" {
			path = "(root)"
		}
		parts = append(parts, fmt.Sprintf("%s: %s", path, issue.Message))
	}
	return strings.Join(parts, "; ")
}

func normalizeJSONValue(value any) (any, error) {
	if value == nil {
		return nil, nil
	}
	encoded, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	decoder := json.NewDecoder(bytes.NewReader(encoded))
	decoder.UseNumber()
	var decoded any
	if err := decoder.Decode(&decoded); err != nil {
		return nil, err
	}
	return decoded, nil
}

func schemaPath(base, key string) string {
	if base == "" {
		return key
	}
	return base + "." + key
}

func checkSchemaUnknown(object map[string]any, base string, allowed map[string]bool, issues *[]schemaIssue) {
	keys := make([]string, 0, len(object))
	for key := range object {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	for _, key := range keys {
		if !allowed[key] {
			*issues = append(*issues, schemaIssue{
				Path:    schemaPath(base, key),
				Message: "unrecognized key",
			})
		}
	}
}

func schemaNonEmptyString(object map[string]any, key, base string, issues *[]schemaIssue) (string, bool) {
	value, exists := object[key]
	path := schemaPath(base, key)
	if !exists {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected string"})
		return "", false
	}
	text, ok := value.(string)
	if !ok || text == "" {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected non-empty string"})
		return "", false
	}
	return text, true
}

func schemaISODateTime(object map[string]any, key, base string, required bool, issues *[]schemaIssue) (string, time.Time, bool) {
	value, exists := object[key]
	path := schemaPath(base, key)
	if !exists {
		if required {
			*issues = append(*issues, schemaIssue{Path: path, Message: "expected ISO 8601 datetime"})
		}
		return "", time.Time{}, false
	}
	text, ok := value.(string)
	if !ok {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected ISO 8601 datetime"})
		return "", time.Time{}, false
	}
	parsed, err := time.Parse(time.RFC3339Nano, text)
	if err != nil {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected ISO 8601 datetime"})
		return "", time.Time{}, false
	}
	return text, parsed, true
}

func validateReceiptBodyRaw(value any, base string) (ReceiptBody, []schemaIssue) {
	var issues []schemaIssue
	object, ok := value.(map[string]any)
	if !ok {
		issues = append(issues, schemaIssue{Path: base, Message: "expected object"})
		return ReceiptBody{}, issues
	}
	versionValue, hasVersion := object["version"]
	version, versionOK := integerValue(versionValue)
	if !hasVersion || !versionOK || (version != 1 && version != 2) {
		issues = append(issues, schemaIssue{
			Path:    schemaPath(base, "version"),
			Message: "Invalid discriminator value. Expected '1' | '2'",
		})
		return ReceiptBody{}, issues
	}
	allowed := map[string]bool{
		"version": true, "id": true, "payer": true, "payee": true, "amount": true,
		"asset": true, "resource": true, "model": true, "settlement": true,
		"network": true, "issuedAt": true,
	}
	if version == 2 {
		allowed["offerHash"] = true
		allowed["method"] = true
		allowed["expiresAt"] = true
	}
	checkSchemaUnknown(object, base, allowed, &issues)
	body := ReceiptBody{Version: int(version)}
	body.ID, _ = schemaNonEmptyString(object, "id", base, &issues)
	body.Payer, _ = schemaNonEmptyString(object, "payer", base, &issues)
	body.Payee, _ = schemaNonEmptyString(object, "payee", base, &issues)
	body.Amount, _ = schemaNonEmptyString(object, "amount", base, &issues)
	if body.Amount != "" && !integerStringPattern.MatchString(body.Amount) {
		issues = append(issues, schemaIssue{
			Path:    schemaPath(base, "amount"),
			Message: "amount must be an integer string",
		})
	}
	body.Asset, _ = schemaNonEmptyString(object, "asset", base, &issues)
	body.Resource, _ = schemaNonEmptyString(object, "resource", base, &issues)

	modelRaw, modelExists := object["model"]
	modelText, modelIsString := modelRaw.(string)
	if !modelExists || !modelIsString || (modelText != string(ModelX402) && modelText != string(ModelMPPCharge) && modelText != string(ModelMPPChannel)) {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "model"), Message: "expected 'x402', 'mpp-charge', or 'mpp-channel'"})
	} else {
		body.Model = SettlementModel(modelText)
	}

	networkRaw, networkExists := object["network"]
	networkText, networkIsString := networkRaw.(string)
	if !networkExists || !networkIsString || (networkText != string(NetworkTestnet) && networkText != string(NetworkMainnet)) {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "network"), Message: "expected 'testnet' or 'mainnet'"})
	} else {
		body.Network = StellarNetwork(networkText)
	}

	if issuedAt, _, ok := schemaISODateTime(object, "issuedAt", base, true, &issues); ok {
		body.IssuedAt = issuedAt
	}

	settlementRaw, settlementExists := object["settlement"]
	if !settlementExists {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "settlement"), Message: "expected object"})
	} else {
		settlement, settlementIssues := validateSettlementRefRaw(settlementRaw, schemaPath(base, "settlement"))
		issues = append(issues, settlementIssues...)
		body.Settlement = settlement
		if len(settlementIssues) == 0 && body.Model != "" {
			expected := "transaction"
			if body.Model == ModelMPPChannel {
				expected = "channel-commitment"
			}
			if settlement.Kind != expected {
				issues = append(issues, schemaIssue{
					Path:    schemaPath(base, "settlement.kind"),
					Message: fmt.Sprintf("model %q settles via %q, got %q", body.Model, expected, settlement.Kind),
				})
			}
		}
	}

	if version == 2 {
		offerHash, _ := schemaNonEmptyString(object, "offerHash", base, &issues)
		if offerHash != "" {
			body.OfferHash = &offerHash
		}
		method, _ := schemaNonEmptyString(object, "method", base, &issues)
		if method != "" {
			body.Method = &method
		}
		if expiresAt, expiresTime, ok := schemaISODateTime(object, "expiresAt", base, false, &issues); ok {
			body.ExpiresAt = &expiresAt
			if body.IssuedAt != "" {
				if issuedTime, err := time.Parse(time.RFC3339Nano, body.IssuedAt); err == nil && !expiresTime.After(issuedTime) {
					issues = append(issues, schemaIssue{
						Path:    schemaPath(base, "expiresAt"),
						Message: "expiresAt must be strictly after issuedAt",
					})
				}
			}
		}
	}
	return body, issues
}

func validateSettlementRefRaw(value any, base string) (SettlementRef, []schemaIssue) {
	var issues []schemaIssue
	object, ok := value.(map[string]any)
	if !ok {
		issues = append(issues, schemaIssue{Path: base, Message: "expected object"})
		return SettlementRef{}, issues
	}
	kindRaw, _ := object["kind"].(string)
	switch kindRaw {
	case "transaction":
		checkSchemaUnknown(object, base, map[string]bool{"kind": true, "txHash": true}, &issues)
		txHash, _ := schemaNonEmptyString(object, "txHash", base, &issues)
		return SettlementRef{Kind: "transaction", TxHash: txHash}, issues
	case "channel-commitment":
		checkSchemaUnknown(object, base, map[string]bool{"kind": true, "channelId": true, "sequence": true}, &issues)
		channelID, _ := schemaNonEmptyString(object, "channelId", base, &issues)
		ref := SettlementRef{Kind: "channel-commitment", ChannelID: channelID}
		sequenceValue, exists := object["sequence"]
		sequence, sequenceOK := integerValue(sequenceValue)
		if !exists || !sequenceOK || sequence < 0 || sequence > maxSafeInteger {
			issues = append(issues, schemaIssue{Path: schemaPath(base, "sequence"), Message: "expected non-negative integer"})
		} else {
			ref.Sequence = &sequence
		}
		return ref, issues
	default:
		issues = append(issues, schemaIssue{Path: schemaPath(base, "kind"), Message: "expected 'transaction' or 'channel-commitment'"})
		return SettlementRef{}, issues
	}
}

func validateReceiptSignatureRaw(value any, base string) (ReceiptSignature, []schemaIssue) {
	var issues []schemaIssue
	object, ok := value.(map[string]any)
	if !ok {
		issues = append(issues, schemaIssue{Path: base, Message: "expected object"})
		return ReceiptSignature{}, issues
	}
	checkSchemaUnknown(object, base, map[string]bool{"keyId": true, "algorithm": true, "value": true}, &issues)
	keyID, _ := schemaNonEmptyString(object, "keyId", base, &issues)
	algorithm, _ := schemaNonEmptyString(object, "algorithm", base, &issues)
	valueText, _ := schemaNonEmptyString(object, "value", base, &issues)
	return ReceiptSignature{KeyID: keyID, Algorithm: algorithm, Value: valueText}, issues
}

func validateSignedReceiptRaw(value any) (*SignedReceipt, []schemaIssue) {
	return validateSignedReceiptRawAt(value, "")
}

func validateSignedReceiptRawAt(value any, base string) (*SignedReceipt, []schemaIssue) {
	normalized, err := normalizeJSONValue(value)
	if err != nil {
		return nil, []schemaIssue{{Path: base, Message: "expected object"}}
	}
	object, ok := normalized.(map[string]any)
	if !ok {
		return nil, []schemaIssue{{Path: base, Message: "expected object"}}
	}
	var issues []schemaIssue
	checkSchemaUnknown(object, base, map[string]bool{"receipt": true, "signature": true}, &issues)
	receiptPath := schemaPath(base, "receipt")
	receiptRaw, receiptExists := object["receipt"]
	if !receiptExists {
		issues = append(issues, schemaIssue{Path: receiptPath, Message: "expected object"})
	} else {
		receipt, receiptIssues := validateReceiptBodyRaw(receiptRaw, receiptPath)
		issues = append(issues, receiptIssues...)
		if len(receiptIssues) == 0 {
			signaturePath := schemaPath(base, "signature")
			signatureRaw, signatureExists := object["signature"]
			var signature ReceiptSignature
			var signatureIssues []schemaIssue
			if !signatureExists {
				signatureIssues = []schemaIssue{{Path: signaturePath, Message: "expected object"}}
			} else {
				signature, signatureIssues = validateReceiptSignatureRaw(signatureRaw, signaturePath)
			}
			issues = append(issues, signatureIssues...)
			if len(issues) == 0 {
				return &SignedReceipt{Receipt: receipt, Signature: signature}, nil
			}
		}
	}
	return nil, issues
}

func ValidateSignedReceipt(candidate any) (*SignedReceipt, error) {
	receipt, issues := validateSignedReceiptRaw(candidate)
	if len(issues) > 0 {
		return nil, NewError(ErrInvalidReceipt, formatSchemaIssues(issues))
	}
	return receipt, nil
}

func ParseSignedReceipt(candidate any) (*SignedReceipt, error) {
	return ValidateSignedReceipt(candidate)
}

func SignReceipt(body ReceiptBody, signer ReceiptSigner) (*SignedReceipt, error) {
	if signer == nil {
		return nil, NewError(ErrInvalidSigningKey, "receipt signer is required")
	}
	normalized, err := normalizeJSONValue(body)
	if err != nil {
		return nil, WrapError(ErrInvalidReceipt, "receipt body cannot be encoded", err)
	}
	parsed, issues := validateReceiptBodyRaw(normalized, "")
	if len(issues) > 0 {
		return nil, NewError(ErrInvalidReceipt, formatSchemaIssues(issues))
	}
	message, err := CanonicalBytes(parsed)
	if err != nil {
		return nil, err
	}
	signature, err := signer.Sign(message)
	if err != nil {
		return nil, WrapError(ErrSignerFailed, "receipt signing failed", err)
	}
	return &SignedReceipt{
		Receipt: parsed,
		Signature: ReceiptSignature{
			KeyID:     signer.KeyID(),
			Algorithm: signer.Algorithm(),
			Value:     BytesToBase64URL(signature),
		},
	}, nil
}

func VerifyReceipt(candidate any, verifier ReceiptVerifier, now ...time.Time) ReceiptVerification {
	if verifier == nil {
		return ReceiptVerification{Valid: false, Reason: "a verifier is required"}
	}
	parsed, issues := validateSignedReceiptRaw(candidate)
	if len(issues) > 0 {
		return ReceiptVerification{Valid: false, Reason: formatSchemaIssues(issues)}
	}
	signatureBytes, err := Base64URLToBytes(parsed.Signature.Value)
	if err != nil {
		return ReceiptVerification{Valid: false, Reason: "signature.value is not base64url"}
	}
	message, err := CanonicalBytes(parsed.Receipt)
	if err != nil {
		return ReceiptVerification{Valid: false, Reason: err.Error()}
	}
	input := SignatureInput{
		Message:   message,
		Signature: signatureBytes,
		KeyID:     parsed.Signature.KeyID,
		Algorithm: parsed.Signature.Algorithm,
	}
	valid, failureReason := callReceiptVerifier(verifier, input)
	if !valid {
		if failureReason == "" {
			failureReason = "signature does not verify against any trusted key"
		}
		return ReceiptVerification{Valid: false, Reason: failureReason}
	}
	if parsed.Receipt.Version == 2 && parsed.Receipt.ExpiresAt != nil {
		expires, err := time.Parse(time.RFC3339Nano, *parsed.Receipt.ExpiresAt)
		if err == nil {
			checkTime := time.Now()
			if len(now) > 0 {
				checkTime = now[0]
			}
			if !checkTime.Before(expires) {
				return ReceiptVerification{Valid: false, Reason: "receipt expired"}
			}
		}
	}
	return ReceiptVerification{Valid: true, Receipt: parsed}
}

func callReceiptVerifier(verifier ReceiptVerifier, input SignatureInput) (valid bool, reason string) {
	defer func() {
		if recovered := recover(); recovered != nil {
			valid = false
			reason = fmt.Sprintf("the verifier failed: %v", recovered)
		}
	}()
	return verifier.Verify(input), ""
}

func canonicalReceiptAlgorithm(name string) string {
	if name == ReceiptAlgorithmEd25519 {
		return ReceiptAlgorithmEdDSA
	}
	return name
}

type Ed25519Signer struct {
	keyID      string
	algorithm  string
	privateKey ed25519.PrivateKey
	publicKey  ed25519.PublicKey
}

func NewEd25519Signer(keyID string, seed []byte) (*Ed25519Signer, error) {
	if len(seed) != ed25519.SeedSize {
		return nil, NewError(ErrInvalidSigningKey, fmt.Sprintf("Ed25519 seed must be %d bytes, got %d", ed25519.SeedSize, len(seed)))
	}
	privateKey := ed25519.NewKeyFromSeed(seed)
	publicKey := privateKey.Public().(ed25519.PublicKey)
	if keyID == "" {
		keyID = BytesToBase64URL(publicKey)
	}
	return &Ed25519Signer{
		keyID:      keyID,
		algorithm:  ReceiptAlgorithmEd25519,
		privateKey: privateKey,
		publicKey:  publicKey,
	}, nil
}

func NewEd25519SignerWithAlgorithm(keyID, algorithm string, seed []byte) (*Ed25519Signer, error) {
	signer, err := NewEd25519Signer(keyID, seed)
	if err != nil {
		return nil, err
	}
	if algorithm == "" {
		return nil, NewError(ErrInvalidSigningKey, "Ed25519 signer algorithm must not be empty")
	}
	if canonicalReceiptAlgorithm(algorithm) != ReceiptAlgorithmEdDSA {
		return nil, NewError(ErrInvalidSigningKey, fmt.Sprintf("unsupported Ed25519 signer algorithm: %s", algorithm))
	}
	signer.algorithm = algorithm
	return signer, nil
}

func Ed25519PublicKeyFromSeed(seed []byte) (ed25519.PublicKey, error) {
	if len(seed) != ed25519.SeedSize {
		return nil, NewError(ErrInvalidSigningKey, fmt.Sprintf("Ed25519 seed must be %d bytes, got %d", ed25519.SeedSize, len(seed)))
	}
	privateKey := ed25519.NewKeyFromSeed(seed)
	publicKey := privateKey.Public().(ed25519.PublicKey)
	out := make(ed25519.PublicKey, len(publicKey))
	copy(out, publicKey)
	return out, nil
}

func (s *Ed25519Signer) KeyID() string     { return s.keyID }
func (s *Ed25519Signer) Algorithm() string { return s.algorithm }

func (s *Ed25519Signer) PublicKey() ed25519.PublicKey {
	out := make(ed25519.PublicKey, len(s.publicKey))
	copy(out, s.publicKey)
	return out
}

func (s *Ed25519Signer) Sign(message []byte) ([]byte, error) {
	return ed25519.Sign(s.privateKey, message), nil
}

type Ed25519Verifier struct {
	keys map[string]ed25519.PublicKey
}

func NewEd25519Verifier(keys map[string]ed25519.PublicKey) *Ed25519Verifier {
	copied := make(map[string]ed25519.PublicKey, len(keys))
	for keyID, key := range keys {
		if len(key) != ed25519.PublicKeySize {
			continue
		}
		value := make(ed25519.PublicKey, len(key))
		copy(value, key)
		copied[keyID] = value
	}
	return &Ed25519Verifier{keys: copied}
}

func NewEd25519VerifierFromBase64(keys map[string]string) (*Ed25519Verifier, error) {
	parsed := make(map[string]ed25519.PublicKey, len(keys))
	for keyID, encoded := range keys {
		raw, err := Base64URLToBytes(encoded)
		if err != nil {
			return nil, WrapError(ErrInvalidSigningKey, fmt.Sprintf("invalid Ed25519 public key %s", keyID), err)
		}
		if len(raw) != ed25519.PublicKeySize {
			return nil, NewError(ErrInvalidSigningKey, fmt.Sprintf("Ed25519 public key %s must be %d bytes, got %d", keyID, ed25519.PublicKeySize, len(raw)))
		}
		parsed[keyID] = ed25519.PublicKey(raw)
	}
	return NewEd25519Verifier(parsed), nil
}

func (v *Ed25519Verifier) Verify(input SignatureInput) bool {
	if canonicalReceiptAlgorithm(input.Algorithm) != ReceiptAlgorithmEdDSA {
		return false
	}
	key, ok := v.keys[input.KeyID]
	if !ok || len(key) != ed25519.PublicKeySize || len(input.Signature) != ed25519.SignatureSize {
		return false
	}
	return ed25519.Verify(key, input.Message, input.Signature)
}

type ES256Signer struct {
	keyID      string
	privateKey *ecdsa.PrivateKey
}

func NewES256Signer(keyID string, privateKey *ecdsa.PrivateKey) (*ES256Signer, error) {
	if privateKey == nil || privateKey.D == nil || privateKey.D.Sign() <= 0 {
		return nil, NewError(ErrInvalidSigningKey, "ES256 private key is invalid")
	}
	if privateKey.PublicKey.Curve == nil || privateKey.PublicKey.Curve != elliptic.P256() {
		return nil, NewError(ErrInvalidSigningKey, "ES256 private key must use P-256")
	}
	if !privateKey.PublicKey.Curve.IsOnCurve(privateKey.PublicKey.X, privateKey.PublicKey.Y) {
		return nil, NewError(ErrInvalidSigningKey, "ES256 public key is not on P-256")
	}
	if keyID == "" {
		keyID = "ES256"
	}
	return &ES256Signer{keyID: keyID, privateKey: privateKey}, nil
}

func (s *ES256Signer) KeyID() string     { return s.keyID }
func (s *ES256Signer) Algorithm() string { return ReceiptAlgorithmES256 }

func (s *ES256Signer) PublicKey() *ecdsa.PublicKey {
	return &s.privateKey.PublicKey
}

func (s *ES256Signer) Sign(message []byte) ([]byte, error) {
	digest := sha256.Sum256(message)
	r, ss, err := ecdsa.Sign(rand.Reader, s.privateKey, digest[:])
	if err != nil {
		return nil, err
	}
	order := elliptic.P256().Params().N
	halfOrder := new(big.Int).Rsh(order, 1)
	if ss.Cmp(halfOrder) > 0 {
		ss = new(big.Int).Sub(order, ss)
	}
	signature := make([]byte, 64)
	r.FillBytes(signature[:32])
	ss.FillBytes(signature[32:])
	return signature, nil
}

type ES256Verifier struct {
	keys map[string]*ecdsa.PublicKey
}

func NewES256Verifier(keys map[string]*ecdsa.PublicKey) *ES256Verifier {
	copied := make(map[string]*ecdsa.PublicKey, len(keys))
	for keyID, key := range keys {
		if key == nil || key.Curve == nil || key.X == nil || key.Y == nil {
			continue
		}
		copied[keyID] = key
	}
	return &ES256Verifier{keys: copied}
}

func ParseES256PublicKey(xBase64url, yBase64url string) (*ecdsa.PublicKey, error) {
	xBytes, err := Base64URLToBytes(xBase64url)
	if err != nil {
		return nil, WrapError(ErrInvalidSigningKey, "invalid P-256 x coordinate", err)
	}
	yBytes, err := Base64URLToBytes(yBase64url)
	if err != nil {
		return nil, WrapError(ErrInvalidSigningKey, "invalid P-256 y coordinate", err)
	}
	if len(xBytes) != 32 || len(yBytes) != 32 {
		return nil, NewError(ErrInvalidSigningKey, "P-256 coordinates must be 32 bytes each")
	}
	curve := elliptic.P256()
	x := new(big.Int).SetBytes(xBytes)
	y := new(big.Int).SetBytes(yBytes)
	if !curve.IsOnCurve(x, y) {
		return nil, NewError(ErrInvalidSigningKey, "P-256 public key is not on the curve")
	}
	return &ecdsa.PublicKey{Curve: curve, X: x, Y: y}, nil
}

func VerifyES256Signature(publicKey *ecdsa.PublicKey, message, signature []byte) bool {
	if publicKey == nil || publicKey.Curve == nil || publicKey.X == nil || publicKey.Y == nil {
		return false
	}
	if publicKey.Curve != elliptic.P256() || len(signature) != 64 {
		return false
	}
	r := new(big.Int).SetBytes(signature[:32])
	s := new(big.Int).SetBytes(signature[32:])
	order := elliptic.P256().Params().N
	if r.Sign() <= 0 || s.Sign() <= 0 || r.Cmp(order) >= 0 || s.Cmp(order) >= 0 {
		return false
	}
	halfOrder := new(big.Int).Rsh(order, 1)
	if s.Cmp(halfOrder) > 0 {
		return false
	}
	digest := sha256.Sum256(message)
	return ecdsa.Verify(publicKey, digest[:], r, s)
}

func (v *ES256Verifier) Verify(input SignatureInput) bool {
	if input.Algorithm != ReceiptAlgorithmES256 {
		return false
	}
	key, ok := v.keys[input.KeyID]
	if !ok {
		return false
	}
	return VerifyES256Signature(key, input.Message, input.Signature)
}

type VerifierKey struct {
	Ed25519 ed25519.PublicKey
	ECDSA   *ecdsa.PublicKey
}

type KeySetVerifier struct {
	keys map[string]VerifierKey
}

func NewKeySetVerifier(keys map[string]VerifierKey) *KeySetVerifier {
	copied := make(map[string]VerifierKey, len(keys))
	for keyID, key := range keys {
		copied[keyID] = key
	}
	return &KeySetVerifier{keys: copied}
}

func (v *KeySetVerifier) Verify(input SignatureInput) bool {
	key, ok := v.keys[input.KeyID]
	if !ok {
		return false
	}
	switch canonicalReceiptAlgorithm(input.Algorithm) {
	case ReceiptAlgorithmEdDSA:
		if len(key.Ed25519) != ed25519.PublicKeySize || len(input.Signature) != ed25519.SignatureSize {
			return false
		}
		return ed25519.Verify(key.Ed25519, input.Message, input.Signature)
	case ReceiptAlgorithmES256:
		return VerifyES256Signature(key.ECDSA, input.Message, input.Signature)
	default:
		return false
	}
}
