# Receipts

## Versions

- `v1` receipt body contains: `version` (1), `id`, `payer`, `payee`, `amount` (integer string), `asset`, `resource`, `model`, `settlement`, `network`, `issuedAt`. ([packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L42), [packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L60))
- `v2` receipt body adds `offerHash`, `method`, and optional `expiresAt` (must be strictly after `issuedAt` when present). ([packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L91), [packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L107))
- The receipt body schema is a strict discriminated union on `version`; unknown fields/unknown versions are invalid. ([packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L14), [packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L130))
- Settlement reference kind **MUST** match model: `x402`/`mpp-charge` use `transaction` (`txHash`), `mpp-channel` uses `channel-commitment` (`channelId`, `sequence`). ([packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L21), [packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L36), [packages/core/src/receipt/schema.ts](../packages/core/src/receipt/schema.ts#L66))

## Signing input

- The signing input **MUST** be the UTF-8 bytes of RFC 8785 canonical JSON (JCS) of the receipt body (without `signature`). ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L142), [packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L156), [packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L164))
- Canonicalization **MUST** sort object keys by UTF-16 code unit order and reject invalid JSON values (including non-finite numbers, `bigint`, `undefined`, functions/symbols, and non-plain objects). ([packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L58), [packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L83), [packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L127))
- Signers/verifiers **MUST** sign/verify the canonical bytes of the parsed receipt body, not caller-supplied mutated objects. ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L146), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L189), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L206))

## Algorithms and encodings

- Known receipt signature algorithm names are `Ed25519`, `EdDSA`, and `ES256`; unknown algorithms are not accepted. ([packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L17), [packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L23))
- `Ed25519` signatures are base64url raw signature bytes (Ed25519/EdDSA verification path). ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L153), [packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L99), [packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L127))
- `ES256` signatures **MUST** be base64url IEEE P1363 `r || s` (64 bytes for P-256) and verifiers **MUST** reject non-canonical high-`s` signatures. ([packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L12), [packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L67), [packages/core/src/receipt/algorithms.ts](../packages/core/src/receipt/algorithms.ts#L139), [packages/core/src/receipt/ecdsa.test.ts](../packages/core/src/receipt/ecdsa.test.ts#L115))

## Key sets and verification

- Verification **MUST** use an explicit trusted verifier/key set; unknown key ids or algorithms **MUST** be rejected. ([packages/core/src/receipt/signer.ts](../packages/core/src/receipt/signer.ts#L34), [packages/core/src/receipt/key-set.ts](../packages/core/src/receipt/key-set.ts#L117), [packages/core/src/receipt/key-set.ts](../packages/core/src/receipt/key-set.ts#L171))
- A verifier **MUST** parse/validate the signed receipt shape, decode the base64url signature, verify canonical-body bytes against the resolved trusted key, and for v2 receipts with `expiresAt` fail when `now >= expiresAt`. ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L189), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L206), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L221))
- Verifier exceptions **MUST** be surfaced as invalid verification results (no throw on malformed external receipt input). ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L241))

## Open questions

- `docs/receipt-format.md` and key-set JSON examples should be cross-checked against the final spec terminology for `Ed25519` vs `EdDSA` naming in wire vs key-set contexts (current code accepts/normalizes as implemented). Track with the error-catalog/docs follow-up (#395).
- Receipt v2 binding is currently enforced in server/client logic (and core hash/sign/verify primitives), but a dedicated public "verify receipt against expected offer/request" helper is not specified as a wire API here. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1576), [packages/client/src/receipt-binding.ts](../packages/client/src/receipt-binding.ts#L108)) Tracked in [#521](https://github.com/vegaforge/tollway/issues/521).
