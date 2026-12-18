"""Tests for tollway.mpp_charge."""

from __future__ import annotations

import base64
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock, patch

import pytest

from tollway.errors import TollwayError
from tollway.mpp_charge import (
    MppChargeSettler,
    SettleRequest,
    _assert_receipt_matches,
    _derive_nonce,
    _parse_challenge_header,
    _read_receipt,
    create_mpp_charge_settler,
)

# ---------------------------------------------------------------------------
# _derive_nonce
# ---------------------------------------------------------------------------


class TestDeriveNonce:
    def test_deterministic(self) -> None:
        n1 = _derive_nonce("payload")
        n2 = _derive_nonce("payload")
        assert n1 == n2

    def test_different_payloads_differ(self) -> None:
        assert _derive_nonce("a") != _derive_nonce("b")

    def test_no_padding(self) -> None:
        nonce = _derive_nonce("test")
        assert "=" not in nonce

    def test_url_safe(self) -> None:
        # Only url-safe characters
        nonce = _derive_nonce("any payload here")
        assert all(
            c in "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
            for c in nonce
        )


# ---------------------------------------------------------------------------
# _parse_challenge_header
# ---------------------------------------------------------------------------


class TestParseChallengeHeader:
    def test_valid_header(self) -> None:
        challenge = {"id": "ch1", "amount": "1000"}
        header = f"Payment {json.dumps(challenge)}"
        result = _parse_challenge_header(header)
        assert result == challenge

    def test_non_payment_scheme_returns_none(self) -> None:
        assert _parse_challenge_header("Bearer token123") is None

    def test_invalid_json_returns_none(self) -> None:
        assert _parse_challenge_header("Payment notjson{") is None

    def test_empty_string_returns_none(self) -> None:
        assert _parse_challenge_header("") is None


# ---------------------------------------------------------------------------
# _read_receipt
# ---------------------------------------------------------------------------


