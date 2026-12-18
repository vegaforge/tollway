"""Paying httpx transport for Python agents (#422).

Minimal slice: an `httpx.AsyncBaseTransport` wrapper that detects a 402 and
replays the request with a `PAYMENT-SIGNATURE` header once `pay_402` returns
one. It does not yet implement offer parsing/selection (#411), policy and
budget holds (#410), or settlement (#412) itself; those land in Python as
their own issues. `pay_402` is the injection point for that logic today, so
this transport is the real integration surface the rest can be wired into,
rather than a mock of it.

The sync `PaymentTransport` requires a sync `pay_402`; it does not spin an
event loop around the async one.
"""

from __future__ import annotations

from collections.abc import Awaitable, Callable
from typing import Any

import httpx

#: Given the 402 response and the request that triggered it, returns the
#: PAYMENT-SIGNATURE header value to retry with, or None to give up (the
#: original 402 is then returned to the caller).
Pay402 = Callable[[httpx.Response, httpx.Request], Awaitable[str | None]]
Pay402Sync = Callable[[httpx.Response, httpx.Request], str | None]


class AsyncPaymentTransport(httpx.AsyncBaseTransport):
    """Wraps an async httpx transport; pays and retries on a 402."""

    def __init__(self, transport: httpx.AsyncBaseTransport, pay_402: Pay402) -> None:
        self._transport = transport
        self._pay_402 = pay_402

    async def handle_async_request(self, request: httpx.Request) -> httpx.Response:
        body = await request.aread()
        response = await self._transport.handle_async_request(request)
        if response.status_code != 402:
            return response

        signature = await self._pay_402(response, request)
        if signature is None:
            return response

        retry = httpx.Request(
            request.method,
            request.url,
            headers={**request.headers, "PAYMENT-SIGNATURE": signature},
            content=body,
        )
        return await self._transport.handle_async_request(retry)


class PaymentTransport(httpx.BaseTransport):
    """Wraps a sync httpx transport; pays and retries on a 402."""

    def __init__(self, transport: httpx.BaseTransport, pay_402: Pay402Sync) -> None:
        self._transport = transport
        self._pay_402 = pay_402

    def handle_request(self, request: httpx.Request) -> httpx.Response:
        body = request.read()
        response = self._transport.handle_request(request)
        if response.status_code != 402:
            return response

        signature = self._pay_402(response, request)
        if signature is None:
            return response

        retry = httpx.Request(
            request.method,
            request.url,
            headers={**request.headers, "PAYMENT-SIGNATURE": signature},
            content=body,
        )
        return self._transport.handle_request(retry)


def create_client(
    pay_402: Pay402, transport: httpx.AsyncBaseTransport | None = None, **kwargs: Any
) -> httpx.AsyncClient:
    """An `httpx.AsyncClient` whose 402s are paid through `pay_402`."""
    inner = transport or httpx.AsyncHTTPTransport()
    return httpx.AsyncClient(transport=AsyncPaymentTransport(inner, pay_402), **kwargs)
