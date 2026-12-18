# Conformance vectors

These JSON files are the language-neutral conformance suite for Tollway
clients and servers. They are generated from the built TypeScript packages by
`scripts/spec/generate-vectors.ts`, so the TypeScript implementation is the
source of truth.

| File | Covers |
| --- | --- |
| [headers.json](./headers.json) | x402 header codecs, Tollway header encoding, base64 alphabets, case-insensitive lookup and MPP credentials |
| [offers.json](./offers.json) | `hashOffer` for single and multi-option offers |
| [receipts.json](./receipts.json) | receipt v1/v2, valid and rejected signatures, tampering, unknown versions and ES256 high-`s` |
| [canonical-and-ed25519.json](./canonical-and-ed25519.json) | RFC 8785 canonicalization and published Ed25519/ES256 test vectors |

## Generate and check

From the repository root:

```bash
pnpm --filter "@vegaforge/tollway-core" --filter "@vegaforge/tollway-server" build
node --experimental-strip-types scripts/spec/generate-vectors.ts
node --experimental-strip-types scripts/spec/generate-vectors.ts --check
```

The first command writes deterministic JSON: fixed ids and timestamps, sorted
keys and a trailing newline. `--check` regenerates in memory and fails when a
checked-in file differs. CI runs the same check, after building the packages
the generator imports. Node 22 is required for type stripping.

## Run a vector

Each file has `schemaVersion`, `generatedBy` and a `vectors` array. Every
vector has:

- `name`: a stable identifier; keep it when adding cases.
- `input`: the value to encode, hash, sign or verify. Key material is always a
  published test key; never generate random keys.
- `expected`: the decoded value, header, `offerHash`, parsed receipt, or the
  verifier's `valid` flag and `reason`. Decoder rejection vectors use
  `throws: true` because the current header codecs expose no stable error codes.
- `why`: one line explaining the invariant the case locks down.

An SDK loads the JSON files directly. For a header vector, call the matching
codec on `input.value` and compare the header with `expected.header`, or decode
`input.header`/`input.value` and compare with `expected.decoded`. For an offer,
call `hashOffer(input)` and compare with `expected.offerHash`. For a receipt,
rebuild the verifier from `input.keys`, call `verifyReceipt(input.signed,
verifier, { now: Date.parse(input.now) })`, and compare its result with
`expected`. Receipt reasons are descriptive strings, not stable cross-language
error codes; see [errors.md](../errors.md) and #395. For a decoder rejection,
assert that decoding the supplied input throws.

`canonical-and-ed25519.json` keeps its original hand-maintained shape. Its
vectors are exercised by `packages/core/src/receipt/vectors.test.ts`; parse
`canonicalJson` rather than comparing the file's escaping.
