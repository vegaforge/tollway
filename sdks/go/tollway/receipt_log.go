package tollway

import (
	"fmt"
	"regexp"
	"sync"
	"time"
)

const (
	ReceiptLogGenesisHash    = "0000000000000000000000000000000000000000000000000000000000000000"
	ReceiptLogCheckpointType = "tollway-receipt-log-checkpoint"
	sha256HexPatternLiteral  = `^[0-9a-f]{64}$`
)

var sha256HexPattern = regexp.MustCompile(sha256HexPatternLiteral)

type ReceiptLogEntry struct {
	Seq        int           `json:"seq"`
	PrevHash   string        `json:"prevHash"`
	Receipt    SignedReceipt `json:"receipt"`
	AppendedAt string        `json:"appendedAt"`
	EntryHash  string        `json:"entryHash"`
}

type ReceiptLogCheckpoint struct {
	Type     string `json:"type"`
	Version  int    `json:"version"`
	LogID    string `json:"logId"`
	Size     int    `json:"size"`
	HeadHash string `json:"headHash"`
	IssuedAt string `json:"issuedAt"`
}

type SignedReceiptLogCheckpoint struct {
	Checkpoint ReceiptLogCheckpoint `json:"checkpoint"`
	Signature  ReceiptSignature     `json:"signature"`
}

type ReceiptLogHead struct {
	Size     int    `json:"size"`
	HeadHash string `json:"headHash"`
}

func formatLogTimestamp(t time.Time) string {
	return t.UTC().Format("2006-01-02T15:04:05.000Z")
}

func ComputeReceiptLogEntryHash(entry ReceiptLogEntry) (string, error) {
	unhashed := struct {
		Seq        int           `json:"seq"`
		PrevHash   string        `json:"prevHash"`
		Receipt    SignedReceipt `json:"receipt"`
		AppendedAt string        `json:"appendedAt"`
	}{
		Seq:        entry.Seq,
		PrevHash:   entry.PrevHash,
		Receipt:    entry.Receipt,
		AppendedAt: entry.AppendedAt,
	}
	canonical, err := CanonicalBytes(unhashed)
	if err != nil {
		return "", WrapError(ErrCanonicalizationFailed, "cannot canonicalize receipt log entry", err)
	}
	return SHA256Hex(canonical), nil
}

func schemaSHA256Hex(object map[string]any, key, base string, issues *[]schemaIssue) (string, bool) {
	value, exists := object[key]
	path := schemaPath(base, key)
	if !exists {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected a lowercase hex SHA-256 digest"})
		return "", false
	}
	text, ok := value.(string)
	if !ok || !sha256HexPattern.MatchString(text) {
		*issues = append(*issues, schemaIssue{Path: path, Message: "expected a lowercase hex SHA-256 digest"})
		return "", false
	}
	return text, true
}

func validateReceiptLogEntryRaw(value any) (*ReceiptLogEntry, []schemaIssue) {
	normalized, err := normalizeJSONValue(value)
	if err != nil {
		return nil, []schemaIssue{{Path: "", Message: "expected object"}}
	}
	object, ok := normalized.(map[string]any)
	if !ok {
		return nil, []schemaIssue{{Path: "", Message: "expected object"}}
	}
	var issues []schemaIssue
	checkSchemaUnknown(object, "", map[string]bool{
		"seq": true, "prevHash": true, "receipt": true, "appendedAt": true, "entryHash": true,
	}, &issues)

	seqValue, seqExists := object["seq"]
	seq, seqOK := integerValue(seqValue)
	if !seqExists || !seqOK || seq < 0 || seq > maxSafeInteger {
		issues = append(issues, schemaIssue{Path: "seq", Message: "expected non-negative integer"})
	}
	prevHash, _ := schemaSHA256Hex(object, "prevHash", "", &issues)
	entryHash, _ := schemaSHA256Hex(object, "entryHash", "", &issues)

	var receipt SignedReceipt
	receiptRaw, receiptExists := object["receipt"]
	if !receiptExists {
		issues = append(issues, schemaIssue{Path: "receipt", Message: "expected object"})
	} else {
		parsedReceipt, receiptIssues := validateSignedReceiptRawAt(receiptRaw, "receipt")
		issues = append(issues, receiptIssues...)
		if parsedReceipt != nil {
			receipt = *parsedReceipt
		}
	}

	appendedAt, _, _ := schemaISODateTime(object, "appendedAt", "", true, &issues)
	if len(issues) > 0 {
		return nil, issues
	}
	return &ReceiptLogEntry{
		Seq:        int(seq),
		PrevHash:   prevHash,
		Receipt:    receipt,
		AppendedAt: appendedAt,
		EntryHash:  entryHash,
	}, nil
}

