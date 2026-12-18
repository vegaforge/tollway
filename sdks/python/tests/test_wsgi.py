"""Tests for tollway.wsgi (#424): the plain WSGI middleware path.

See test_flask.py for the `paid_flask` decorator path.
"""

from __future__ import annotations

import io
from typing import Any
from unittest.mock import AsyncMock, MagicMock

from tollway.facilitator import SettleResultOk, VerifyResultValid
from tollway.gate import PaywallConfig, create_paywall
from tollway.wsgi import PaywallWSGIMiddleware


async def _sign(body: dict[str, Any]) -> dict[str, Any]:
    return {
        "receipt": body,
        "signature": {"keyId": "test-key", "algorithm": "Ed25519", "value": "c2ln"},
    }


def _config() -> PaywallConfig:
    client = MagicMock()
    client.verify = AsyncMock(
        return_value=VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce1")
    )
    client.settle = AsyncMock(
        return_value=SettleResultOk(settled=True, tx_hash="tx123")
    )
    return PaywallConfig(
        receipt_signer=_sign,
        amount="1000000",
        asset="CCONTRACT",
        pay_to="GPAYTO",
        network="testnet",
        facilitator=client,
    )


def _environ(**headers: str) -> dict[str, Any]:
    environ: dict[str, Any] = {
        "REQUEST_METHOD": "GET",
        "PATH_INFO": "/resource",
        "wsgi.input": io.BytesIO(b""),
    }
    for key, value in headers.items():
        environ[f"HTTP_{key.upper().replace('-', '_')}"] = value
    return environ


def test_unpaid_wsgi_request_gets_402() -> None:
    def inner_app(environ: Any, start_response: Any) -> Any:
        raise AssertionError("inner app must not run when unpaid")

    app = PaywallWSGIMiddleware(inner_app, create_paywall(_config()))
    captured: dict[str, Any] = {}

    def start_response(status: str, headers: list[tuple[str, str]]) -> None:
        captured["status"] = status

    body = b"".join(app(_environ(), start_response))
    assert captured["status"].startswith("402")
    assert body != b""


def test_paid_wsgi_request_reaches_inner_app() -> None:
    import base64
    import json

    header = base64.b64encode(json.dumps({"nonce": "nonce1"}).encode()).decode()

    def inner_app(environ: Any, start_response: Any) -> Any:
        start_response("200 OK", [])
        return [b"ok"]

    app = PaywallWSGIMiddleware(inner_app, create_paywall(_config()))
    captured: dict[str, Any] = {}

    def start_response(status: str, headers: list[tuple[str, str]]) -> None:
        captured["status"] = status

    body = b"".join(app(_environ(**{"PAYMENT-SIGNATURE": header}), start_response))
    assert captured["status"] == "200 OK"
    assert body == b"ok"
