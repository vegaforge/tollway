from typing import Any

from tollway.mcp.server import (
    MCP_TOLLWAY_RECEIPT_META_KEY,
    PaidToolConfig,
    paid_tool,
)
from tollway.types import PaymentOffer


def _offer() -> PaymentOffer:
    return PaymentOffer(
        resource="mcp://tool/quote",
        amount="1000000",
        asset="native",
        pay_to="GDEST",
        network="testnet",
        models=("x402",),
    )


def _receipt() -> dict[str, Any]:
    return {
        "receipt": {
            "id": "r1",
            "payer": "GPAYER",
            "network": "testnet",
            "settlement": {"kind": "transaction", "txHash": "tx"},
        }
    }


async def _verify_payment(
    payment: dict[str, Any], _offer: PaymentOffer
) -> dict[str, Any] | None:
    return payment


async def _verify_failed(
    _payment: dict[str, Any], _offer: PaymentOffer
) -> dict[str, Any] | None:
    return None


async def _settle_payment(
    _payment: dict[str, Any], _offer: PaymentOffer
) -> dict[str, Any]:
    return _receipt()


async def test_paid_tool_requires_payment() -> None:
    offer = _offer()

    @paid_tool(
        PaidToolConfig(tool_name="quote", offer=offer),
        verify_payment=_verify_payment,
        settle_payment=_settle_payment,
    )
    async def quote(
        _args: dict[str, Any], extra: dict[str, Any] | None = None
    ) -> dict[str, Any]:
        return {"content": [{"type": "text", "text": "ok"}]}

    out: dict[str, Any] = await quote({}, extra={"_meta": {}})
    assert out["isError"] is True
    assert "accepts" in out["structuredContent"]


async def test_paid_tool_settles_and_attaches_receipt() -> None:
    offer = _offer()

    @paid_tool(
        PaidToolConfig(tool_name="quote", offer=offer),
        verify_payment=_verify_failed,
        settle_payment=_settle_payment,
    )
    async def quote(
        _args: dict[str, Any], extra: dict[str, Any] | None = None
    ) -> dict[str, Any]:
        return {"content": [{"type": "text", "text": "ok"}]}

    denied: dict[str, Any] = await quote(
        {}, extra={"_meta": {"x402/payment": {"x402Version": 2}}}
    )
    assert denied["isError"] is True

    @paid_tool(
        PaidToolConfig(tool_name="quote", offer=offer),
        verify_payment=_verify_payment,
        settle_payment=_settle_payment,
    )
    async def quote_paid(
        _args: dict[str, Any], extra: dict[str, Any] | None = None
    ) -> dict[str, Any]:
        return {"content": [{"type": "text", "text": "ok"}]}

    out: dict[str, Any] = await quote_paid(
        {}, extra={"_meta": {"x402/payment": {"x402Version": 2}}}
    )
    assert out.get("isError") is not True
    assert out["_meta"][MCP_TOLLWAY_RECEIPT_META_KEY]["id"] == "r1"