func validateCheckpointBodyRaw(value any, base string) (ReceiptLogCheckpoint, []schemaIssue) {
	normalized, err := normalizeJSONValue(value)
	if err != nil {
		return ReceiptLogCheckpoint{}, []schemaIssue{{Path: base, Message: "expected object"}}
	}
	object, ok := normalized.(map[string]any)
	if !ok {
		return ReceiptLogCheckpoint{}, []schemaIssue{{Path: base, Message: "expected object"}}
	}
	var issues []schemaIssue
	checkSchemaUnknown(object, base, map[string]bool{
		"type": true, "version": true, "logId": true, "size": true, "headHash": true, "issuedAt": true,
	}, &issues)
	checkpoint := ReceiptLogCheckpoint{}
	if typeValue, ok := object["type"].(string); !ok || typeValue != ReceiptLogCheckpointType {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "type"), Message: fmt.Sprintf("expected %q", ReceiptLogCheckpointType)})
	} else {
		checkpoint.Type = typeValue
	}
	if versionValue, ok := integerValue(object["version"]); !ok || versionValue != 1 {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "version"), Message: "expected 1"})
	} else {
		checkpoint.Version = int(versionValue)
	}
	logID, _ := schemaNonEmptyString(object, "logId", base, &issues)
	checkpoint.LogID = logID
	sizeValue, sizeExists := object["size"]
	size, sizeOK := integerValue(sizeValue)
	if !sizeExists || !sizeOK || size < 0 || size > maxSafeInteger {
		issues = append(issues, schemaIssue{Path: schemaPath(base, "size"), Message: "expected non-negative integer"})
	} else {
		checkpoint.Size = int(size)
	}
	headHash, _ := schemaSHA256Hex(object, "headHash", base, &issues)
	checkpoint.HeadHash = headHash
	issuedAt, _, _ := schemaISODateTime(object, "issuedAt", base, true, &issues)
	checkpoint.IssuedAt = issuedAt
	return checkpoint, issues
}

func validateSignedCheckpointRaw(value any) (*SignedReceiptLogCheckpoint, []schemaIssue) {
	normalized, err := normalizeJSONValue(value)
	if err != nil {
		return nil, []schemaIssue{{Path: "", Message: "expected object"}}
	}
	object, ok := normalized.(map[string]any)
	if !ok {
		return nil, []schemaIssue{{Path: "", Message: "expected object"}}
	}
	var issues []schemaIssue
	checkSchemaUnknown(object, "", map[string]bool{"checkpoint": true, "signature": true}, &issues)
	checkpointRaw, checkpointExists := object["checkpoint"]
	var checkpoint ReceiptLogCheckpoint
	if !checkpointExists {
		issues = append(issues, schemaIssue{Path: "checkpoint", Message: "expected object"})
	} else {
		var checkpointIssues []schemaIssue
		checkpoint, checkpointIssues = validateCheckpointBodyRaw(checkpointRaw, "checkpoint")
		issues = append(issues, checkpointIssues...)
	}
	var signature ReceiptSignature
	signatureRaw, signatureExists := object["signature"]
	if !signatureExists {
		issues = append(issues, schemaIssue{Path: "signature", Message: "expected object"})
	} else {
		var signatureIssues []schemaIssue
		signature, signatureIssues = validateReceiptSignatureRaw(signatureRaw, "signature")
		issues = append(issues, signatureIssues...)
	}
	if len(issues) > 0 {
		return nil, issues
	}
	return &SignedReceiptLogCheckpoint{Checkpoint: checkpoint, Signature: signature}, nil
}

