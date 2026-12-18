# Offers

## Offer

An offer describes what the payer must pay for a resource.

The server-side x402 offer source fields are: `resource`, `amount` (integer string, smallest unit), `asset`, `payTo`, `network`, `models`, and optional `mppSessionSupported`, `facilitatorUrl`, `quote`. ([packages/core/src/types.ts](../packages/core/src/types.ts#L27))

For x402 requirements, the wire `amount` **MUST** be an integer string and `maxTimeoutSeconds` **MUST** be a positive integer; defaults apply when omitted. ([packages/server/src/facilitator.ts](../packages/server/src/facilitator.ts#L180), [packages/server/src/facilitator.ts](../packages/server/src/facilitator.ts#L194), [packages/server/src/facilitator.ts](../packages/server/src/facilitator.ts#L151))

## Multi-option offers

- A 402 challenge **MAY** contain multiple x402 `accepts` options in the service's preference order. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2201), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2214))
- The payer's `accepted` choice **MUST** be matched exactly against one advertised option by `scheme`, `network`, `asset`, `payTo`, `amount`, and `maxTimeoutSeconds`; unknown/no-match is refused. ([packages/server/src/payment-options.ts](../packages/server/src/payment-options.ts#L119), [packages/server/src/payment-options.ts](../packages/server/src/payment-options.ts#L141), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2960), [packages/server/src/gate-payment-options.test.ts](../packages/server/src/gate-payment-options.test.ts#L122))
- The server **MUST NOT** take settlement terms from `accepted`; it uses the matched advertised option's own offer/requirements. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2956), [packages/server/src/gate.ts](../packages/server/src/gate.ts#L2978))
- A client parsing a 402 **MUST** select a compatible x402 Stellar `exact` option for its network and reject mismatches/conflicts. ([packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L175), [packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L198))

For selection policy and examples, see [docs/payment-options.md](../docs/payment-options.md).

## `offerHash`

`offerHash` binds a v2 receipt to the exact offered terms.

Computation (current implementation):

1. Build a JSON object with fields: `resource`, `amount`, `asset`, `payTo`, `network`, `models` (in the same order), and include `mppSessionSupported`, `facilitatorUrl`, `quote` only when present. ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L116))
2. Canonicalize with RFC 8785 (JCS). ([packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L156), [packages/core/src/receipt/canonical.ts](../packages/core/src/receipt/canonical.ts#L164))
3. SHA-256 digest the UTF-8 bytes of canonical JSON. ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L132))
4. Encode digest as base64url (no padding). ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L134), [packages/core/src/encoding.ts](../packages/core/src/encoding.ts#L10))

## Open questions

- Older draft text described `offerHash` as hashing only `scheme/network/maxAmountRequired/resource/asset/payTo[/description]`; current implementation hashes Tollway `PaymentOffer` fields listed above (including `models` order and optional routing/quote metadata). This spec documents current behavior; reconcile naming/shape with #395 or a follow-up spec issue. ([packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L116))
- `description`/`mimeType` are present in x402 challenge resource metadata but are not part of `offerHash` in current code. ([packages/server/src/gate.ts](../packages/server/src/gate.ts#L2205), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L116))
