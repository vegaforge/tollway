package tollway

import (
	"errors"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"
)

var receiptLogTestSeed = []byte{
	0x4c, 0xcd, 0x08, 0x9b, 0x28, 0xff, 0x96, 0xda,
	0x9d, 0xb6, 0xc3, 0x46, 0xec, 0x11, 0x4e, 0x0f,
	0x5b, 0x8a, 0x31, 0x9f, 0x35, 0xab, 0xa6, 0x24,
	0xda, 0x8c, 0xf6, 0xed, 0x4f, 0xb8, 0xa6, 0xfb,
}

func receiptLogTestSigner(t *testing.T) *Ed25519Signer {
	t.Helper()
	signer, err := NewEd25519Signer("rfc8032-test2", receiptLogTestSeed)
	if err != nil {
		t.Fatal(err)
	}
	return signer
}

func receiptLogTestVerifier(t *testing.T) *KeySetVerifier {
	t.Helper()
	signer := receiptLogTestSigner(t)
	return NewKeySetVerifier(map[string]VerifierKey{
		"rfc8032-test2": {Ed25519: signer.PublicKey()},
	})
}

func receiptLogTestSignedReceipt(t *testing.T, signer *Ed25519Signer, index int) *SignedReceipt {
	t.Helper()
	issued := time.Date(2026, 12, 18, 0, 0, 0, 0, time.UTC).Add(time.Duration(index) * time.Minute)
	body := ReceiptBody{
		Version:  2,
		ID:       "rcpt-log-" + string(rune('a'+index)),
		Payer:    "GPAYER4FQMHOXSP5XGSAK5JRTVLWJUJHLAI6NTGCIWBYLBH2F4QRAFXN",
		Payee:    "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM",
		Amount:   "10000000",
		Asset:    "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
		Resource: "https://api.example.com/quotes/latest",
		Model:    ModelX402,
		Settlement: SettlementRef{
			Kind:   "transaction",
			TxHash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Network:   NetworkTestnet,
		IssuedAt:  formatLogTimestamp(issued),
		OfferHash: stringPointer("ozoBBvqbNXOJr_SLQJIJEjeBSNNBOyXN_rWlDtKm3rI"),
		Method:    stringPointer("GET"),
		ExpiresAt: stringPointer(formatLogTimestamp(issued.Add(24 * time.Hour))),
	}
	signed, err := SignReceipt(body, signer)
	if err != nil {
		t.Fatalf("sign receipt %d: %v", index, err)
	}
	return signed
}

func receiptLogTestEntries(t *testing.T, count int) []ReceiptLogEntry {
	t.Helper()
	signer := receiptLogTestSigner(t)
	entries := make([]ReceiptLogEntry, 0, count)
	prevHash := ReceiptLogGenesisHash
	for index := 0; index < count; index++ {
		entry := ReceiptLogEntry{
			Seq:        index,
			PrevHash:   prevHash,
			Receipt:    *receiptLogTestSignedReceipt(t, signer, index),
			AppendedAt: formatLogTimestamp(time.Date(2026, 12, 18, 12, 0, index, 0, time.UTC)),
		}
		hash, err := ComputeReceiptLogEntryHash(entry)
		if err != nil {
			t.Fatal(err)
		}
		entry.EntryHash = hash
		prevHash = hash
		entries = append(entries, entry)
	}
	return entries
}

func receiptLogTestCheckpoint(t *testing.T, logID string, entries []ReceiptLogEntry, signer *Ed25519Signer) *SignedReceiptLogCheckpoint {
	t.Helper()
	headHash := ReceiptLogGenesisHash
	if len(entries) > 0 {
		headHash = entries[len(entries)-1].EntryHash
	}
	checkpoint, err := SignReceiptLogCheckpoint(ReceiptLogCheckpoint{
		Type:     ReceiptLogCheckpointType,
		Version:  1,
		LogID:    logID,
		Size:     len(entries),
		HeadHash: headHash,
		IssuedAt: "2026-12-18T12:05:00.000Z",
	}, signer)
	if err != nil {
		t.Fatal(err)
	}
	return checkpoint
}

func TestReceiptLogVectors(t *testing.T) {
	data, err := os.ReadFile(filepath.Join(repoRoot(t), "spec", "vectors", "receipt-log.json"))
	if err != nil {
		t.Fatalf("read receipt log vectors: %v", err)
	}
	var file struct {
		Vectors []struct {
			Name       string         `json:"name"`
			Why        string         `json:"why"`
			Keys       map[string]any `json:"keys"`
			LogID      string         `json:"logId"`
			Entries    []any          `json:"entries"`
			Checkpoint any            `json:"checkpoint"`
			Expected   struct {
				Valid    bool                  `json:"valid"`
				Size     int                   `json:"size"`
				HeadHash string                `json:"headHash"`
				Kind     ReceiptLogFailureKind `json:"kind"`
				Seq      *int                  `json:"seq"`
			} `json:"expected"`
		} `json:"vectors"`
	}
	if err := unmarshalVectorJSON(data, &file); err != nil {
		t.Fatalf("decode receipt log vectors: %v", err)
	}
	if len(file.Vectors) == 0 {
		t.Fatal("receipt-log.json has no vectors")
	}
	seenKinds := map[ReceiptLogFailureKind]bool{}
	for _, vector := range file.Vectors {
		verifier := verifierFromVectorKeys(t, vector.Keys)
		result := VerifyReceiptLog(vector.Entries, VerifyReceiptLogOptions{
			Verifier:   verifier,
			Checkpoint: vector.Checkpoint,
			LogID:      vector.LogID,
		})
		if result.Valid != vector.Expected.Valid {
			t.Fatalf("%s: valid = %v, want %v (%s: %s)", vector.Name, result.Valid, vector.Expected.Valid, result.Kind, result.Reason)
		}
		if vector.Expected.Valid {
			if vector.Expected.Size != 0 && result.Size != vector.Expected.Size {
				t.Fatalf("%s: size = %d, want %d", vector.Name, result.Size, vector.Expected.Size)
			}
			if vector.Expected.HeadHash != "" && result.HeadHash != vector.Expected.HeadHash {
				t.Fatalf("%s: headHash = %s, want %s", vector.Name, result.HeadHash, vector.Expected.HeadHash)
			}
		} else {
			seenKinds[vector.Expected.Kind] = true
			if result.Kind != vector.Expected.Kind {
				t.Fatalf("%s: kind = %s, want %s (%s)", vector.Name, result.Kind, vector.Expected.Kind, result.Reason)
			}
			if vector.Expected.Seq != nil && (result.Seq == nil || *result.Seq != *vector.Expected.Seq) {
				t.Fatalf("%s: seq = %v, want %d", vector.Name, result.Seq, *vector.Expected.Seq)
			}
			if result.Reason == "" {
				t.Fatalf("%s: failure has empty reason", vector.Name)
			}
		}
	}
	for _, kind := range []ReceiptLogFailureKind{
		ReceiptLogFailureMalformedEntry, ReceiptLogFailureGapOrReorder, ReceiptLogFailureBrokenLink,
		ReceiptLogFailureModifiedEntry, ReceiptLogFailureReceiptSignature, ReceiptLogFailureTruncated,
		ReceiptLogFailureCheckpointMismatch, ReceiptLogFailureInvalidCheckpoint,
	} {
		if !seenKinds[kind] {
			t.Fatalf("receipt-log vectors do not cover failure kind %s", kind)
		}
	}
}

func TestReceiptLogStoreAndLog(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	store := NewMemoryReceiptLogStore()
	now := time.Date(2026, 12, 18, 12, 0, 0, 0, time.UTC)
	log, err := NewReceiptLog(ReceiptLogOptions{
		Store:    store,
		LogID:    "test-log",
		Verifier: verifier,
		Signer:   signer,
		Now:      func() time.Time { return now },
	})
	if err != nil {
		t.Fatal(err)
	}
	if log.LogID() != "test-log" {
		t.Fatalf("LogID = %s", log.LogID())
	}
	if log.LatestCheckpoint() != nil {
		t.Fatal("new log already has checkpoint")
	}
	head, err := log.Head()
	if err != nil || head.Size != 0 || head.HeadHash != ReceiptLogGenesisHash {
		t.Fatalf("initial head = %+v, %v", head, err)
	}

	for index := 0; index < 3; index++ {
		now = now.Add(time.Second)
		signed := receiptLogTestSignedReceipt(t, signer, index)
		entry, err := log.Append(map[string]any{
			"receipt":   signed.Receipt,
			"signature": signed.Signature,
		})
		if err != nil {
			t.Fatalf("append %d: %v", index, err)
		}
		if entry.Seq != index || entry.AppendedAt != formatLogTimestamp(now) {
			t.Fatalf("entry %d = %+v", index, entry)
		}
	}
	head, err = log.Head()
	if err != nil || head.Size != 3 || head.HeadHash == ReceiptLogGenesisHash {
		t.Fatalf("head after appends = %+v, %v", head, err)
	}
	read, err := log.Read(1, 10)
	if err != nil || len(read) != 2 || read[0].Seq != 1 || read[1].Seq != 2 {
		t.Fatalf("Read(1,10) = %+v, %v", read, err)
	}
	read, err = log.Read(5, 10)
	if err != nil || len(read) != 0 {
		t.Fatalf("Read past end = %+v, %v", read, err)
	}
	if _, err := log.Read(-1, 10); err == nil {
		t.Fatal("negative fromSeq accepted")
	}
	if _, err := log.Read(0, 0); err == nil {
		t.Fatal("zero limit accepted")
	}

	tampered := receiptLogTestSignedReceipt(t, signer, 4)
	tampered.Receipt.Amount = "999999999"
	_, tamperedErr := log.Append(tampered)
	assertTollwayErrorCode(t, tamperedErr, ErrReceiptVerificationFailed)

	checkpoint, err := log.Checkpoint()
	if err != nil {
		t.Fatalf("checkpoint: %v", err)
	}
	if checkpoint.Checkpoint.Size != 3 || checkpoint.Checkpoint.HeadHash != head.HeadHash || checkpoint.Signature.Algorithm != ReceiptAlgorithmEd25519 {
		t.Fatalf("checkpoint = %+v", checkpoint)
	}
	latest := log.LatestCheckpoint()
	if latest == nil || latest.Checkpoint.HeadHash != head.HeadHash {
		t.Fatalf("latest checkpoint = %+v", latest)
	}
	verified := VerifyReceiptLogCheckpoint(checkpoint, verifier, &VerifyReceiptLogCheckpointOptions{LogID: "test-log"})
	if !verified.Valid {
		t.Fatalf("checkpoint did not verify: %s", verified.Reason)
	}
	if wrong := VerifyReceiptLogCheckpoint(checkpoint, verifier, &VerifyReceiptLogCheckpointOptions{LogID: "other-log"}); wrong.Valid {
		t.Fatal("checkpoint verified for wrong log id")
	}

	entries := make([]ReceiptLogEntry, 0, 3)
	for index := 0; index < 3; index++ {
		batch, err := log.Read(index, 1)
		if err != nil {
			t.Fatal(err)
		}
		entries = append(entries, batch[0])
	}
	result := VerifyReceiptLog(entries, VerifyReceiptLogOptions{
		Verifier:   verifier,
		Checkpoint: checkpoint,
		LogID:      "test-log",
	})
	if !result.Valid || result.Size != 3 || result.HeadHash != head.HeadHash {
		t.Fatalf("verify log = %+v", result)
	}

	assertTollwayErrorCode(t, store.Append(entries[2]), ErrReceiptLogConflict)
	if _, err := NewReceiptLog(ReceiptLogOptions{Store: store, LogID: "", Verifier: verifier}); err == nil {
		t.Fatal("empty logId accepted")
	}
	if _, err := NewReceiptLog(ReceiptLogOptions{LogID: "log", Verifier: verifier}); err == nil {
		t.Fatal("nil store accepted")
	}
	if _, err := NewReceiptLog(ReceiptLogOptions{Store: store, LogID: "log"}); err == nil {
		t.Fatal("nil verifier accepted")
	}

	unsigned, err := NewReceiptLog(ReceiptLogOptions{Store: NewMemoryReceiptLogStore(), LogID: "log", Verifier: verifier})
	if err != nil {
		t.Fatal(err)
	}
	_, unsignedCheckpointErr := unsigned.Checkpoint()
	assertTollwayErrorCode(t, unsignedCheckpointErr, ErrInvalidSigningKey)
}

func TestReceiptLogConcurrentAppends(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	log, err := NewReceiptLog(ReceiptLogOptions{
		Store:    NewMemoryReceiptLogStore(),
		LogID:    "concurrent-log",
		Verifier: verifier,
		Signer:   signer,
		Now:      func() time.Time { return time.Date(2026, 12, 18, 12, 0, 0, 0, time.UTC) },
	})
	if err != nil {
		t.Fatal(err)
	}
	const workers = 12
	var wg sync.WaitGroup
	errs := make(chan error, workers)
	for index := 0; index < workers; index++ {
		wg.Add(1)
		go func(index int) {
			defer wg.Done()
			signed := receiptLogTestSignedReceipt(t, signer, index)
			if _, err := log.Append(map[string]any{
				"receipt":   signed.Receipt,
				"signature": signed.Signature,
			}); err != nil {
				errs <- err
			}
		}(index)
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		t.Fatalf("concurrent append: %v", err)
	}
	entries, err := log.Read(0, workers)
	if err != nil {
		t.Fatal(err)
	}
	if len(entries) != workers {
		t.Fatalf("entry count = %d, want %d", len(entries), workers)
	}
	for index, entry := range entries {
		if entry.Seq != index {
			t.Fatalf("entry %d has seq %d", index, entry.Seq)
		}
	}
	result := VerifyReceiptLog(entries, VerifyReceiptLogOptions{Verifier: verifier})
	if !result.Valid || result.Size != workers {
		t.Fatalf("concurrent log verify = %+v", result)
	}
}

func TestReceiptLogFailureKinds(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	entries := receiptLogTestEntries(t, 2)

	malformed := []any{map[string]any{"seq": 0}}
	if result := VerifyReceiptLog(malformed, VerifyReceiptLogOptions{Verifier: verifier}); result.Kind != ReceiptLogFailureMalformedEntry || result.Seq == nil || *result.Seq != 0 {
		t.Fatalf("malformed result = %+v", result)
	}

	reordered := append([]ReceiptLogEntry(nil), entries...)
	reordered[1].Seq = 2
	if result := VerifyReceiptLog(reordered, VerifyReceiptLogOptions{Verifier: verifier}); result.Kind != ReceiptLogFailureGapOrReorder || result.Seq == nil || *result.Seq != 1 {
		t.Fatalf("reordered result = %+v", result)
	}

	broken := append([]ReceiptLogEntry(nil), entries...)
	broken[1].PrevHash = ReceiptLogGenesisHash
	broken[1].EntryHash, _ = ComputeReceiptLogEntryHash(broken[1])
	if result := VerifyReceiptLog(broken, VerifyReceiptLogOptions{Verifier: verifier}); result.Kind != ReceiptLogFailureBrokenLink || result.Seq == nil || *result.Seq != 1 {
		t.Fatalf("broken link result = %+v", result)
	}

	modified := append([]ReceiptLogEntry(nil), entries...)
	modified[0].AppendedAt = "2026-12-18T12:59:59.000Z"
	if result := VerifyReceiptLog(modified, VerifyReceiptLogOptions{Verifier: verifier}); result.Kind != ReceiptLogFailureModifiedEntry || result.Seq == nil || *result.Seq != 0 {
		t.Fatalf("modified result = %+v", result)
	}

	badSignature := append([]ReceiptLogEntry(nil), entries...)
	badSignature[0].Receipt.Receipt.Amount = "999"
	badSignature[0].EntryHash, _ = ComputeReceiptLogEntryHash(badSignature[0])
	badSignature[1].PrevHash = badSignature[0].EntryHash
	badSignature[1].EntryHash, _ = ComputeReceiptLogEntryHash(badSignature[1])
	if result := VerifyReceiptLog(badSignature, VerifyReceiptLogOptions{Verifier: verifier}); result.Kind != ReceiptLogFailureReceiptSignature || result.Seq == nil || *result.Seq != 0 {
		t.Fatalf("receipt signature result = %+v", result)
	}

	checkpoint := receiptLogTestCheckpoint(t, "test-log", entries, signer)
	if result := VerifyReceiptLog(entries[:1], VerifyReceiptLogOptions{Verifier: verifier, Checkpoint: checkpoint, LogID: "test-log"}); result.Kind != ReceiptLogFailureTruncated || result.Seq == nil || *result.Seq != 1 {
		t.Fatalf("truncated result = %+v", result)
	}
	if result := VerifyReceiptLog(entries[:1], VerifyReceiptLogOptions{Verifier: verifier}); !result.Valid || result.Size != 1 {
		t.Fatalf("unanchored tail truncation should verify: %+v", result)
	}

	wrongAnchor := *checkpoint
	wrongAnchor.Checkpoint.HeadHash = ReceiptLogGenesisHash
	wrongCheckpoint, err := SignReceiptLogCheckpoint(wrongAnchor.Checkpoint, signer)
	if err != nil {
		t.Fatal(err)
	}
	if result := VerifyReceiptLog(entries, VerifyReceiptLogOptions{Verifier: verifier, Checkpoint: wrongCheckpoint, LogID: "test-log"}); result.Kind != ReceiptLogFailureCheckpointMismatch || result.Seq == nil || *result.Seq != 1 {
		t.Fatalf("checkpoint mismatch result = %+v", result)
	}

	forged := *checkpoint
	forged.Signature.Value = BytesToBase64URL(make([]byte, 64))
	if result := VerifyReceiptLog(entries, VerifyReceiptLogOptions{Verifier: verifier, Checkpoint: &forged, LogID: "test-log"}); result.Kind != ReceiptLogFailureInvalidCheckpoint {
		t.Fatalf("invalid checkpoint result = %+v", result)
	}
	wrongLogCheckpoint, err := SignReceiptLogCheckpoint(ReceiptLogCheckpoint{
		Type: ReceiptLogCheckpointType, Version: 1, LogID: "other-log", Size: 2,
		HeadHash: entries[1].EntryHash, IssuedAt: "2026-12-18T12:05:00.000Z",
	}, signer)
	if err != nil {
		t.Fatal(err)
	}
	if result := VerifyReceiptLog(entries, VerifyReceiptLogOptions{Verifier: verifier, Checkpoint: wrongLogCheckpoint, LogID: "test-log"}); result.Kind != ReceiptLogFailureInvalidCheckpoint {
		t.Fatalf("wrong log checkpoint result = %+v", result)
	}
}

func TestReceiptLogEmptyAndEdgeValidation(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	empty := VerifyReceiptLog([]ReceiptLogEntry{}, VerifyReceiptLogOptions{Verifier: verifier})
	if !empty.Valid || empty.Size != 0 || empty.HeadHash != ReceiptLogGenesisHash {
		t.Fatalf("empty log = %+v", empty)
	}
	emptyCheckpoint := receiptLogTestCheckpoint(t, "empty-log", nil, signer)
	anchored := VerifyReceiptLog([]ReceiptLogEntry{}, VerifyReceiptLogOptions{
		Verifier: verifier, Checkpoint: emptyCheckpoint, LogID: "empty-log",
	})
	if !anchored.Valid || anchored.Size != 0 {
		t.Fatalf("anchored empty log = %+v", anchored)
	}
	if result := VerifyReceiptLog([]ReceiptLogEntry{}, VerifyReceiptLogOptions{
		Verifier: verifier, Checkpoint: emptyCheckpoint,
	}); !result.Valid || result.Size != 0 {
		t.Fatalf("checkpoint without expected logId check = %+v", result)
	}
	if result := VerifyReceiptLog([]ReceiptLogEntry{}, VerifyReceiptLogOptions{
		Verifier: verifier, Checkpoint: emptyCheckpoint, LogID: "wrong-log",
	}); result.Kind != ReceiptLogFailureInvalidCheckpoint {
		t.Fatalf("checkpoint with wrong expected logId = %+v", result)
	}

	for _, invalid := range []ReceiptLogCheckpoint{
		{Type: "wrong", Version: 1, LogID: "log", Size: 0, HeadHash: ReceiptLogGenesisHash, IssuedAt: "2026-12-18T12:00:00Z"},
		{Type: ReceiptLogCheckpointType, Version: 2, LogID: "log", Size: 0, HeadHash: ReceiptLogGenesisHash, IssuedAt: "2026-12-18T12:00:00Z"},
		{Type: ReceiptLogCheckpointType, Version: 1, LogID: "", Size: 0, HeadHash: ReceiptLogGenesisHash, IssuedAt: "2026-12-18T12:00:00Z"},
		{Type: ReceiptLogCheckpointType, Version: 1, LogID: "log", Size: 0, HeadHash: "bad", IssuedAt: "2026-12-18T12:00:00Z"},
		{Type: ReceiptLogCheckpointType, Version: 1, LogID: "log", Size: 0, HeadHash: ReceiptLogGenesisHash, IssuedAt: "not-a-time"},
	} {
		_, err := SignReceiptLogCheckpoint(invalid, signer)
		assertTollwayErrorCode(t, err, ErrInvalidReceipt)
	}
	_, nilSignerErr := SignReceiptLogCheckpoint(ReceiptLogCheckpoint{
		Type: ReceiptLogCheckpointType, Version: 1, LogID: "log", Size: 0,
		HeadHash: ReceiptLogGenesisHash, IssuedAt: "2026-12-18T12:00:00Z",
	}, nil)
	assertTollwayErrorCode(t, nilSignerErr, ErrInvalidSigningKey)

	if result := VerifyReceiptLog([]ReceiptLogEntry{}, VerifyReceiptLogOptions{Checkpoint: emptyCheckpoint, LogID: "empty-log"}); result.Kind != ReceiptLogFailureInvalidCheckpoint {
		t.Fatalf("checkpoint without verifier = %+v", result)
	}
	if result := VerifyReceiptLogCheckpoint(map[string]any{"checkpoint": "bad"}, verifier, nil); result.Valid || result.Reason == "" {
		t.Fatalf("malformed checkpoint result = %+v", result)
	}
	if result := VerifyReceiptLogCheckpoint(emptyCheckpoint, nil, nil); result.Valid {
		t.Fatal("checkpoint verified with nil verifier")
	}

	if _, err := NewMemoryReceiptLogStore().Read(-1, 1); err == nil {
		t.Fatal("store read negative accepted")
	}
	if _, err := NewMemoryReceiptLogStore().Read(0, 0); err == nil {
		t.Fatal("store read zero limit accepted")
	}
}

func TestReceiptLogExpiryAtAppendTime(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	now := time.Date(2026, 12, 18, 12, 0, 0, 0, time.UTC)
	log, err := NewReceiptLog(ReceiptLogOptions{
		Store: NewMemoryReceiptLogStore(), LogID: "expiry-log", Verifier: verifier, Signer: signer,
		Now: func() time.Time { return now },
	})
	if err != nil {
		t.Fatal(err)
	}
	signed := receiptLogTestSignedReceipt(t, signer, 0)
	entry, err := log.Append(signed)
	if err != nil {
		t.Fatal(err)
	}
	now = time.Date(2026, 12, 20, 12, 0, 0, 0, time.UTC)
	_, expiredErr := log.Append(receiptLogTestSignedReceipt(t, signer, 1))
	assertTollwayErrorCode(t, expiredErr, ErrReceiptVerificationFailed)
	result := VerifyReceiptLog([]ReceiptLogEntry{entry}, VerifyReceiptLogOptions{Verifier: verifier})
	if !result.Valid {
		t.Fatalf("historic entry reverified at original append time: %+v", result)
	}
}

func TestReceiptLogScheduledCheckpoints(t *testing.T) {
	verifier := receiptLogTestVerifier(t)
	signer := receiptLogTestSigner(t)
	now := time.Date(2026, 12, 18, 12, 0, 0, 0, time.UTC)
	if _, err := NewReceiptLog(ReceiptLogOptions{
		Store: NewMemoryReceiptLogStore(), LogID: "log", Verifier: verifier, Signer: signer, CheckpointEvery: -1,
	}); err == nil {
		t.Fatal("negative checkpointEvery accepted")
	}
	if _, err := NewReceiptLog(ReceiptLogOptions{
		Store: NewMemoryReceiptLogStore(), LogID: "log", Verifier: verifier, CheckpointEvery: 1,
	}); err == nil {
		t.Fatal("checkpointEvery without signer accepted")
	}

	var checkpoints []*SignedReceiptLogCheckpoint
	log, err := NewReceiptLog(ReceiptLogOptions{
		Store: NewMemoryReceiptLogStore(), LogID: "log", Verifier: verifier, Signer: signer,
		Now: func() time.Time { return now }, CheckpointEvery: 2,
		OnCheckpoint: func(checkpoint *SignedReceiptLogCheckpoint) error {
			checkpoints = append(checkpoints, checkpoint)
			return nil
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := log.Append(receiptLogTestSignedReceipt(t, signer, 0)); err != nil {
		t.Fatal(err)
	}
	if len(checkpoints) != 0 || log.LatestCheckpoint() != nil {
		t.Fatal("checkpoint signed before interval")
	}
	entry, err := log.Append(receiptLogTestSignedReceipt(t, signer, 1))
	if err != nil {
		t.Fatal(err)
	}
	if len(checkpoints) != 1 || checkpoints[0].Checkpoint.Size != 2 || checkpoints[0].Checkpoint.HeadHash != entry.EntryHash {
		t.Fatalf("scheduled checkpoints = %+v", checkpoints)
	}
	latest := log.LatestCheckpoint()
	if latest == nil || latest.Checkpoint.Size != 2 {
		t.Fatalf("latest checkpoint = %+v", latest)
	}

	var failedSize int
	var failedErr error
	failing, err := NewReceiptLog(ReceiptLogOptions{
		Store: NewMemoryReceiptLogStore(), LogID: "log", Verifier: verifier, Signer: signer,
		Now: func() time.Time { return now }, CheckpointEvery: 1,
		OnCheckpoint: func(*SignedReceiptLogCheckpoint) error {
			return errScheduledCheckpointDelivery
		},
		OnCheckpointError: func(err error, size int) {
			failedErr = err
			failedSize = size
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	entry, err = failing.Append(receiptLogTestSignedReceipt(t, signer, 0))
	if err != nil {
		t.Fatalf("append failed when checkpoint delivery failed: %v", err)
	}
	if failedSize != 1 || failedErr != errScheduledCheckpointDelivery {
		t.Fatalf("onCheckpointError = %v at size %d", failedErr, failedSize)
	}
	if latest := failing.LatestCheckpoint(); latest == nil || latest.Checkpoint.HeadHash != entry.EntryHash {
		t.Fatalf("latest checkpoint after callback failure = %+v", latest)
	}
}

var errScheduledCheckpointDelivery = errors.New("checkpoint delivery failed")

func assertTollwayErrorCode(t *testing.T, err error, want ErrorCode) {
	t.Helper()
	var tollwayErr *TollwayError
	if !errors.As(err, &tollwayErr) {
		t.Fatalf("expected TollwayError %s, got %v", want, err)
	}
	if tollwayErr.Code != want {
		t.Fatalf("error code = %s, want %s (%v)", tollwayErr.Code, want, err)
	}
}
