"""Tests for tollway.facilitator."""

from __future__ import annotations

from typing import Any, cast
from unittest.mock import AsyncMock, MagicMock, patch

import pytest

from tollway.errors import TollwayError
from tollway.facilitator import (
    FacilitatorCapabilities,
    FailoverFacilitator,
    FailoverMember,
    HttpFacilitatorClient,
    SettleInput,
    SettleResultFailed,
    SettleResultOk,
    VerifyInput,
    VerifyResultInvalid,
    VerifyResultValid,
    _parse_capabilities,
)

# ---------------------------------------------------------------------------
# _parse_capabilities
# ---------------------------------------------------------------------------


class TestParseCapabilities:
    def test_valid_response(self) -> None:
        raw = {
            "kinds": [
                {"x402Version": 2, "scheme": "exact", "network": "stellar:testnet"}
            ],
            "extensions": ["offer-receipt"],
            "signers": {"stellar:testnet": ["GABC"]},
        }
        caps = _parse_capabilities(raw)
        assert len(caps.kinds) == 1
        assert caps.kinds[0].x402_version == 2
        assert caps.kinds[0].scheme == "exact"
        assert caps.kinds[0].network == "stellar:testnet"
        assert caps.extensions == ["offer-receipt"]
        assert caps.signers == {"stellar:testnet": ["GABC"]}

    def test_defaults_extensions_and_signers(self) -> None:
        raw: dict[str, Any] = {"kinds": []}
        caps = _parse_capabilities(raw)
        assert caps.extensions == []
        assert caps.signers == {}

    def test_raises_for_non_object(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _parse_capabilities("bad")
        assert exc.value.code == "facilitator-invalid-response"

    def test_raises_for_missing_kinds(self) -> None:
        with pytest.raises(TollwayError) as exc:
            _parse_capabilities({})
        assert exc.value.code == "facilitator-invalid-response"
        assert "kinds" in exc.value.message

    def test_raises_for_bad_x402_version(self) -> None:
        raw = {
            "kinds": [
                {"x402Version": -1, "scheme": "exact", "network": "stellar:testnet"}
            ]
        }
        with pytest.raises(TollwayError) as exc:
            _parse_capabilities(raw)
        assert exc.value.code == "facilitator-invalid-response"

    def test_raises_for_missing_scheme(self) -> None:
        raw = {"kinds": [{"x402Version": 2, "network": "stellar:testnet"}]}
        with pytest.raises(TollwayError) as exc:
            _parse_capabilities(raw)
        assert exc.value.code == "facilitator-invalid-response"

    def test_kind_with_extra(self) -> None:
        raw = {
            "kinds": [
                {
                    "x402Version": 2,
                    "scheme": "exact",
                    "network": "stellar:testnet",
                    "extra": {"areFeesSponsored": True},
                }
            ]
        }
        caps = _parse_capabilities(raw)
        assert caps.kinds[0].extra == {"areFeesSponsored": True}


# ---------------------------------------------------------------------------
# HttpFacilitatorClient
# ---------------------------------------------------------------------------


def _make_mock_response(status: int, body: Any) -> MagicMock:
    resp = MagicMock()
    resp.status_code = status
    resp.json.return_value = body
    return resp


class TestHttpFacilitatorClientVerify:
    @pytest.mark.asyncio
    async def test_valid_payment(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_resp = _make_mock_response(
            200, {"isValid": True, "payer": "GABC", "nonce": "nonce1"}
        )
        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(post=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            result = await client.verify(VerifyInput(payment={"p": 1}, offer={"o": 1}))
        assert isinstance(result, VerifyResultValid)
        assert result.valid is True
        assert result.payer == "GABC"
        assert result.nonce == "nonce1"

    @pytest.mark.asyncio
    async def test_invalid_payment(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_resp = _make_mock_response(
            200, {"isValid": False, "invalidReason": "bad sig"}
        )
        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(post=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            result = await client.verify(VerifyInput(payment={"p": 1}, offer={"o": 1}))
        assert isinstance(result, VerifyResultInvalid)
        assert result.valid is False
        assert "bad sig" in result.reason

    @pytest.mark.asyncio
    async def test_transport_error_raises_unavailable(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_httpx = MagicMock()
        mock_ctx = MagicMock()
        mock_ctx.post = AsyncMock(side_effect=ConnectionRefusedError("refused"))
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=mock_ctx
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            with pytest.raises(TollwayError) as exc:
                await client.verify(VerifyInput(payment={}, offer={}))
        assert exc.value.code == "facilitator-unavailable"

    @pytest.mark.asyncio
    async def test_non_json_response_raises_invalid(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_resp = MagicMock()
        mock_resp.status_code = 200
        mock_resp.json.side_effect = ValueError("not json")

        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(post=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            with pytest.raises(TollwayError) as exc:
                await client.verify(VerifyInput(payment={}, offer={}))
        assert exc.value.code == "facilitator-invalid-response"


class TestHttpFacilitatorClientSettle:
    @pytest.mark.asyncio
    async def test_successful_settle(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_resp = _make_mock_response(
            200, {"success": True, "transaction": "txhash123"}
        )
        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(post=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            result = await client.settle(
                SettleInput(payment={}, offer={}, payer="GABC", nonce="n1")
            )
        assert isinstance(result, SettleResultOk)
        assert result.settled is True
        assert result.tx_hash == "txhash123"

    @pytest.mark.asyncio
    async def test_failed_settle(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        mock_resp = _make_mock_response(
            200, {"success": False, "errorReason": "nonce spent"}
        )
        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(post=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            result = await client.settle(
                SettleInput(payment={}, offer={}, payer="GABC", nonce="n1")
            )
        assert isinstance(result, SettleResultFailed)
        assert "nonce spent" in result.reason


class TestHttpFacilitatorClientSupported:
    @pytest.mark.asyncio
    async def test_valid_supported(self) -> None:
        client = HttpFacilitatorClient(base_url="http://facilitator.test")

        raw = {
            "kinds": [
                {"x402Version": 2, "scheme": "exact", "network": "stellar:testnet"}
            ]
        }
        mock_resp = _make_mock_response(200, raw)
        mock_httpx = MagicMock()
        mock_httpx.AsyncClient.return_value.__aenter__ = AsyncMock(
            return_value=MagicMock(get=AsyncMock(return_value=mock_resp))
        )
        mock_httpx.AsyncClient.return_value.__aexit__ = AsyncMock(return_value=False)

        with patch.dict("sys.modules", {"httpx": mock_httpx}):
            caps = await client.supported()
        assert caps.kinds[0].network == "stellar:testnet"


# ---------------------------------------------------------------------------
# FailoverFacilitator
# ---------------------------------------------------------------------------


def _make_member(fid: str, **kwargs: Any) -> FailoverMember:
    mock_client = MagicMock()
    mock_client.verify = AsyncMock(
        return_value=kwargs.get(
            "verify_result", VerifyResultValid(valid=True, payer="G", nonce="n")
        )
    )
    mock_client.settle = AsyncMock(
        return_value=kwargs.get(
            "settle_result", SettleResultOk(settled=True, tx_hash="tx")
        )
    )
    mock_client.supported = AsyncMock(
        return_value=kwargs.get(
            "supported_result",
            FacilitatorCapabilities(kinds=[], extensions=[], signers={}),
        )
    )
    return FailoverMember(id=fid, client=mock_client)


class TestFailoverFacilitator:
    def test_requires_at_least_one_member(self) -> None:
        with pytest.raises(TollwayError) as exc:
            FailoverFacilitator([])
        assert exc.value.code == "payment-failed"

    def test_requires_unique_ids(self) -> None:
        m1 = _make_member("a")
        m2 = _make_member("a")
        with pytest.raises(TollwayError) as exc:
            FailoverFacilitator([m1, m2])
        assert exc.value.code == "payment-failed"

    @pytest.mark.asyncio
    async def test_verify_uses_first_healthy(self) -> None:
        m1 = _make_member("a")
        fo = FailoverFacilitator([m1])
        result = await fo.verify(VerifyInput(payment={}, offer={}))
        assert isinstance(result, VerifyResultValid)

    @pytest.mark.asyncio
    async def test_verify_fails_over_on_unavailable(self) -> None:
        err = TollwayError("facilitator-unavailable", "down")
        m1 = _make_member("a")
        cast(Any, m1.client).verify = AsyncMock(side_effect=err)
        m2 = _make_member("b")
        fo = FailoverFacilitator([m1, m2])
        result = await fo.verify(VerifyInput(payment={}, offer={}))
        assert isinstance(result, VerifyResultValid)

    @pytest.mark.asyncio
    async def test_verify_raises_when_all_fail(self) -> None:
        err = TollwayError("facilitator-unavailable", "down")
        m1 = _make_member("a")
        cast(Any, m1.client).verify = AsyncMock(side_effect=err)
        fo = FailoverFacilitator([m1])
        with pytest.raises(TollwayError) as exc:
            await fo.verify(VerifyInput(payment={}, offer={}))
        assert exc.value.code == "facilitator-unavailable"

    @pytest.mark.asyncio
    async def test_settle_pins_to_first(self) -> None:
        m1 = _make_member("a")
        m2 = _make_member("b")
        fo = FailoverFacilitator([m1, m2])
        inp = SettleInput(payment={}, offer={}, payer="G", nonce="n1")
        result = await fo.settle(inp)
        assert isinstance(result, SettleResultOk)
        # Second settle with same nonce should go to pinned facilitator.
        result2 = await fo.settle(inp)
        assert isinstance(result2, SettleResultOk)
        assert cast(AsyncMock, m1.client.settle).call_count == 2
        assert cast(AsyncMock, m2.client.settle).call_count == 0

    @pytest.mark.asyncio
    async def test_supported_uses_first_healthy(self) -> None:
        m1 = _make_member("a")
        fo = FailoverFacilitator([m1])
        caps = await fo.supported()
        assert isinstance(caps, FacilitatorCapabilities)
