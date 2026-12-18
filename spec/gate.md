# Gate (Server) Behavior

This document defines the server gate behavior a Tollway server SDK **MUST** match.

## Challenge

- An unpaid request **MUST** return HTTP `402` with an x402 V2 `PAYMENT-REQUIRED` header and the same `PaymentRequired` JSON body. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2195), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2201), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2251))
- The 402 challenge **MUST** declare the `payment-identifier` extension (required only when configured). ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2225), [packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L23))
- When a route accepts `mpp-charge` and the handler can build a challenge, the 402 **MUST** include MPP `WWW-Authenticate: Payment ...` challenge headers alongside the x402 headers, while omitting MPP body-describing headers. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2238), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2245))

## Request handling and status/error mapping

- A body-bound route **MUST** validate/read the body before payment decode/settlement; unsupported `Content-Encoding`, unacceptable content type, declared/actual oversize, or missing adapter body produce the mapped rejection. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2745), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2792), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2275), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2327))
- A malformed `PAYMENT-SIGNATURE` (not valid x402 V2 payload), unsupported `x402Version`, MPP credential in `PAYMENT-SIGNATURE`, malformed payment-identifier extension/id, or MPP payment where MPP is not configured/acceptable **MUST** be rejected as `payment-malformed` (400). ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2687), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2817), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2833), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2923), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L3048))
- A payment whose `accepted` terms do not exactly match one advertised option **MUST** be rejected as `payment-invalid` (402) with a fresh challenge. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2968), [packages/server/src/payment-options.ts](../packages/server/src/payment-options.ts#L141))
- A valid-looking payment that fails local pre-validation **MUST** be rejected as `payment-invalid` (402) with upstream/local reason and fresh challenge; pre-validation runs after replay lookup and before `/verify`. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1359), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2778), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L3036))
- Facilitator `/verify` refusal **MUST** be rejected as `payment-invalid` (402) with the upstream reason and a fresh challenge. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1386))
- A `/verify` nonce different from the handler-derived idempotency key **MUST** be rejected as `facilitator-invalid-response` (500). ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1399))
- Facilitator unavailability/timeout **MUST** map to `facilitator-unavailable` (503) with `Retry-After`. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1365), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L194), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L97))
- An in-flight duplicate for the same settlement key **MUST** wait for the in-flight result and not start a second settlement. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1418), [packages/server/src/gate.test.ts](../packages/server/src/gate.test.ts#L887))
- A settlement rejected by the handler as `invalid` **MUST** map to `payment-invalid`; `conflict` to `settlement-in-progress`; `unavailable` to `facilitator-unavailable`; unknown settlement outcome to `settlement-unknown`; and other settle failures to `settlement-failed`. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2382), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2392), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2401))
- Gate rejections **MUST** use the shared code/status/header table and JSON body shape `{ error: { code, message, upstreamReason? } }`. ([packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L80), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L138), [packages/server/src/gate-errors.ts](../packages/server/src/gate-errors.ts#L159))

## Settlement cache binding

- The settlement cache key **MUST** be `<model>:<nonce>` derived from the handler/facilitator idempotency key. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1335), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1408))
- A cached or archived replay **MUST** only be returned when the stored receipt binding matches the requested offer binding for model, network, resource, amount, asset, and payee. A mismatch **MUST** be rejected as `offer-mismatch` (409). ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1112), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1123), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1589), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L927), [packages/server/src/gate.test.ts](../packages/server/src/gate.test.ts#L807))
- A v2 receipt replay **MUST** also match the request method and the recomputed `offerHash` for the offered terms. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1597), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L116))

## Method binding

- The request method **MUST** be normalized to uppercase for settlement recording and comparison. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2761))
- A settlement entry **MUST** record the HTTP method and a replay **MUST NOT** be returned for a different method; different-method reuse **MUST** be rejected as `offer-mismatch`. ([packages/server/src/cache.ts](../packages/server/src/cache.ts#L53), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1589), [packages/server/src/gate.test.ts](../packages/server/src/gate.test.ts#L1158))
- A legacy cache entry with no method **MUST NOT** be replayed. ([packages/server/src/cache.ts](../packages/server/src/cache.ts#L221), [packages/server/src/gate.test.ts](../packages/server/src/gate.test.ts#L1191))

## Body binding

- A route configured with `bindBody` **MUST** reject compressed bodies (`Content-Encoding` other than identity/empty) as `body-not-supported`. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2281))
- A route configured with `bindBody` **MUST** enforce `contentTypes` (media type without parameters) and `maxBytes` (declared and actual) and reject with `body-not-supported`/`body-too-large` as applicable. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2293), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2303), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2318), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2327))
- When body binding is configured, the bound resource identity **MUST** be `<resource>#body-sha256=<base64url SHA-256(body bytes)>` and used as the offer/resource for challenge, verification, and receipt binding. ([packages/core/src/body-binding.ts](../packages/core/src/body-binding.ts#L17), [packages/core/src/body-binding.ts](../packages/core/src/body-binding.ts#L26), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2792), [packages/server/src/body-binding.test.ts](../packages/server/src/body-binding.test.ts#L127))

## Idempotency and `payment-identifier`

- The gate **MUST** answer a previously settled known nonce from cache/archive before re-verifying it, while still applying offer/method binding checks. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L1326))
- For x402 payments, a valid `payment-identifier` extension **MUST** add a second settlement key scoped as `<model>:payment-id:<payer>:<id>` after `/verify` returns the payer; both keys map to the same settlement. ([packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L43), [packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L69), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1408), [packages/server/src/gate-payment-identifier.test.ts](../packages/server/src/gate-payment-identifier.test.ts#L178))
- When `paymentIdentifier.required` is true, a payment missing the id **MUST** be rejected as `payment-malformed`; malformed extension/schema/id **MUST** also be rejected as `payment-malformed`. ([packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L43), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2833), [packages/server/src/gate-payment-identifier.test.ts](../packages/server/src/gate-payment-identifier.test.ts#L291))
- The `payment-identifier` schema supplied by the client **MUST NOT** be trusted for validation; validation uses the extension's fixed rules. ([packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L34), [packages/server/src/payment-identifier.ts](../packages/server/src/payment-identifier.ts#L56))

## Open questions

- The spec does not currently define two-phase settlement (`gate.authorize` / after-handler settle) wire behavior beyond existing error codes; current behavior is implementation-defined in [packages/server/src/gate.ts](../packages/server/src/gate.ts#L1237). Tracked in [#520](https://github.com/vegaforge/tollway/issues/520).
- MPP channel on-chain acceptance/refusal reasons are surfaced as channel-specific codes in messages/upstream reasons but are not fully enumerated here; see [spec/errors.md](./errors.md) and [docs/mpp-channels.md](../docs/mpp-channels.md).
