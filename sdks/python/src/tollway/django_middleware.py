"""Django middleware that puts a Paywall in front of Django views (#425).

Minimal slice: the sync middleware path (`sync_capable = True`), which also
covers DRF function and class-based views since DRF views run through
Django's normal middleware chain. `async_capable`, the `@paid(...)` view
decorator, and `settings.TOLLWAY`-driven system checks described in the full
acceptance criteria are left for a follow-up.
"""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from .gate import GateRequest, PassThrough, Paywall
from .headers import TOLLWAY_RECEIPT_HEADER, encode_header
from .wsgi import _run_sync


class TollwayMiddleware:
    """Django middleware: `__call__(request)` style, sync only for now."""

    sync_capable = True
    async_capable = False

    def __init__(self, get_response: Callable[[Any], Any], paywall: Paywall) -> None:
        self._get_response = get_response
        self._paywall = paywall

    def __call__(self, request: Any) -> Any:
        gate_request = GateRequest(
            method=request.method,
            url=request.path,
            headers={k.lower(): v for k, v in request.headers.items()},
            body=request.body,
        )
        result = _run_sync(self._paywall, gate_request)

        if isinstance(result, PassThrough):
            request.tollway_receipt = result.receipt
            response = self._get_response(request)
            response[TOLLWAY_RECEIPT_HEADER] = encode_header(result.receipt)
            return response

        from django.http import HttpResponse

        return HttpResponse(
            result.body, status=result.status, headers=dict(result.headers)
        )


def tollway_middleware(
    paywall: Paywall,
) -> Callable[[Callable[[Any], Any]], TollwayMiddleware]:
    """A middleware factory Django can list in `MIDDLEWARE`.

    Django builds middleware with only `get_response`, so the paywall is bound
    here. In a module of yours: `middleware = tollway_middleware(paywall)`,
    then put `"yourmodule.middleware"` in `MIDDLEWARE`.
    """

    def factory(get_response: Callable[[Any], Any]) -> TollwayMiddleware:
        return TollwayMiddleware(get_response, paywall)

    return factory
