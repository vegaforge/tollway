---
date: 2026-12-18
feature: Python paying httpx transport, plus ASGI, WSGI/Flask and Django adapters
scope: feat
packages: []
scenario-impact: none
---

# Python paying httpx transport, plus ASGI, WSGI/Flask and Django adapters

Four new modules give the Python SDK its first client- and server-adapter
surface, each a real but partial slice of its issue:

- `tollway.client`: `AsyncPaymentTransport`/`PaymentTransport` wrap an httpx
  transport, detect a 402, and retry with a `PAYMENT-SIGNATURE` header once a
  `pay_402` callback supplies one (#422). The callback is the integration
  point for offer parsing/selection, policy/budget holds, and settlement,
  none of which exist yet in the Python SDK (#406, #410, #411, #412); this
  lands the transport they plug into, not a reimplementation of them.
- `tollway.asgi.PaywallASGIMiddleware`: pure ASGI middleware wrapping a
  `Paywall`, so streaming stays intact (#423). The FastAPI `Depends(paid(...))`
  dependency and its OpenAPI wiring are a follow-up.
- `tollway.wsgi`: `PaywallWSGIMiddleware` plus a `paid_flask(...)` Flask route
  decorator, both bridging the async `Paywall` from a sync WSGI/Flask request
  without nesting an event loop (#424). Added `flask` as a dev/optional
  dependency to test the decorator for real.
- `tollway.django_middleware.TollwayMiddleware`: sync Django middleware that
  attaches the verified receipt to `request.tollway_receipt` (#425).
  `async_capable`, DRF class-based views, and `settings.TOLLWAY` system
  checks are a follow-up. Added `django` and `django-stubs` as dev/optional
  dependencies to test and type-check it for real.

All four reuse the existing framework-agnostic `Paywall`/`GateRequest`
contract from `tollway.gate` rather than re-deriving the 402/verify/settle
flow. `./scripts/preflight.sh` (format, lint, mypy --strict, pytest, build)
passes with these changes.

## Changed by the maintainer before merging

- All four adapters (ASGI, WSGI, Flask and Django) now put the signed receipt in a `TOLLWAY-RECEIPT` response header on a paid request. Without it the payer could not read or verify its proof of payment.
- The ASGI middleware decodes request header bytes as Latin-1, so a byte that is not UTF-8 no longer raises before the gate sees the request.
- Django builds middleware with only `get_response`, so `TollwayMiddleware(get_response, paywall)` could not be listed in `MIDDLEWARE`. `tollway_middleware(paywall)` returns a factory Django can call.
- The adapters settle before the route runs, as the gate does today, so a route that then fails has already been paid for. The gate's work-then-settle mode is tracked in a follow-up issue.
