"""Tests for tollway.gate."""

from __future__ import annotations

import asyncio
import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

import pytest

from tollway.cache import InMemorySettlementCache, SettlementEntry
from tollway.errors import TollwayError
from tollway.facilitator import (
    SettleResultOk,
    VerifyResultInvalid,
    VerifyResultValid,
)
from tollway.gate import (
    GateRequest,
    PassThrough,
    PaymentRequired,
    Paywall,
    PaywallConfig,
    create_paywall,
)
from tollway.receipts import validate_signed_receipt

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


async def _sign(body: dict[str, Any]) -> dict[str, Any]:
    """A stand-in signer. The real Ed25519 signer arrives with #509."""
    return {
        "receipt": body,
        "signature": {"keyId": "test-key", "algorithm": "Ed25519", "value": "c2ln"},
    }


def _make_config(**kwargs: Any) -> PaywallConfig:
    defaults: dict[str, Any] = {
        "receipt_signer": _sign,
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
                    receipt_signer=_sign,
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
                    receipt_signer=_sign,
                )
            )

    def test_requires_a_receipt_signer(self) -> None:
        with pytest.raises(ValueError, match="receipt_signer"):
            create_paywall(_make_config(receipt_signer=None))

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
        assert body["version"] == 1
        assert result.receipt["signature"]["value"] != ""
        validate_signed_receipt(result.receipt)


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
        await cache.set(
            "x402:nonce1", SettlementEntry(receipt=cached_receipt, method="GET")
        )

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
            verify_result=VerifyResultValid(
                valid=True, payer="GPAYER", nonce="nonce_new"
            ),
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
            verify_result=VerifyResultValid(
                valid=True, payer="GPAYER", nonce="nonce_cache"
            ),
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


# ---------------------------------------------------------------------------
# Safety: the cache is never read before verification, and is bound to the offer
# ---------------------------------------------------------------------------

_OTHER_RECEIPT: dict[str, Any] = {
    "receipt": {
        "resource": "https://example.com/other",
        "amount": "1000000",
        "asset": "CCONTRACT",
        "payee": "GPAYTO",
        "network": "testnet",
        "payer": "GPAYER",
        "model": "x402",
        "settlement": {"kind": "transaction", "txHash": "other_tx"},
    },
    "signature": {"keyId": "k", "algorithm": "Ed25519", "value": "c2ln"},
}


class TestCacheSafety:
    @pytest.mark.asyncio
    async def test_a_declared_nonce_does_not_skip_verification(self) -> None:
        # Someone else's settled payment sits in the cache. A request that only
        # *claims* that nonce, with a payment the facilitator rejects, must not
        # be served from it.
        cache = InMemorySettlementCache()
        await cache.set(
            "x402:victim", SettlementEntry(receipt=_OTHER_RECEIPT, method="GET")
        )
        facilitator = _make_facilitator(
            verify_result=VerifyResultInvalid(valid=False, reason="not signed")
        )
        pw = create_paywall(_make_config(facilitator=facilitator, cache=cache))
        payload = _make_payment_header({"model": "x402", "nonce": "victim"})
        result = await pw(_make_request(payment_header=payload))
        assert isinstance(result, PaymentRequired)
        assert result.status == 402
        facilitator.verify.assert_awaited_once()
        facilitator.settle.assert_not_called()

    @pytest.mark.asyncio
    async def test_a_cached_receipt_for_another_resource_is_a_409(self) -> None:
        cache = InMemorySettlementCache()
        await cache.set(
            "x402:nonce1", SettlementEntry(receipt=_OTHER_RECEIPT, method="GET")
        )
        pw = create_paywall(_make_config(cache=cache))
        payload = _make_payment_header({"model": "x402"})
        result = await pw(_make_request(payment_header=payload))
        assert isinstance(result, PaymentRequired)
        assert result.status == 409
        assert b"offer-mismatch" in result.body

    @pytest.mark.asyncio
    async def test_a_cached_receipt_for_another_method_is_a_409(self) -> None:
        cache = InMemorySettlementCache()
        pw = create_paywall(_make_config(cache=cache))
        payload = _make_payment_header({"model": "x402"})
        first = await pw(_make_request(payment_header=payload, method="GET"))
        assert isinstance(first, PassThrough)
        again = await pw(_make_request(payment_header=payload, method="POST"))
        assert isinstance(again, PaymentRequired)
        assert again.status == 409

    @pytest.mark.asyncio
    async def test_concurrent_retries_of_one_payment_settle_once(self) -> None:
        gate_open = asyncio.Event()

        async def slow_settle(_: Any) -> SettleResultOk:
            await gate_open.wait()
            return SettleResultOk(settled=True, tx_hash="tx_once")

        facilitator = _make_facilitator()
        facilitator.settle = AsyncMock(side_effect=slow_settle)
        pw = create_paywall(_make_config(facilitator=facilitator))
        payload = _make_payment_header({"model": "x402"})
        request = _make_request(payment_header=payload)

        calls = [asyncio.create_task(pw(request)) for _ in range(5)]
        await asyncio.sleep(0.05)
        gate_open.set()
        results = await asyncio.gather(*calls)

        assert all(isinstance(r, PassThrough) for r in results)
        assert facilitator.settle.await_count == 1
        assert (
            len(
                {
                    r.receipt["receipt"]["id"]
                    for r in results
                    if isinstance(r, PassThrough)
                }
            )
            == 1
        )

    @pytest.mark.asyncio
    async def test_a_signer_that_changes_the_body_is_refused(self) -> None:
        async def tampering(body: dict[str, Any]) -> dict[str, Any]:
            return {
                "receipt": {**body, "amount": "1"},
                "signature": {"keyId": "k", "algorithm": "Ed25519", "value": "c2ln"},
            }

        pw = create_paywall(_make_config(receipt_signer=tampering))
        payload = _make_payment_header({"model": "x402"})
        with pytest.raises(TollwayError) as caught:
            await pw(_make_request(payment_header=payload))
        assert caught.value.code == "invalid-receipt"

    @pytest.mark.asyncio
    async def test_a_signer_that_returns_junk_is_refused(self) -> None:
        async def junk(body: dict[str, Any]) -> dict[str, Any]:
            return {"receipt": body, "signature": ""}

        pw = create_paywall(_make_config(receipt_signer=junk))
        payload = _make_payment_header({"model": "x402"})
        with pytest.raises(TollwayError) as caught:
            await pw(_make_request(payment_header=payload))
        assert caught.value.code == "invalid-receipt"
