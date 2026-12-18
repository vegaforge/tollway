"""Every adapter hands the signed receipt back in TOLLWAY-RECEIPT.

A paying client reads its proof of payment from that header, so a paid
response without it leaves the payer unable to verify anything.
"""

from __future__ import annotations

import io
from typing import Any, cast

import httpx
import pytest
from flask import Flask, g

from tollway.asgi import PaywallASGIMiddleware
from tollway.django_middleware import TollwayMiddleware, tollway_middleware
from tollway.gate import GateRequest, PassThrough, PaymentRequired, Paywall
from tollway.headers import TOLLWAY_RECEIPT_HEADER, decode_header
from tollway.wsgi import PaywallWSGIMiddleware, paid_flask

RECEIPT: dict[str, Any] = {
    "receipt": {"id": "r1", "amount": "1000000"},
    "signature": {"keyId": "k", "algorithm": "Ed25519", "value": "c2ln"},
}


class _Paid:
    async def __call__(self, request: GateRequest) -> PassThrough:
        return PassThrough(receipt=RECEIPT)


class _Unpaid:
    async def __call__(self, request: GateRequest) -> PaymentRequired:
        return PaymentRequired(status=402, headers={"x": "y"}, body=b"pay")


PAID = cast(Paywall, _Paid())
UNPAID = cast(Paywall, _Unpaid())


async def _app(scope: Any, receive: Any, send: Any) -> None:
    await send(
        {"type": "http.response.start", "status": 200, "headers": [(b"a", b"b")]}
    )
    await send({"type": "http.response.body", "body": b"ok"})


@pytest.mark.asyncio
async def test_asgi_adds_the_receipt_to_a_paid_response() -> None:
    transport = httpx.ASGITransport(app=PaywallASGIMiddleware(_app, PAID))
    async with httpx.AsyncClient(transport=transport, base_url="http://t") as client:
        response = await client.get("/x")
    assert response.status_code == 200
    assert decode_header(response.headers[TOLLWAY_RECEIPT_HEADER]) == RECEIPT
    assert response.headers["a"] == "b"


@pytest.mark.asyncio
async def test_asgi_sends_no_receipt_with_a_402() -> None:
    transport = httpx.ASGITransport(app=PaywallASGIMiddleware(_app, UNPAID))
    async with httpx.AsyncClient(transport=transport, base_url="http://t") as client:
        response = await client.get("/x")
    assert response.status_code == 402
    assert TOLLWAY_RECEIPT_HEADER not in response.headers


@pytest.mark.asyncio
async def test_asgi_survives_header_bytes_that_are_not_utf8() -> None:
    sent: list[dict[str, Any]] = []

    async def receive() -> dict[str, Any]:
        return {"type": "http.request", "body": b"", "more_body": False}

    async def send(message: dict[str, Any]) -> None:
        sent.append(message)

    scope = {
        "type": "http",
        "method": "GET",
        "path": "/x",
        "headers": [(b"x-odd", b"caf\xe9")],
    }
    await PaywallASGIMiddleware(_app, UNPAID)(scope, receive, send)
    assert sent[0]["status"] == 402


def _wsgi_app(environ: dict[str, Any], start_response: Any) -> list[bytes]:
    start_response("200 OK", [("Content-Type", "text/plain")])
    return [b"ok"]


def _call_wsgi(app: Any) -> tuple[str, dict[str, str]]:
    seen: dict[str, Any] = {}

    def start_response(status: str, headers: list[tuple[str, str]], *rest: Any) -> None:
        seen["status"] = status
        seen["headers"] = dict(headers)

    environ = {
        "REQUEST_METHOD": "GET",
        "PATH_INFO": "/x",
        "wsgi.input": io.BytesIO(b""),
    }
    list(app(environ, start_response))
    return seen["status"], seen["headers"]


def test_wsgi_adds_the_receipt_to_a_paid_response() -> None:
    status, headers = _call_wsgi(PaywallWSGIMiddleware(_wsgi_app, PAID))
    assert status == "200 OK"
    assert decode_header(headers[TOLLWAY_RECEIPT_HEADER]) == RECEIPT


def test_wsgi_sends_no_receipt_with_a_402() -> None:
    status, headers = _call_wsgi(PaywallWSGIMiddleware(_wsgi_app, UNPAID))
    assert status.startswith("402")
    assert TOLLWAY_RECEIPT_HEADER not in headers


def test_flask_adds_the_receipt_and_exposes_it_on_g() -> None:
    app = Flask(__name__)

    @app.route("/x")
    @paid_flask(PAID)
    def view() -> str:
        return f"seen {g.tollway_receipt['receipt']['id']}"

    response = app.test_client().get("/x")
    assert response.status_code == 200
    assert response.get_data(as_text=True) == "seen r1"
    assert decode_header(response.headers[TOLLWAY_RECEIPT_HEADER]) == RECEIPT


def test_flask_sends_no_receipt_with_a_402() -> None:
    app = Flask(__name__)

    @app.route("/x")
    @paid_flask(UNPAID)
    def view() -> str:
        return "never"

    response = app.test_client().get("/x")
    assert response.status_code == 402
    assert TOLLWAY_RECEIPT_HEADER not in response.headers


class _Request:
    method = "GET"
    path = "/x"
    headers: dict[str, str] = {}
    body = b""


class _DjangoResponse(dict[str, str]):
    status_code = 200


def test_django_adds_the_receipt_to_a_paid_response() -> None:
    middleware = TollwayMiddleware(lambda request: _DjangoResponse(), PAID)
    response = middleware(_Request())
    assert decode_header(response[TOLLWAY_RECEIPT_HEADER]) == RECEIPT


def test_django_can_be_built_from_the_factory_django_calls() -> None:
    # Django builds middleware with only get_response.
    factory = tollway_middleware(PAID)
    middleware = factory(lambda request: _DjangoResponse())
    assert isinstance(middleware, TollwayMiddleware)
    assert TOLLWAY_RECEIPT_HEADER in middleware(_Request())
