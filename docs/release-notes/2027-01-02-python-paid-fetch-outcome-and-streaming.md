---
date: 2027-01-02
feature: Preserve Python paid-fetch budget reservations on unknown settlement outcomes and stream bounded bodies
scope: fix
packages: []
scenario-impact: none
---

# Preserve Python paid-fetch reservations on unknown outcomes and bound streaming bodies

Hardened `PaidFetchExecutor` (`sdks/python/src/tollway/integrations/_base.py`) to eliminate budget double-spend after ambiguous settlements and bound both request and response payloads (#626):

- Once a signed payment has been produced and sent, a missing receipt (2xx/5xx), a disallowed redirect, a transport error/timeout, or a failed receipt verification explicitly commits the policy reservation instead of releasing or dropping it, and returns a structured `status="outcome-unknown"` result (never `status="ok"` with `paid=False`). If signing fails before a payment is sent, the reservation is still released cleanly.
- Response bodies (and 402 challenge reads) are now streamed via `httpx.AsyncClient.stream` and stopped as soon as `max_body_bytes` or the hard `max_download_bytes` ceiling is reached, instead of buffering `response.content` in full.
- Added `max_request_body_bytes` enforcement to `PaidFetchConfig` / `PaidFetchExecutor`, blocking oversized non-GET request bodies before sending any network request.
- Added regression tests covering every branch through the LangChain, LlamaIndex, and OpenAI Agents wrappers.
