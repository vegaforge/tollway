"""Tests for tollway.asgi (#423)."""

from __future__ import annotations

import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

import httpx
import pytest

from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import SettleResultOk, VerifyResultValid
from tollway.gate import PaywallConfig, create_paywall


async def _sign(body: dict[str, Any]) -> dict[str, Any]:
    return {
        "receipt": body,
        "signature": {"keyId": "test-key", "algorithm": "Ed25519", "value": "c2ln"},
    }


def _facilitator() -> MagicMock:
    client = MagicMock()
    client.verify = AsyncMock(
        return_value=VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce1")
    )
    client.settle = AsyncMock(
        return_value=SettleResultOk(settled=True, tx_hash="tx123")
    )
    return client


def _config() -> PaywallConfig:
    return PaywallConfig(
        receipt_signer=_sign,
        amount="1000000",
        asset="CCONTRACT",
        pay_to="GPAYTO",
        network="testnet",
        facilitator=_facilitator(),
    )


async def _inner_app(scope: Any, receive: Any, send: Any) -> None:
    await send({"type": "http.response.start", "status": 200, "headers": []})
    await send({"type": "http.response.body", "body": b"ok"})


async def _call(transport: httpx.ASGITransport) -> httpx.Response:
    async with httpx.AsyncClient(transport=transport, base_url="http://test") as client:
        return await client.get("/resource")


@pytest.mark.asyncio
async def test_unpaid_request_gets_402() -> None:
    paywall = create_paywall(_config())
    app = PaywallASGIMiddleware(_inner_app, paywall)
    response = await _call(httpx.ASGITransport(app=app))
    assert response.status_code == 402


@pytest.mark.asyncio
async def test_paid_request_reaches_inner_app() -> None:
    paywall = create_paywall(_config())
    app = PaywallASGIMiddleware(_inner_app, paywall)
    header = base64.b64encode(json.dumps({"nonce": "nonce1"}).encode()).decode()
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://test"
    ) as client:
        response = await client.get("/resource", headers={"PAYMENT-SIGNATURE": header})
    assert response.status_code == 200
    assert response.text == "ok"