func SignReceiptLogCheckpoint(checkpoint ReceiptLogCheckpoint, signer ReceiptSigner) (*SignedReceiptLogCheckpoint, error) {
	if signer == nil {
		return nil, NewError(ErrInvalidSigningKey, "receipt log signer is required")
	}
	validated, issues := validateCheckpointBodyRaw(checkpoint, "")
	if len(issues) > 0 {
		return nil, NewError(ErrInvalidReceipt, formatSchemaIssues(issues))
	}
	canonical, err := CanonicalBytes(validated)
	if err != nil {
		return nil, err
	}
	signature, err := signer.Sign(canonical)
	if err != nil {
		return nil, WrapError(ErrSignerFailed, "checkpoint signing failed", err)
	}
	return &SignedReceiptLogCheckpoint{
		Checkpoint: validated,
		Signature: ReceiptSignature{
			KeyID:     signer.KeyID(),
			Algorithm: signer.Algorithm(),
			Value:     BytesToBase64URL(signature),
		},
	}, nil
}

type VerifyReceiptLogCheckpointOptions struct {
	LogID string
}

type ReceiptLogCheckpointVerification struct {
	Valid      bool
	Checkpoint *SignedReceiptLogCheckpoint
	Reason     string
}

func VerifyReceiptLogCheckpoint(candidate any, verifier ReceiptVerifier, options *VerifyReceiptLogCheckpointOptions) ReceiptLogCheckpointVerification {
	if verifier == nil {
		return ReceiptLogCheckpointVerification{Valid: false, Reason: "a verifier is required"}
	}
	parsed, issues := validateSignedCheckpointRaw(candidate)
	if len(issues) > 0 {
		return ReceiptLogCheckpointVerification{Valid: false, Reason: formatSchemaIssues(issues)}
	}
	if options != nil && options.LogID != "" && parsed.Checkpoint.LogID != options.LogID {
		return ReceiptLogCheckpointVerification{
			Valid:  false,
			Reason: fmt.Sprintf("checkpoint is for log %q, expected %q", parsed.Checkpoint.LogID, options.LogID),
		}
	}
	signatureBytes, err := Base64URLToBytes(parsed.Signature.Value)
	if err != nil {
		return ReceiptLogCheckpointVerification{Valid: false, Reason: "signature.value is not base64url"}
	}
	canonical, err := CanonicalBytes(parsed.Checkpoint)
	if err != nil {
		return ReceiptLogCheckpointVerification{Valid: false, Reason: err.Error()}
	}
	valid, reason := callReceiptVerifier(verifier, SignatureInput{
		Message:   canonical,
		Signature: signatureBytes,
		KeyID:     parsed.Signature.KeyID,
		Algorithm: parsed.Signature.Algorithm,
	})
	if !valid {
		if reason == "" {
			reason = "signature does not verify against any trusted key"
		}
		return ReceiptLogCheckpointVerification{Valid: false, Reason: reason}
	}
	return ReceiptLogCheckpointVerification{Valid: true, Checkpoint: parsed}
}

type ReceiptLogFailureKind string

const (
	ReceiptLogFailureMalformedEntry     ReceiptLogFailureKind = "malformed-entry"
	ReceiptLogFailureGapOrReorder       ReceiptLogFailureKind = "gap-or-reorder"
	ReceiptLogFailureBrokenLink         ReceiptLogFailureKind = "broken-link"
	ReceiptLogFailureModifiedEntry      ReceiptLogFailureKind = "modified-entry"
	ReceiptLogFailureReceiptSignature   ReceiptLogFailureKind = "receipt-signature"
	ReceiptLogFailureTruncated          ReceiptLogFailureKind = "truncated"
	ReceiptLogFailureCheckpointMismatch ReceiptLogFailureKind = "checkpoint-mismatch"
	ReceiptLogFailureInvalidCheckpoint  ReceiptLogFailureKind = "invalid-checkpoint"
)

