# HTTP Transport

## x402

A server that offers x402 **MUST** respond to an unpaid request with HTTP `402` and a `PAYMENT-REQUIRED` header containing an x402 V2 `PaymentRequired`. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2195), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2201))

Header names:

| Header | Direction | Purpose |
| --- | --- | --- |
| `PAYMENT-REQUIRED` | response (402) | x402 V2 payment requirements |
| `PAYMENT-SIGNATURE` | request | signed x402 payment |
| `PAYMENT-RESPONSE` | response (settled) | x402 `SettleResponse` JSON |
| `TOLLWAY-RECEIPT` | response (settled) | signed Tollway receipt |
| `TOLLWAY-QUOTE` | response (402) / request | signed dynamic-price quote |
| `TOLLWAY-CHANNEL` | request | one-way channel contract id for `mpp-channel` |
| `WWW-Authenticate` | response (402) | MPP `Payment` challenge |
| `Authorization` | request | MPP `Payment` credential |

Header names **MUST** be matched case-insensitively. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L62))

## Encoding

- x402 `PAYMENT-REQUIRED`, `PAYMENT-SIGNATURE`, and `PAYMENT-RESPONSE` values **MUST** use the standard base64 JSON encoding defined by `@x402/core/http` (standard alphabet, not base64url). ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L39), [packages/server/src/headers.ts](../packages/server/src/headers.ts#L46), [packages/server/src/headers.test.ts](../packages/server/src/headers.test.ts#L25))
- Tollway-owned `TOLLWAY-RECEIPT` and `TOLLWAY-QUOTE` values **MUST** be encoded as JSON then base64url. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L52))
- Decoders of Tollway-owned receipt values **MUST** accept both base64 and base64url alphabets for receipt compatibility. ([packages/client/src/receipt-header.ts](../packages/client/src/receipt-header.ts#L35), [packages/core/src/encoding.ts](../packages/core/src/encoding.ts#L18))

`decodeHeader` **MUST** throw on invalid encoded JSON. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L57))

## MPP

MPP credentials are carried as an HTTP `Authorization` header with the `Payment` scheme:

```http
Authorization: Payment <credential>
```

A parser **MUST** extract the first comma-delimited scheme token matching `Payment <token>` case-insensitively for the scheme name, and **MUST** ignore other schemes. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L80))

MPP challenges use `WWW-Authenticate: Payment ...` as emitted by the MPP server SDK; Tollway servers include MPP challenges alongside x402 where configured. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2238), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2245))

When a channel challenge is requested, `TOLLWAY-CHANNEL` carries the raw
channel contract id, not base64-encoded JSON. The gate trims surrounding
whitespace before passing it to the MPP channel handler. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2348), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2353))

When both MPP charge and channel challenges are present, Tollway combines the
`WWW-Authenticate` challenges with a comma separator, as permitted by HTTP.
([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2361))

## Repeated headers

When a header appears multiple times or as an array, readers **MUST** use the first value for Tollway/x402 header lookup. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L62))

## Open questions

- The exact canonical behavior for repeated `Authorization` values containing multiple `Payment` credentials is not fully specified beyond "first matching Payment scheme token"; current implementation selects the first matching token after comma split/trim. ([packages/server/src/headers.ts](../packages/server/src/headers.ts#L87))
