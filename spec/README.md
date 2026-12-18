# Tollway Wire Specification

Version: `0.1.0` (see [VERSION](./VERSION))

This directory defines the language-neutral wire contract a Tollway SDK must implement. It covers what a server SDK emits and verifies, and what a client SDK sends, for x402 and MPP payments on Stellar.

## Scope

- HTTP challenge, payment, and receipt headers.
- Offer shape, selection, and `offerHash`.
- Receipt v1/v2 structure, signing input, signatures, key sets, and verification.
- Gate behavior (status/error codes, bindings, idempotency).
- Client payer flow.

Out of scope: Stellar contract internals, on-chain channel contract ABI, and SDK-specific ergonomics.

## Normative keywords

The keywords "MUST", "MUST NOT", "SHOULD", "SHOULD NOT", and "MAY" follow RFC 2119 semantics.

## Versioning

`spec/VERSION` is the spec version. An SDK states the spec version it implements. Backward-incompatible wire changes bump this version and are recorded in release notes/ADRs.

## Documents

- [http.md](./http.md) - HTTP headers and challenge transport.
- [offer.md](./offer.md) - offers and `offerHash`.
- [receipt.md](./receipt.md) - receipt format and verification.
- [gate.md](./gate.md) - server gate behavior.
- [client.md](./client.md) - client payer flow.
- [errors.md](./errors.md) - error catalog anchor (#395).

## Conformance

- [vectors/](./vectors/) contains generated conformance vectors (see #392).
- [interop.md](./interop.md) defines the cross-SDK interop command contract.
