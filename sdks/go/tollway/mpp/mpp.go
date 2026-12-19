// Package mpp is the Go MPP (Multi-Party Payment) channel client.
// It mirrors the TS @tollway/mpp surface.
package mpp

import (
	"crypto/ed25519"
	"encoding/binary"
	"errors"
	"time"
)

// OpenParams names the two parties, the asset and the initial funding.
type OpenParams struct {
	LocalKey    ed25519.PrivateKey
	RemoteKey   ed25519.PublicKey
	Asset       string
	Capacity    string
	DisputeSecs uint32
}

// Channel is the long-lived state of an open channel.
type Channel struct {
	ID            string
	Asset         string
	Capacity      string
	Cumulative    string
	Nonce         uint64
	Direction     Direction
	LocalKey      ed25519.PrivateKey
	RemoteKey     ed25519.PublicKey
	DisputeWindow time.Duration
}

// Direction records who owes whom in the latest commitment.
type Direction uint8

const (
	LocalPays Direction = iota
	RemotePays
)

// Commitment is a signed cumulative statement of the channel's balance.
type Commitment struct {
	ChannelID  string
	Nonce      uint64
	Cumulative string
	Direction  Direction
	LocalSig   []byte
	RemoteSig  []byte
}

// OpenChannel bootstraps a channel. The on-chain tx is the caller's
// responsibility; this returns the off-chain state.
func OpenChannel(p OpenParams) (*Channel, error) {
	if len(p.LocalKey) != ed25519.PrivateKeySize {
		return nil, errors.New("mpp: invalid local key")
	}
	if len(p.RemoteKey) != ed25519.PublicKeySize {
		return nil, errors.New("mpp: invalid remote key")
	}
	if p.Capacity == "" {
		return nil, errors.New("mpp: capacity required")
	}
	return &Channel{
		Asset:         p.Asset,
		Capacity:      p.Capacity,
		Cumulative:    "0",
		Direction:     LocalPays,
		LocalKey:      p.LocalKey,
		RemoteKey:     p.RemoteKey,
		DisputeWindow: time.Duration(p.DisputeSecs) * time.Second,
	}, nil
}

// SignCommitment produces the canonical payload and ed25519-signs it.
// The TS SDK produces the same bytes; test vectors live under
// sdks/tests/vectors/mpp/.
func (c *Channel) SignCommitment(next *Commitment) ([]byte, error) {
	payload := canonicalCommitment(c.ID, next.Nonce, next.Cumulative, next.Direction)
	return ed25519.Sign(c.LocalKey, payload), nil
}

// VerifyCounterparty checks the remote signature over the same payload.
func (c *Channel) VerifyCounterparty(cmt *Commitment) bool {
	payload := canonicalCommitment(c.ID, cmt.Nonce, cmt.Cumulative, cmt.Direction)
	return ed25519.Verify(c.RemoteKey, payload, cmt.RemoteSig)
}

// Close returns the final state ready to submit on-chain.
func (c *Channel) Close() *Commitment {
	return &Commitment{
		ChannelID:  c.ID,
		Nonce:      c.Nonce,
		Cumulative: c.Cumulative,
		Direction:  c.Direction,
	}
}

func canonicalCommitment(id string, nonce uint64, cumulative string, dir Direction) []byte {
	out := make([]byte, 0, 1+8+len(cumulative)+len(id)+1)
	out = append(out, byte(dir))
	var n [8]byte
	binary.BigEndian.PutUint64(n[:], nonce)
	out = append(out, n[:]...)
	out = append(out, []byte(id)...)
	out = append(out, 0)
	out = append(out, []byte(cumulative)...)
	return out
}
