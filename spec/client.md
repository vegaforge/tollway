# Client (Payer) Flow

This document defines the payer-side flow a Tollway client SDK **MUST** implement.

## Challenge parsing

- A client **MUST** parse x402 V2 challenges from `PAYMENT-REQUIRED` and MPP `Payment` challenges from `WWW-Authenticate`, and **MUST** reject malformed x402/MPP terms. ([packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L78), [packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L175), [packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L210))
- For the selected network, a client **MUST** build one offer containing the advertised settlement models and **MUST** reject conflicting x402/MPP terms or unusable channel-only MPP challenges. ([packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L84), [packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L89), [packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L106))
- When the x402 challenge advertises a body-bound resource, the client **MUST** compute the body digest, verify it matches the advertised bound resource, and use the bound resource in the offer before paying. ([packages/client/src/challenge.ts](../packages/client/src/challenge.ts#L138), [packages/client/src/paid-fetch.ts](../packages/client/src/paid-fetch.ts#L87))

## Policy check and budget reservation

- Before paying, the client **MUST** reject offers whose network does not match the client network and offers whose resource/path identity does not match the requested resource. ([packages/client/src/index.ts](../packages/client/src/index.ts#L1125), [packages/client/src/receipt-binding.ts](../packages/client/src/receipt-binding.ts#L79))
- The client **MUST** run structural/allowlist/max-amount offer checks before routing, policy evaluation, or signing. ([packages/client/src/index.ts](../packages/client/src/index.ts#L1132), [packages/client/src/offer-checks.ts](../packages/client/src/offer-checks.ts#L84))
- The client **MUST** evaluate/admit policy (and reserve budget when the policy engine supports reservation) before settlement, and **MUST NOT** treat a denied policy as payable. ([packages/client/src/index.ts](../packages/client/src/index.ts#L925), [packages/client/src/index.ts](../packages/client/src/index.ts#L940), [packages/client/src/index.ts](../packages/client/src/index.ts#L958))
- If approval is required, the client **MUST** obtain approval after policy admission and before settlement; denial/timeout/error **MUST** stop the payment. ([packages/client/src/index.ts](../packages/client/src/index.ts#L976), [packages/client/src/index.ts](../packages/client/src/index.ts#L680))

## Settle and retry with credentials

- A `createPaidFetch` payment **MUST** send the original request once, and only on HTTP 402 parse the challenge and pay through `client.pay()` using the same request exchange. Non-402 responses pass through. ([packages/client/src/paid-fetch.ts](../packages/client/src/paid-fetch.ts#L66), [packages/client/src/paid-fetch.ts](../packages/client/src/paid-fetch.ts#L84), [packages/client/src/paid-fetch.ts](../packages/client/src/paid-fetch.ts#L92))
- The x402 settler **MUST** only sign an option that matches the approved offer's amount/payee/asset constraints and (when configured) allowlists, and **MUST** encode the signed payment with x402 `PAYMENT-SIGNATURE`. ([packages/client/src/x402-settler.ts](../packages/client/src/x402-settler.ts#L118), [packages/client/src/x402-settler.ts](../packages/client/src/x402-settler.ts#L134), [packages/client/src/x402-settler.ts](../packages/client/src/x402-settler.ts#L172), [packages/client/src/x402-settler.ts](../packages/client/src/x402-settler.ts#L306))
- For a refused-but-not-settled signed payment (`retryable-with-fresh-auth`), the client **MAY** retry by getting fresh authorization after re-checking policy/budget; it **MUST NOT** reuse changed offer terms. ([packages/client/src/index.ts](../packages/client/src/index.ts#L777), [packages/client/src/index.ts](../packages/client/src/index.ts#L846), [packages/client/src/index.ts](../packages/client/src/index.ts#L985), [packages/client/src/x402-settler.ts](../packages/client/src/x402-settler.ts#L336))
- For `settlement-in-progress`, the client **MUST** wait within bounds and resend the identical payment proof (never a new authorization). ([packages/client/src/index.ts](../packages/client/src/index.ts#L820), [packages/client/src/retry.ts](../packages/client/src/retry.ts#L13))
- For an ambiguous settlement outcome, the client **MUST NOT** retry with a new authorization and **MUST** surface an ambiguous/outcome-unknown error. ([packages/client/src/index.ts](../packages/client/src/index.ts#L814), [packages/client/src/retry.ts](../packages/client/src/retry.ts#L17))

## Receipt binding

- The client **MUST** read the Tollway receipt from the configured receipt header, accept base64/base64url JSON decoding, and reject missing/malformed/non-receipt values. ([packages/client/src/receipt-header.ts](../packages/client/src/receipt-header.ts#L15), [packages/client/src/receipt-header.ts](../packages/client/src/receipt-header.ts#L22))
- The client **MUST** verify the receipt signature when a verifier is configured and **MUST** use the parsed/verified receipt value. ([packages/client/src/index.ts](../packages/client/src/index.ts#L1506), [packages/core/src/receipt/receipt.ts](../packages/core/src/receipt/receipt.ts#L189))
- Before storing/recording/returning a paid receipt, the client **MUST** bind it to the paid offer: amount, asset, payee, resource, network, model, settlement kind for model, payer (when known), and `issuedAt` skew. ([packages/client/src/index.ts](../packages/client/src/index.ts#L1045), [packages/client/src/receipt-binding.ts](../packages/client/src/receipt-binding.ts#L35), [packages/client/src/receipt-binding.ts](../packages/client/src/receipt-binding.ts#L108))

## Open questions

- The public client retry API currently exposes retry behavior in code (`RetryOptions`) but the wire-spec-level retry contract is only partially normative here; align with #395 and a future client conformance vector issue if needed.
- `createPaidFetch` currently buffers request bodies (and rejects stream bodies on 402). This is implementation behavior, not a wire requirement; no separate issue created.
