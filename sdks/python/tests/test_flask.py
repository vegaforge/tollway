"""Tests for tollway.wsgi.paid_flask (#424): the Flask decorator path."""

from __future__ import annotations

import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

from flask import Flask, g

from tollway.facilitator import SettleResultOk, VerifyResultValid
from tollway.gate import PaywallConfig, create_paywall
from tollway.wsgi import paid_flask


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


def _make_app() -> Flask:
    app = Flask(__name__)
    paywall = create_paywall(_config())

    @app.get("/resource")
    @paid_flask(paywall)
    def resource() -> str:
        return f"paid as {g.tollway_receipt['receipt']['payer']}"

    return app


def test_unpaid_flask_route_gets_402() -> None:
    client = _make_app().test_client()
    response = client.get("/resource")
    assert response.status_code == 402


def test_paid_flask_route_runs_the_view() -> None:
    header = base64.b64encode(json.dumps({"nonce": "nonce1"}).encode()).decode()
    client = _make_app().test_client()
    response = client.get("/resource", headers={"PAYMENT-SIGNATURE": header})
    assert response.status_code == 200
    assert response.get_data(as_text=True) == "paid as GPAYER"