type ReceiptLogVerificationResult struct {
	Valid    bool
	Size     int
	HeadHash string
	Kind     ReceiptLogFailureKind
	Seq      *int
	Reason   string
}

type VerifyReceiptLogOptions struct {
	Verifier           ReceiptVerifier
	Checkpoint         any
	CheckpointVerifier ReceiptVerifier
	LogID              string
}

func intPointer(value int) *int {
	return &value
}

func receiptLogFailure(kind ReceiptLogFailureKind, seq *int, reason string) ReceiptLogVerificationResult {
	return ReceiptLogVerificationResult{Valid: false, Kind: kind, Seq: seq, Reason: reason}
}

func VerifyReceiptLog[T any](entries []T, options VerifyReceiptLogOptions) ReceiptLogVerificationResult {
	var anchor *ReceiptLogCheckpoint
	if options.Checkpoint != nil {
		checkpointVerifier := options.CheckpointVerifier
		if checkpointVerifier == nil {
			checkpointVerifier = options.Verifier
		}
		if checkpointVerifier == nil {
			return receiptLogFailure(ReceiptLogFailureInvalidCheckpoint, nil, "a checkpoint was given without a verifier for its signature")
		}
		var checkpointOptions *VerifyReceiptLogCheckpointOptions
		if options.LogID != "" {
			checkpointOptions = &VerifyReceiptLogCheckpointOptions{LogID: options.LogID}
		}
		verified := VerifyReceiptLogCheckpoint(options.Checkpoint, checkpointVerifier, checkpointOptions)
		if !verified.Valid {
			return receiptLogFailure(ReceiptLogFailureInvalidCheckpoint, nil, verified.Reason)
		}
		anchor = &verified.Checkpoint.Checkpoint
	}

	hashes := make([]string, 0, len(entries))
	prevHash := ReceiptLogGenesisHash
	for position := 0; position < len(entries); position++ {
		entry, issues := validateReceiptLogEntryRaw(entries[position])
		if len(issues) > 0 {
			return receiptLogFailure(ReceiptLogFailureMalformedEntry, intPointer(position), formatSchemaIssues(issues))
		}
		if entry.Seq != position {
			return receiptLogFailure(
				ReceiptLogFailureGapOrReorder,
				intPointer(position),
				fmt.Sprintf("entry at position %d has seq %d", position, entry.Seq),
			)
		}
		if entry.PrevHash != prevHash {
			return receiptLogFailure(
				ReceiptLogFailureBrokenLink,
				intPointer(position),
				fmt.Sprintf("prevHash does not match the entryHash of seq %d", position-1),
			)
		}
		computed, err := ComputeReceiptLogEntryHash(*entry)
		if err != nil || computed != entry.EntryHash {
			return receiptLogFailure(
				ReceiptLogFailureModifiedEntry,
				intPointer(position),
				"entryHash does not match the entry's contents",
			)
		}
		if options.Verifier != nil {
			appendedAt, parseErr := time.Parse(time.RFC3339Nano, entry.AppendedAt)
			if parseErr != nil {
				return receiptLogFailure(ReceiptLogFailureMalformedEntry, intPointer(position), "appendedAt is not a valid ISO 8601 datetime")
			}
			check := VerifyReceipt(entry.Receipt, options.Verifier, appendedAt)
			if !check.Valid {
				return receiptLogFailure(ReceiptLogFailureReceiptSignature, intPointer(position), check.Reason)
			}
		}
		hashes = append(hashes, entry.EntryHash)
		prevHash = entry.EntryHash
	}

	if anchor != nil {
		if len(entries) < anchor.Size {
			return receiptLogFailure(
				ReceiptLogFailureTruncated,
				intPointer(len(entries)),
				fmt.Sprintf("log has %d entries; the checkpoint covers %d", len(entries), anchor.Size),
			)
		}
		anchoredHash := ReceiptLogGenesisHash
		if anchor.Size > 0 {
			anchoredHash = hashes[anchor.Size-1]
		}
		if anchoredHash != anchor.HeadHash {
			var seq *int
			if anchor.Size > 0 {
				seq = intPointer(anchor.Size - 1)
			}
			return receiptLogFailure(
				ReceiptLogFailureCheckpointMismatch,
				seq,
				"the log does not match the checkpoint's headHash",
			)
		}
	}
	return ReceiptLogVerificationResult{Valid: true, Size: len(entries), HeadHash: prevHash}
}

