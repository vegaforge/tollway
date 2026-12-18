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
