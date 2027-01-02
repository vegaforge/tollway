---
date: 2027-01-02
feature: Strict Python key-set validation, Ed25519Verifier key checks, and canonical Tollway header decoding
scope: fix
packages: []
scenario-impact: none
---

# Strict Python key-set validation and canonical header decoding

Hardened the Python SDK receipt verification and header decoding paths (#628):

- `KeySetVerifier` now strictly validates key-set documents at construction against the same schema rules as `@vegaforge/tollway-core` (`packages/core/src/receipt/key-set.ts`): discriminated `status` objects (`active`, `retired` with `retiredAt`, `revoked` with optional `revokedAt`), `kty`/`crv`/`alg` agreement, fixed-length base64url key coordinates and curve/key import checks, unique non-empty `kid`, optional `use: "sig"`, valid `issuedAt`/`expiresAt` timestamps, and strict rejection of unknown members. Any invalid document fails eagerly with `TollwayError("invalid-key-set", ...)`, and `check()` fails closed instead of defaulting unknown statuses to `active`.
- `Ed25519Verifier` validates every configured public key at construction and raises `TollwayError("invalid-signing-key", ...)` instead of silently storing empty bytes on malformed configuration.
- `decode_header` now rejects characters outside the base64/base64url alphabet, mixed alphabets, non-canonical padding, and non-zero trailing pad bits, backed by shared malformed-header conformance vectors in `spec/vectors/headers.json`.