type ReceiptLogStore interface {
	Head() (ReceiptLogHead, error)
	Append(entry ReceiptLogEntry) error
	Read(fromSeq int, limit int) ([]ReceiptLogEntry, error)
}

func assertExtendsHead(head ReceiptLogHead, entry ReceiptLogEntry) error {
	if entry.Seq != head.Size || entry.PrevHash != head.HeadHash {
		return NewError(ErrReceiptLogConflict, fmt.Sprintf("entry seq %d does not extend the log head (size %d)", entry.Seq, head.Size))
	}
	return nil
}

func assertReadRange(fromSeq, limit int) error {
	if fromSeq < 0 {
		return fmt.Errorf("fromSeq must be a non-negative integer, got %d", fromSeq)
	}
	if limit < 1 {
		return fmt.Errorf("limit must be a positive integer, got %d", limit)
	}
	return nil
}

type MemoryReceiptLogStore struct {
	mu      sync.RWMutex
	entries []ReceiptLogEntry
}

func NewMemoryReceiptLogStore() *MemoryReceiptLogStore {
	return &MemoryReceiptLogStore{entries: make([]ReceiptLogEntry, 0)}
}

func (s *MemoryReceiptLogStore) headLocked() ReceiptLogHead {
	if len(s.entries) == 0 {
		return ReceiptLogHead{Size: 0, HeadHash: ReceiptLogGenesisHash}
	}
	last := s.entries[len(s.entries)-1]
	return ReceiptLogHead{Size: len(s.entries), HeadHash: last.EntryHash}
}

func (s *MemoryReceiptLogStore) Head() (ReceiptLogHead, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.headLocked(), nil
}

func (s *MemoryReceiptLogStore) Append(entry ReceiptLogEntry) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := assertExtendsHead(s.headLocked(), entry); err != nil {
		return err
	}
	s.entries = append(s.entries, entry)
	return nil
}

func (s *MemoryReceiptLogStore) Read(fromSeq, limit int) ([]ReceiptLogEntry, error) {
	if err := assertReadRange(fromSeq, limit); err != nil {
		return nil, err
	}
	s.mu.RLock()
	defer s.mu.RUnlock()
	if fromSeq >= len(s.entries) {
		return []ReceiptLogEntry{}, nil
	}
	end := fromSeq + limit
	if end > len(s.entries) {
		end = len(s.entries)
	}
	out := make([]ReceiptLogEntry, end-fromSeq)
	copy(out, s.entries[fromSeq:end])
	return out, nil
}

type ReceiptLogOptions struct {
	Store             ReceiptLogStore
	LogID             string
	Verifier          ReceiptVerifier
	Signer            ReceiptSigner
	Now               func() time.Time
	CheckpointEvery   int
	OnCheckpoint      func(*SignedReceiptLogCheckpoint) error
	OnCheckpointError func(error, int)
}

type ReceiptLog struct {
	mu                sync.Mutex
	store             ReceiptLogStore
	logID             string
	verifier          ReceiptVerifier
	signer            ReceiptSigner
	now               func() time.Time
	checkpointEvery   int
	onCheckpoint      func(*SignedReceiptLogCheckpoint) error
	onCheckpointError func(error, int)
	latest            *SignedReceiptLogCheckpoint
}