class TestReadReceipt:
    def test_reads_valid_header(self) -> None:
        receipt = {"receipt": {"model": "mpp-charge"}, "signature": ""}
        encoded = (
            base64.urlsafe_b64encode(json.dumps(receipt).encode()).rstrip(b"=").decode()
        )
        headers = {"tollway-receipt": encoded}
        result = _read_receipt(headers, "https://example.com")
        assert result == receipt

    def test_raises_when_header_absent(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _read_receipt({}, "https://example.com")
        assert exc.value.code == "invalid-receipt"

    def test_raises_on_bad_encoding(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _read_receipt({"tollway-receipt": "!!!notbase64!!!"}, "https://example.com")
        assert exc.value.code == "invalid-receipt"


# ---------------------------------------------------------------------------
# _assert_receipt_matches
# ---------------------------------------------------------------------------


class TestAssertReceiptMatches:
    def _make_receipt(self, **overrides: Any) -> dict[str, Any]:
        body: dict[str, Any] = {
            "model": "mpp-charge",
            "amount": "1000",
            "payee": "GPAYTO",
            "network": "testnet",
        }
        body.update(overrides)
        return {"receipt": body}

    def _make_offer(self, **overrides: Any) -> dict[str, Any]:
        offer: dict[str, Any] = {
            "amount": "1000",
            "payTo": "GPAYTO",
            "network": "testnet",
        }
        offer.update(overrides)
        return offer

    def test_matching_receipt_does_not_raise(self) -> None:
        _assert_receipt_matches(self._make_receipt(), self._make_offer(), "url")

    def test_wrong_model_raises(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _assert_receipt_matches(
                self._make_receipt(model="x402"),
                self._make_offer(),
                "url",
            )
        assert exc.value.code == "invalid-receipt"
        assert "mpp-charge" in exc.value.message

    def test_wrong_amount_raises(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _assert_receipt_matches(
                self._make_receipt(amount="9999"),
                self._make_offer(),
                "url",
            )
        assert exc.value.code == "invalid-receipt"

    def test_wrong_network_raises(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _assert_receipt_matches(
                self._make_receipt(network="mainnet"),
                self._make_offer(),
                "url",
            )
        assert exc.value.code == "invalid-receipt"


# ---------------------------------------------------------------------------
# create_mpp_charge_settler
# ---------------------------------------------------------------------------


async def _builder(
    challenge: dict[str, Any], offer: dict[str, Any], resource: str
) -> str:
    """A stand-in for the Stellar credential builder, which holds the key."""
    return f"credential-for-{challenge.get('id', '')}"


class TestCreateMppChargeSettler:
    def test_creates_settler(self) -> None:
        settler = create_mpp_charge_settler("testnet", _builder)
        assert isinstance(settler, MppChargeSettler)

    def test_unsupported_network_raises(self) -> None:
        with pytest.raises(TollwayError) as exc:
            create_mpp_charge_settler("badnet", _builder)
        assert exc.value.code == "payment-failed"


# ---------------------------------------------------------------------------
# MppChargeSettler.settle
# ---------------------------------------------------------------------------


def _make_receipt_header(receipt: dict[str, Any]) -> str:
    return base64.urlsafe_b64encode(json.dumps(receipt).encode()).rstrip(b"=").decode()


def _make_mock_responses(
    *,
    challenge: dict[str, Any] | None = None,
    receipt: dict[str, Any] | None = None,
    paid_status: int = 200,
) -> tuple[MagicMock, MagicMock]:
    if challenge is None:
        challenge = {
            "id": "ch1",
            "amount": "1000",
            "currency": "CASSET",
            "recipient": "GPAYTO",
        }

    if receipt is None:
        receipt = {
            "receipt": {
                "model": "mpp-charge",
                "amount": "1000",
                "payee": "GPAYTO",
                "network": "testnet",
                "settlement": {"kind": "transaction", "txHash": "tx1"},
            },
            "signature": "",
        }

    receipt_header = _make_receipt_header(receipt)

    # First response: 402 with challenge.
    first = MagicMock()
    first.status_code = 402
    first.headers = {"www-authenticate": f"Payment {json.dumps(challenge)}"}
    first.is_success = False

    # Second response: 200 with receipt.
    second = MagicMock()
    second.status_code = paid_status
    second.headers = {"tollway-receipt": receipt_header}
    second.is_success = paid_status == 200

    return first, second


class TestMppChargeSettlerSettle:
    @pytest.mark.asyncio
    async def test_wrong_model_raises(self) -> None:
        settler = create_mpp_charge_settler("testnet", _builder)
        with pytest.raises(TollwayError) as exc:
            await settler.settle(
                SettleRequest(
                    resource="url", offer={"network": "testnet"}, model="x402"
                )
            )
        assert exc.value.code == "payment-failed"
        assert "settler cannot settle" in exc.value.message

    @pytest.mark.asyncio
    async def test_wrong_network_raises(self) -> None:
        settler = create_mpp_charge_settler("testnet", _builder)
        with pytest.raises(TollwayError) as exc:
            await settler.settle(
                SettleRequest(resource="url", offer={"network": "mainnet"})
            )
        assert exc.value.code == "payment-failed"

    @pytest.mark.asyncio
    async def test_non_402_first_response_raises(self) -> None:
        settler = create_mpp_charge_settler("testnet", _builder)

        mock_resp = MagicMock()
        mock_resp.status_code = 200
        mock_resp.headers = {}

        mock_httpx = MagicMock()
        mock_ctx = MagicMock()
        mock_ctx.request = AsyncMock(return_value=mock_resp)
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=mock_ctx
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            with pytest.raises(TollwayError) as exc:
                await settler.settle(
                    SettleRequest(
                        resource="https://example.com",
                        offer={
                            "network": "testnet",
                            "amount": "1000",
                            "payTo": "G",
                            "asset": "C",
                        },
                    )
                )
        assert exc.value.code == "payment-failed"
        assert "402" in exc.value.message

    @pytest.mark.asyncio
    async def test_second_402_raises(self) -> None:
        settler = create_mpp_charge_settler("testnet", _builder)
        first, _ = _make_mock_responses(paid_status=402)
        second = MagicMock()
        second.status_code = 402
        second.is_success = False

        mock_httpx = MagicMock()
        mock_ctx = MagicMock()
        mock_ctx.request = AsyncMock(side_effect=[first, second])
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=mock_ctx
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            with pytest.raises(TollwayError) as exc:
                await settler.settle(
                    SettleRequest(
                        resource="https://example.com",
                        offer={
                            "network": "testnet",
                            "amount": "1000",
                            "payTo": "G",
                            "asset": "C",
                        },
                    )
                )
        assert exc.value.code == "payment-failed"
        assert "another 402" in exc.value.message


class TestCredentialIsBuiltByTheCaller:
    @pytest.mark.asyncio
    async def test_the_builder_output_is_what_is_sent_and_nothing_else(self) -> None:
        received: list[tuple[dict[str, Any], dict[str, Any], str]] = []

        async def builder(
            challenge: dict[str, Any], offer: dict[str, Any], resource: str
        ) -> str:
            received.append((challenge, offer, resource))
            return "signed-by-the-callers-key"

        settler = create_mpp_charge_settler("testnet", builder)
        first, second = _make_mock_responses()
        mock_httpx = MagicMock()
        mock_ctx = MagicMock()
        mock_ctx.request = AsyncMock(side_effect=[first, second])
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=mock_ctx
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)
        offer = {
            "network": "testnet",
            "amount": "1000",
            "payTo": "GPAYTO",
            "asset": "CASSET",
        }

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            result = await settler.settle(
                SettleRequest(resource="https://example.com/r", offer=offer)
            )

        assert result.tx_hash == "tx1"
        assert received[0][0]["id"] == "ch1"
        assert received[0][1] == offer
        assert received[0][2] == "https://example.com/r"
        paid_call = mock_ctx.request.await_args_list[1]
        assert paid_call.kwargs["headers"] == {
            "Authorization": "Payment signed-by-the-callers-key"
        }
        assert not hasattr(settler, "_secret_key")
