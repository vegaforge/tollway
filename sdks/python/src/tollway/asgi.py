"""Pure ASGI middleware that puts a Paywall in front of any ASGI app (#423).

Minimal slice: wraps `Paywall.__call__` around the request/response cycle
without using Starlette's BaseHTTPMiddleware, so streaming stays intact. The
FastAPI `Depends(paid(...))` dependency and OpenAPI-schema wiring described
in the full acceptance criteria are not included here; this covers the
middleware path only.
"""

from __future__ import annotations

from typing import Any

from .gate import GateRequest, PassThrough, Paywall


class PaywallASGIMiddleware:
    """ASGI middleware: 402s unpaid requests, passes paid ones through."""

    def __init__(self, app: Any, paywall: Paywall) -> None:
        self._app = app
        self._paywall = paywall

    async def __call__(self, scope: Any, receive: Any, send: Any) -> None:
        if scope["type"] != "http":
            await self._app(scope, receive, send)
            return

        body = b""
        while True:
            message = await receive()
            body += message.get("body", b"")
            if not message.get("more_body"):
                break

        headers = {k.decode(): v.decode() for k, v in scope.get("headers", [])}
        request = GateRequest(
            method=scope["method"],
            url=scope.get("path", ""),
            headers=headers,
            body=body,
        )
        result = await self._paywall(request)

        if isinstance(result, PassThrough):
            scope["state"] = {
                **scope.get("state", {}),
                "tollway_receipt": result.receipt,
            }

            async def replay_receive() -> dict[str, Any]:
                return {"type": "http.request", "body": body, "more_body": False}

            await self._app(scope, replay_receive, send)
            return

        await send(
            {
                "type": "http.response.start",
                "status": result.status,
                "headers": [
                    (k.encode(), v.encode()) for k, v in result.headers.items()
                ],
            }
        )
        await send({"type": "http.response.body", "body": result.body})
