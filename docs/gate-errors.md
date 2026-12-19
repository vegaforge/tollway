# Gate error codes

Every rejection the gate returns carries a stable `code` (#161). Clients branch
on the code; the `message` is for people and may change between releases. All
four adapters (Express, Fastify, Hono, Next, including the Next proxy) render a
rejection with `renderGateRejection` from `@vegaforge/tollway-server`, so the
status, headers and body are identical in every framework.

## Body

```json
{
  "error": {
    "code": "payment-invalid",
    "message": "the payment was refused",
    "upstreamReason": "invalid_exact_stellar_payload_wrong_amount"
  }
}
```

- `code` is one of the codes below. It is never a facilitator's own string.
- `message` is a human-readable explanation.
- `upstreamReason` is present only when the facilitator, the MPP handler or
  the local pre-validator gave a reason of its own. It is passed through as
  received, for logs and debugging. Its vocabulary is upstream's (for x402 on
  Stellar, the `invalidReason` names of `@x402/stellar`), so do not build
  client logic on it.

## Codes

"Retry the same payment" says whether sending the identical signed payment
again is safe and may succeed. Where it is "no", the agent pays the fresh
challenge, fixes its request, or stops.

<!-- BEGIN GENERATED GATE ERROR TABLE -->
| Code | Status | Retry the same payment | Headers | Meaning |
| ---- | ------ | ---------------------- | ------- | ------- |
| `body-too-large` | 413 | no |  | The request body exceeded the route bind limit. |
| `facilitator-unavailable` | 503 | yes, after `Retry-After` | `retry-after` | The facilitator could not be reached or did not answer /verify in time. |
| `facilitator-invalid-response` | 500 | no |  | The facilitator answered /verify with something the gate cannot trust. |
| `payment-malformed` | 400 | no |  | PAYMENT-SIGNATURE is not a readable x402 V2 payment, or a required payment identifier is missing or malformed. |
| `payment-invalid` | 402 | no | `payment-required` | The payment was refused by local validation, the facilitator or the MPP handler. |
| `service-policy:not-allowed` | 403 | no |  | The service policy does not serve this payer. |
| `service-policy:rate-limited` | 429 | yes, after `Retry-After` | `retry-after` | The payer made too many requests in the current policy window. |
| `service-policy:spend-exceeded` | 429 | yes, after `Retry-After` | `retry-after` | The payer would exceed its spend cap in the current policy window. |
| `offer-mismatch` | 409 | no |  | The payment already settled for another offer, route or method. |
| `settlement-in-progress` | 409 | yes, after `Retry-After` | `retry-after` | Another request is settling the same payment right now. |
| `settlement-failed` | 502 | no |  | The facilitator refused to settle the payment. |
| `settlement-unknown` | 503 | yes, after `Retry-After` | `retry-after` | /settle may or may not have landed, so the payment is held until the outcome is known. |
| `price-unavailable` | 500 | no |  | The route price function failed or returned an invalid price. |
| `handler-not-configured` | 500 | no |  | The gate is missing a handler or is not ready to take payments. |
| `model-not-supported` | 501 | no |  | The router chose a settlement model this gate does not implement. |
| `work-failed` | 424 | yes |  | Paid work failed after verification, before settlement. |
| `payment-not-settled` | 503 | yes, after `Retry-After` | `retry-after` | Two-phase settlement verified the payment but deliberately did not settle it. |
| `handler-timeout` | 504 | no |  | The route outlived the payment validity window. |
| `response-too-large` | 500 | no |  | The two-phase response exceeded the configured bound. |
| `body-not-supported` | 415 | no |  | The route does not accept the bound body content type or encoding. |
| `body-not-provided` | 500 | no |  | The route binds the body, but the adapter did not pass it to the gate. |
| `channel-refused` | 402 | no |  | The MPP channel failed its on-chain checks or no longer takes vouchers. |
| `channel-rate-limited` | 429 | yes, after `Retry-After` | `retry-after` | Too many channel registrations or closes; retry after Retry-After. |
<!-- END GENERATED GATE ERROR TABLE -->
`GATE_ERRORS` exports this table (status, retry guidance and headers per code)
and `GATE_ERROR_CODES` lists the codes, so services and clients can read it
instead of copying it.

## Retry-After

| Code | Default | Setting |
| ---- | ------- | ------- |
| `settlement-in-progress` | 1 second | `PaywallDeps.retryAfterSeconds.settlementInProgress` |
| `facilitator-unavailable` | 1 second | `PaywallDeps.retryAfterSeconds.facilitatorUnavailable` |
| `settlement-unknown` | the hold, `ambiguousSettlementHoldMs` rounded up to seconds | `PaywallDeps.ambiguousSettlementHoldMs` |
| `service-policy:*` | the time left in the policy window | the policy's `windowSeconds` |
| `channel-rate-limited` | the time left in the registration window, or 1 second for closes | `MppChannelOptions.registrationLimit` |

A settlement normally finishes in a few seconds, well inside the lock TTL, so a
one-second wait for `settlement-in-progress` keeps the agent close behind the
request that holds the payment. Raise it to throttle clients that retry hard.

## Thrown errors

Only failures the gate can classify become rejections. A facilitator client
signals unavailability by throwing a `TollwayError` with code
`facilitator-unavailable` (`createHttpFacilitator`, the failover client and the
MPP charge handler do), and the failover client signals a possibly landed
settlement with `outcome-unknown`. Any other error thrown inside the gate is a
defect, not a payment outcome, and still propagates to the framework's error
handler.

## Breaking change

Before #161 the body was `{ "error": "<reason>" }`, and a facilitator transport
failure was thrown as `TollwayError("payment-failed")`, which each framework
rendered differently. Clients that read `error` as a string must read
`error.code` instead. Custom facilitator clients that want a 503 rather than a
thrown error throw `TollwayError("facilitator-unavailable", ...)`, keeping the
network error as `cause` so a refused connection can be told apart from one that
may have reached the facilitator.
