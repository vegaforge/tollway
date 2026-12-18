"""Tests for tollway.gate."""

from __future__ import annotations

import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

import pytest

from tollway.cache import InMemorySettlementCache, SettlementEntry
from tollway.errors import TollwayError
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultInvalid,
    VerifyResultValid,
)
from tollway.gate import (
    GateRequest,
    PassThrough,
    PaymentRequired,
    PaywallConfig,
    Paywall,
    create_paywall,
)


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _make_facilitator(
    *,
    verify_result: Any = None,
    settle_result: Any = None,
) -> MagicMock:
    if verify_result is None:
        verify_result = VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce1")
    if settle_result is None:
        settle_result = SettleResultOk(settled=True, tx_hash="tx123")

    client = MagicMock()
    client.verify = AsyncMock(return_value=verify_result)
    client.settle = AsyncMock(return_value=settle_result)
    return client


def _make_payment_header(payload: dict[str, Any]) -> str:
    """Encode a payment dict as a PAYMENT-SIGNATURE header value."""
    encoded = base64.b64encode(json.dumps(payload).encode()).decode()
    return encoded


def _make_config(**kwargs: Any) -> PaywallConfig:
    defaults: dict[str, Any] = {
        "amount": "1000000",
        "asset": "CCONTRACT",
        "pay_to": "GPAYTO",
        "network": "testnet",
        "facilitator": _make_facilitator(),
    }
    defaults.update(kwargs)
    return PaywallConfig(**defaults)


def _make_request(
    *,
    payment_header: str | None = None,
    method: str = "GET",
    url: str = "https://example.com/resource",
) -> GateRequest:
    headers: dict[str, str] = {}
    if payment_header is not None:
        headers["payment-signature"] = payment_header
    return GateRequest(method=method, url=url, headers=headers)


# ---------------------------------------------------------------------------
# create_paywall validation
# ---------------------------------------------------------------------------


class TestCreatePaywall:
    def test_requires_amount(self) -> None:
        with pytest.raises(ValueError, match="amount"):
            create_paywall(
                PaywallConfig(
                    amount="",
                    asset="C",
                    pay_to="G",
                    network="testnet",
                    facilitator=_make_facilitator(),
                )
            )

    def test_requires_asset(self) -> None:
        with pytest.raises(ValueError, match="asset"):
            create_paywall(
                PaywallConfig(
                    amount="1000",
                    asset="",
                    pay_to="G",
                    network="testnet",
                    facilitator=_make_facilitator(),
                )
            )

    def test_returns_paywall(self) -> None:
        pw = create_paywall(_make_config())
        assert isinstance(pw, Paywall)


# ---------------------------------------------------------------------------
# 402 for unpaid requests
# ---------------------------------------------------------------------------


class TestUnpaidRequest:
    @pytest.mark.asyncio
    async def test_no_header_returns_402(self) -> None:
        pw = create_paywall(_make_config())
        req = _make_request()
        result = await pw(req)
        assert isinstance(result, PaymentRequired)
        assert result.status == 402

    @pytest.mark.asyncio
    async def test_402_has_www_authenticate(self) -> None:
        pw = create_paywall(_make_config())
        req = _make_request()
        result = await pw(req)
        assert isinstance(result, PaymentRequired)
        assert "www-authenticate" in result.headers

    @pytest.mark.asyncio
    async def test_undecodable_header_returns_402(self) -> None:
        pw = create_paywall(_make_config())
        req = _make_request(payment_header="!!!notbase64!!!")
        result = await pw(req)
        assert isinstance(result, PaymentRequired)
        assert result.status == 402

    @pytest.mark.asyncio
    async def test_invalid_payment_from_facilitator_returns_402(self) -> None:
        facilitator = _make_facilitator(
            verify_result=VerifyResultInvalid(valid=False, reason="bad payment"),
        )
        pw = create_paywall(_make_config(facilitator=facilitator))
        payload = _make_payment_header({"model": "x402", "nonce": "n1"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PaymentRequired)
        assert result.status == 402


# ---------------------------------------------------------------------------
# Happy path: paid request
# ---------------------------------------------------------------------------


class TestPaidRequest:
    @pytest.mark.asyncio
    async def test_valid_payment_returns_pass_through(self) -> None:
        pw = create_paywall(_make_config())
        payload = _make_payment_header({"model": "x402", "nonce": "nonce1"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PassThrough)

    @pytest.mark.asyncio
    async def test_pass_through_contains_receipt(self) -> None:
        pw = create_paywall(_make_config())
        payload = _make_payment_header({"model": "x402"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PassThrough)
        assert "receipt" in result.receipt

    @pytest.mark.asyncio
    async def test_receipt_has_expected_fields(self) -> None:
        pw = create_paywall(_make_config())
        payload = _make_payment_header({"model": "x402"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PassThrough)
        body = result.receipt["receipt"]
        assert body["amount"] == "1000000"
        assert body["payer"] == "GPAYER"
        assert body["model"] == "x402"
        assert body["settlement"]["txHash"] == "tx123"


# ---------------------------------------------------------------------------
# Cached settlement
# ---------------------------------------------------------------------------


class TestCachedSettlement:
    @pytest.mark.asyncio
    async def test_cached_entry_returned_without_facilitator_call(self) -> None:
        cache = InMemorySettlementCache()
        cached_receipt: dict[str, Any] = {
            "receipt": {
                "resource": "https://example.com/resource",
                "amount": "1000000",
                "asset": "CCONTRACT",
                "payee": "GPAYTO",
                "network": "testnet",
                "payer": "GPAYER",
                "model": "x402",
                "settlement": {"kind": "transaction", "txHash": "cached_tx"},
            },
            "signature": "",
        }
        await cache.set("x402:nonce1", SettlementEntry(receipt=cached_receipt, method="GET"))

        facilitator = _make_facilitator(
            verify_result=VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce1"),
        )
        pw = create_paywall(_make_config(facilitator=facilitator, cache=cache))

        payload = _make_payment_header({"model": "x402", "nonce": "nonce1"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PassThrough)
        # The cache was hit; settle was not called.
        facilitator.settle.assert_not_called()

    @pytest.mark.asyncio
    async def test_cache_miss_calls_facilitator(self) -> None:
        cache = InMemorySettlementCache()
        facilitator = _make_facilitator(
            verify_result=VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce_new"),
        )
        pw = create_paywall(_make_config(facilitator=facilitator, cache=cache))

        payload = _make_payment_header({"model": "x402"})
        req = _make_request(payment_header=payload)
        result = await pw(req)
        assert isinstance(result, PassThrough)
        facilitator.settle.assert_called_once()

    @pytest.mark.asyncio
    async def test_second_request_served_from_cache(self) -> None:
        cache = InMemorySettlementCache()
        facilitator = _make_facilitator(
            verify_result=VerifyResultValid(valid=True, payer="GPAYER", nonce="nonce_cache"),
        )
        pw = create_paywall(_make_config(facilitator=facilitator, cache=cache))
        payload = _make_payment_header({"model": "x402"})
        req = _make_request(payment_header=payload)

        # First request settles.
        result1 = await pw(req)
        assert isinstance(result1, PassThrough)
        assert facilitator.settle.call_count == 1

        # Second request comes in; nonce is in the cache.
        result2 = await pw(req)
        assert isinstance(result2, PassThrough)
        # settle should not be called again.
        assert facilitator.settle.call_count == 1
