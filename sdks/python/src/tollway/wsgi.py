"""WSGI middleware and a Flask extension that put a Paywall in front of a
WSGI app or Flask route (#424).

Minimal slice: covers the sync-bridge-to-async-gate path, the plain WSGI
middleware, and the `@paid_flask(...)` route decorator with
`flask.g.tollway_receipt`. The shared cross-adapter header/status table
test described in the full acceptance criteria is left for a follow-up.
"""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from typing import Any

from .gate import GateRequest, PassThrough, Paywall
from .headers import TOLLWAY_RECEIPT_HEADER, encode_header


def _run_sync(paywall: Paywall, request: GateRequest) -> Any:
    """Runs the async Paywall from a sync context without nesting a loop."""
    try:
        asyncio.get_running_loop()
    except RuntimeError:
        return asyncio.run(paywall(request))
    raise RuntimeError("tollway.wsgi cannot run inside an active event loop")


class PaywallWSGIMiddleware:
    """WSGI middleware: 402s unpaid requests, passes paid ones through."""

    def __init__(self, app: Callable[..., Any], paywall: Paywall) -> None:
        self._app = app
        self._paywall = paywall

    def __call__(
        self, environ: dict[str, Any], start_response: Callable[..., Any]
    ) -> Any:
        length = int(environ.get("CONTENT_LENGTH") or 0)
        body = environ["wsgi.input"].read(length) if length else b""
        headers = {
            k[5:].replace("_", "-").lower(): v
            for k, v in environ.items()
            if k.startswith("HTTP_")
        }
        request = GateRequest(
            method=environ.get("REQUEST_METHOD", "GET"),
            url=environ.get("PATH_INFO", ""),
            headers=headers,
            body=body,
        )
        result = _run_sync(self._paywall, request)

        if isinstance(result, PassThrough):
            environ["wsgi.input"] = _ReplayStream(body)
            environ["tollway.receipt"] = result.receipt
            receipt_value = encode_header(result.receipt)

            def start_with_receipt(
                status: str, response_headers: list[tuple[str, str]], *rest: Any
            ) -> Any:
                return start_response(
                    status,
                    [*response_headers, (TOLLWAY_RECEIPT_HEADER, receipt_value)],
                    *rest,
                )

            return self._app(environ, start_with_receipt)

        start_response(
            f"{result.status} Payment Required", list(result.headers.items())
        )
        return [result.body]


class _ReplayStream:
    """Replays an already-read WSGI body so the wrapped app can read it too."""

    def __init__(self, body: bytes) -> None:
        import io

        self._stream = io.BytesIO(body)

    def read(self, *args: Any) -> bytes:
        return self._stream.read(*args)


def paid_flask(paywall: Paywall) -> Callable[[Callable[..., Any]], Callable[..., Any]]:
    """Flask route decorator: `@paid_flask(paywall)` on a view function."""
    from functools import wraps

    def decorator(view: Callable[..., Any]) -> Callable[..., Any]:
        @wraps(view)
        def wrapped(*args: Any, **kwargs: Any) -> Any:
            from flask import Response, g, make_response
            from flask import request as flask_request

            gate_request = GateRequest(
                method=flask_request.method,
                url=flask_request.path,
                headers=dict(flask_request.headers),
                body=flask_request.get_data(),
            )
            result = _run_sync(paywall, gate_request)
            if isinstance(result, PassThrough):
                g.tollway_receipt = result.receipt
                response = make_response(view(*args, **kwargs))
                response.headers[TOLLWAY_RECEIPT_HEADER] = encode_header(result.receipt)
                return response
            return Response(result.body, status=result.status, headers=result.headers)

        return wrapped

    return decorator
