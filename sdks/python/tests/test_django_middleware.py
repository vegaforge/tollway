"""Tests for tollway.django_middleware (#425).

`async_capable` support, DRF class-based views, and `settings.TOLLWAY`
system checks from the full acceptance criteria are a follow-up; this
covers the sync middleware's paid and unpaid paths.
"""

from __future__ import annotations

import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

from tollway.django_middleware import TollwayMiddleware
from tollway.facilitator import SettleResultOk, VerifyResultValid
from tollway.gate import PaywallConfig, create_paywall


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


class _FakeRequest:
    def __init__(self, headers: dict[str, str]) -> None:
        self.method = "GET"
        self.path = "/resource"
        self.headers = headers
        self.body = b""
        self.tollway_receipt: dict[str, Any] | None = None


class _InnerResponse(dict[str, str]):
    """A response whose headers can be set by item, as Django's can."""


def test_paid_request_reaches_get_response() -> None:
    header = base64.b64encode(json.dumps({"nonce": "nonce1"}).encode()).decode()
    request = _FakeRequest({"PAYMENT-SIGNATURE": header})
    inner = _InnerResponse()
    middleware = TollwayMiddleware(lambda req: inner, create_paywall(_config()))

    result = middleware(request)

    assert result is inner
    assert "TOLLWAY-RECEIPT" in result
    assert request.tollway_receipt is not None
    assert request.tollway_receipt["receipt"]["payer"] == "GPAYER"


def test_unpaid_request_gets_402_http_response() -> None:
    request = _FakeRequest({})
    middleware = TollwayMiddleware(
        lambda req: "inner-response", create_paywall(_config())
    )

    response = middleware(request)

    assert response.status_code == 402
