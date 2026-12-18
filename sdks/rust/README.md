# Tollway Rust SDK

An early crate for the Rust SDK. It builds, passes `clippy -D warnings` and 25
behaviour tests, and it does **not** pay a real service yet.

| Module | Purpose | Mirrors |
| --- | --- | --- |
| `x402` | Reads a `PAYMENT-REQUIRED` header, picks the requirement that matches the approved offer, and signs a caller-supplied authorization preimage | `packages/client/src/x402-settler.ts` |
| `mpp_charge` | Parses an MPP `Payment` charge challenge, checks it against the approved offer, and signs a caller-supplied preimage | `packages/client/src/mpp-charge-settler.ts` |
| `mpp_channel` | Tracks a channel's cumulative total and signs monotonic commitments | `packages/client/src/mpp-channel-settler.ts`, `docs/mpp-channels.md` |
| `receipt_store` | Receipt history on SQLite: query by time, payee, asset, model and resource, with keyset cursors | `packages/client/src/sqlite-store.ts` |

## What is checked, and what is not

Before anything is signed, the requirement or challenge must match the approved
offer's asset, payee, network and maximum amount, and a channel voucher must
rise by exactly the increment and stay within the deposit. The receipt store
only accepts a signed receipt (`{ "receipt": body, "signature": ... }`) and
binds every query value.

What is not built yet, so this crate cannot be used against a live service:

- **Soroban authorization.** The caller builds the XDR preimage; the crate does
  not. The x402 `exact` payload and the MPP charge credential built here are not
  the formats `@x402/stellar` and `@stellar/mpp` send, so a real facilitator or
  gate will not accept them.
- **No HTTP client.** Nothing sends a request, retries, or reads a response.
- **No receipt verification.** The store does not check a receipt's signature
  before inserting it.
- **No strkey encoding.** Account and contract ids are passed as strings and
  not validated.
- **No conformance vectors.** `spec/vectors` is not read yet.

## Develop

```sh
./scripts/preflight.sh          # fmt, clippy, tests, release build
./scripts/preflight.sh --fast   # without the release build
```

The toolchain is pinned in `rust-toolchain.toml` at the repository root, and
`Cargo.lock` is committed; the gates build with `--locked`.
