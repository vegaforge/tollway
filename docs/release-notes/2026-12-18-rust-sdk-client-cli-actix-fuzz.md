---
date: 2026-12-18
feature: Rust SDK paying client, actix gate, tollway CLI and cargo-fuzz targets
scope: feat
packages: []
scenario-impact: none
---

# Rust SDK: client, actix middleware, CLI and fuzz targets

The Rust SDK gains four surfaces from the Wave 12 issue set:

- **Paying HTTP client** (`client` feature, #449): `PaidClient` wraps
  `reqwest::Client`, turns a 402 into a policy-checked payment, retries with
  `PAYMENT-SIGNATURE`, verifies `TOLLWAY-RECEIPT` and its offer binding, and
  returns the paid response. `PaymentMiddleware` exposes the same flow for
  `reqwest-middleware`. Only replayable `Bytes` bodies are paid for.
- **actix-web gate** (`actix` feature, #451): `TollwayGate` middleware reads the
  body once into `web::Bytes`, answers 402 with `PAYMENT-REQUIRED`, and stores
  the verified receipt on the request (`VerifiedReceipt`). Works with a single
  offer or a route table. Example: `sdks/rust/crates/tollway-sdk/examples/actix_charge.rs`.
- **`tollway` CLI** (#453): `verify receipt`, `verify log`, `decode header`,
  `policy check`, `policy simulate`, with `--json`, stable exit codes (0/1/2),
  file or stdin input, and no network unless `--key-set-url`.
- **cargo-fuzz targets** (#454): isolated under `sdks/rust/fuzz/` for header
  decode, challenge parse, receipt parse/verify, key-set parse and policy
  load, seeded from `spec/vectors/`. Nightly-only; the SDK still builds on stable.

Supporting parsers added for the targets and CLI: `canonical` (sorted-key JSON
for signatures), `keyset`, `policy`, `receipt` (Ed25519 verify).

## Changed by the maintainer before merging

The crate did not compile as submitted: the CLI, `client` and `actix` each failed to build, a test failed, and `client` had middleware code behind a feature that does not exist. CI never saw any of it because it builds only the default features. Making it build and pass showed defects that could lose money or let someone in for free:

- **Free pass in the actix gate.** The gate checked a receipt's signature but not that the receipt was for this route, so any signed receipt, for another resource, payee or price, unlocked every route, and could be used again and again. The receipt must now name this resource, payee, asset and network and the route's price, and is single-use. A single-route gate also treated every path as paid and answered 404 for the rest; a path no route names now passes through. (The receipt is a one-time proof, not a lasting credential; see the follow-up issue.)
- **Crash under load.** The gate held a `RefCell` borrow across an `.await`, so a second request arriving meanwhile would panic. It is now borrowed only to start the call.
- **The client never spent.** `PaidClient` read its budget history but never added the payments it made, so the daily budget never applied and it could spend without limit, and two concurrent payments could jointly pass a budget only one fits in. Its clock also returned `1970-01-01T00:00:00Z+<secs>`, so a recorded day could never roll over. A spend ledger now reserves the budget under one lock before signing, releases it only when nothing was sent, and uses the real time.
- **Receipt not checked against the payment.** The client verified a receipt's signature and resource only. It now also requires the payee, asset, amount and network it paid.
- **Weak keys.** Receipts were verified with `verify`, which accepts weak public keys and non-canonical signatures; they now use `verify_strict`.
- **Key-set document unreadable.** `keyId` could not be parsed because the entry lacked `camelCase`; a contributor test failed on it.
- **Key set over plain http.** `--key-set-url` accepted `http://`, so anyone on the path could swap in their own keys and make forged receipts verify. It now requires https, follows only https redirects, times out after 10 seconds and reads at most 1 MiB.
- **Vulnerable dependencies.** actix-web's default features pulled in `cookie` 0.16 (RUSTSEC-2026-0594) and `h2` 0.3 (RUSTSEC-2026-0258, no patched 0.3 release). They are off; an application that serves HTTP/2 enables them on its own dependency. All 233 locked crates are clean in OSV.
- **CI coverage.** `scripts/preflight.sh` now also runs clippy and the tests with `--all-features`.

Still open, and tracked in a follow-up issue: the actix gate admits receipts but does not take payments itself, `PaidClient` follows redirects with the caller's client, `canonical_json` is not RFC 8785 for floats and non-BMP keys, and the fuzz targets have not been run.