func NewReceiptLog(options ReceiptLogOptions) (*ReceiptLog, error) {
	if options.LogID == "" {
		return nil, fmt.Errorf("logId must not be empty")
	}
	if options.Store == nil {
		return nil, fmt.Errorf("receipt log store is required")
	}
	if options.Verifier == nil {
		return nil, fmt.Errorf("receipt verifier is required")
	}
	if options.CheckpointEvery != 0 {
		if options.CheckpointEvery < 1 {
			return nil, fmt.Errorf("checkpointEvery must be a positive integer, got %d", options.CheckpointEvery)
		}
		if options.Signer == nil {
			return nil, fmt.Errorf("checkpointEvery needs a signer")
		}
	}
	now := options.Now
	if now == nil {
		now = time.Now
	}
	return &ReceiptLog{
		store:             options.Store,
		logID:             options.LogID,
		verifier:          options.Verifier,
		signer:            options.Signer,
		now:               now,
		checkpointEvery:   options.CheckpointEvery,
		onCheckpoint:      options.OnCheckpoint,
		onCheckpointError: options.OnCheckpointError,
	}, nil
}

func (l *ReceiptLog) LogID() string {
	return l.logID
}

func (l *ReceiptLog) Append(receipt any) (ReceiptLogEntry, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	now := l.now().UTC().Truncate(time.Millisecond)
	verification := VerifyReceipt(receipt, l.verifier, now)
	if !verification.Valid {
		return ReceiptLogEntry{}, NewError(ErrReceiptVerificationFailed, fmt.Sprintf("receipt not appended: %s", verification.Reason))
	}
	head, err := l.store.Head()
	if err != nil {
		return ReceiptLogEntry{}, err
	}
	entry := ReceiptLogEntry{
		Seq:        head.Size,
		PrevHash:   head.HeadHash,
		Receipt:    *verification.Receipt,
		AppendedAt: formatLogTimestamp(now),
	}
	entryHash, err := ComputeReceiptLogEntryHash(entry)
	if err != nil {
		return ReceiptLogEntry{}, err
	}
	entry.EntryHash = entryHash
	if err := l.store.Append(entry); err != nil {
		return ReceiptLogEntry{}, err
	}
	size := entry.Seq + 1
	if l.checkpointEvery > 0 && size%l.checkpointEvery == 0 {
		if _, err := l.signHeadLocked(ReceiptLogHead{Size: size, HeadHash: entry.EntryHash}); err != nil && l.onCheckpointError != nil {
			l.onCheckpointError(err, size)
		}
	}
	return entry, nil
}

func (l *ReceiptLog) Head() (ReceiptLogHead, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.store.Head()
}

func (l *ReceiptLog) Read(fromSeq, limit int) ([]ReceiptLogEntry, error) {
	if err := assertReadRange(fromSeq, limit); err != nil {
		return nil, err
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.store.Read(fromSeq, limit)
}

func (l *ReceiptLog) signHeadLocked(head ReceiptLogHead) (*SignedReceiptLogCheckpoint, error) {
	if l.signer == nil {
		return nil, NewError(ErrInvalidSigningKey, "the receipt log has no signer for checkpoints")
	}
	checkpoint := ReceiptLogCheckpoint{
		Type:     ReceiptLogCheckpointType,
		Version:  1,
		LogID:    l.logID,
		Size:     head.Size,
		HeadHash: head.HeadHash,
		IssuedAt: formatLogTimestamp(l.now()),
	}
	signed, err := SignReceiptLogCheckpoint(checkpoint, l.signer)
	if err != nil {
		return nil, err
	}
	l.latest = signed
	if l.onCheckpoint != nil {
		if err := l.onCheckpoint(signed); err != nil {
			return nil, err
		}
	}
	return signed, nil
}

func (l *ReceiptLog) Checkpoint() (*SignedReceiptLogCheckpoint, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	head, err := l.store.Head()
	if err != nil {
		return nil, err
	}
	return l.signHeadLocked(head)
}

func (l *ReceiptLog) LatestCheckpoint() *SignedReceiptLogCheckpoint {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.latest == nil {
		return nil
	}
	copied := *l.latest
	return &copied
}
