# Tollway Rust SDK

Minimal scaffold for the Rust SDK. It covers the x402 Stellar exact payer, the
MPP charge settler, the MPP channel client, and a SQLite receipt store.

| Module | Purpose | Mirrors |
| --- | --- | --- |
| `x402` | x402 V2 exact-scheme payer, Soroban transfer authorization | `packages/client/src/x402-settler.ts` |
| `mpp_charge` | MPP charge with a SAC transfer credential | `packages/client/src/mpp-charge-settler.ts` |
| `mpp_channel` | Open channels, sign cumulative commitments, close | `packages/client/src/mpp-channel-settler.ts`, `docs/mpp-channels.md` |
| `receipt_store` | Receipt history on SQLite, query by time, payee and resource | `packages/client/src/sqlite-store.ts` |

Status: unverified. The crate has not been built or tested, and XDR encoding of
Soroban authorization entries is left to the caller.

```sh
cargo build
```
