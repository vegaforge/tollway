// Package reconcile walks on-chain state and emits drift reports.
// See docs/NOTES_468_477.md for the design brief.
package reconcile

import (
	"context"
	"fmt"
)

// DriftKind names a specific kind of mismatch between a receipt and
// the on-chain ledger / channel state.
type DriftKind string

const (
	KindMissingReceipt DriftKind = "missing_receipt"
	KindExtraReceipt   DriftKind = "extra_receipt"
	KindAmountMismatch DriftKind = "amount_mismatch"
	KindNonceMismatch  DriftKind = "nonce_mismatch"
	KindOrderViolation DriftKind = "order_violation"
)

// DriftReport is one row of output from a reconciliation pass.
type DriftReport struct {
	ReceiptID string
	Expected  string
	Observed  string
	Kind      DriftKind
}

// TxReader streams tx hashes + payment amounts out of Stellar
// (Horizon or soroban-rpc behind the scenes).
type TxReader interface {
	StreamPayments(ctx context.Context, since uint32) (<-chan Payment, <-chan error)
}

// ChannelReader walks on-chain channel state.
type ChannelReader interface {
	Walk(ctx context.Context, channelIDs []string) (<-chan ChannelSnapshot, <-chan error)
}

// Payment is one observed on-chain payment.
type Payment struct {
	TxHash string
	Asset  string
	Amount string
	Memo   string
}

// ChannelSnapshot is the on-chain view of a channel at a point in time.
type ChannelSnapshot struct {
	ID         string
	Cumulative string
	Nonce      uint64
	ClosedAt   uint32
}

// Receipt is the SDK's local record of a receipt the server issued.
// This package reconciles that record against the on-chain truth.
type Receipt struct {
	ID         string
	ChannelID  string
	Asset      string
	Amount     string
	Cumulative string
	Nonce      uint64
}

// Reconcile walks the receipts against the chain state and sends one
// DriftReport per mismatch to out.
func Reconcile(ctx context.Context, receipts []Receipt, snaps []ChannelSnapshot, out chan<- DriftReport) error {
	byChannel := map[string]ChannelSnapshot{}
	for _, s := range snaps {
		byChannel[s.ID] = s
	}
	seen := map[string]bool{}
	for _, r := range receipts {
		seen[r.ID] = true
		snap, ok := byChannel[r.ChannelID]
		if !ok {
			out <- DriftReport{ReceiptID: r.ID, Kind: KindExtraReceipt, Expected: "", Observed: r.ChannelID}
			continue
		}
		if r.Cumulative != snap.Cumulative {
			out <- DriftReport{ReceiptID: r.ID, Kind: KindAmountMismatch, Expected: snap.Cumulative, Observed: r.Cumulative}
		}
		if r.Nonce > snap.Nonce {
			out <- DriftReport{ReceiptID: r.ID, Kind: KindNonceMismatch, Expected: fmt.Sprintf("<=%d", snap.Nonce), Observed: fmt.Sprintf("%d", r.Nonce)}
		}
	}
	return nil
}
