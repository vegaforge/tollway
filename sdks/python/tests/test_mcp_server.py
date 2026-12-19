import asyncio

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


def _receipt() -> dict:
    return {
        "receipt": {
            "id": "r1",
            "payer": "GPAYER",
            "network": "testnet",
            "settlement": {"kind": "transaction", "txHash": "tx"},
        }
    }


def test_paid_tool_requires_payment():
    offer = _offer()

    @paid_tool(
        PaidToolConfig(tool_name="quote", offer=offer),
        verify_payment=lambda p, o: asyncio.sleep(0, result=p),
        settle_payment=lambda p, o: asyncio.sleep(0, result=_receipt()),
    )
    async def quote(_args, extra=None):
        return {"content": [{"type": "text", "text": "ok"}]}

    out = asyncio.run(quote({}, extra={"_meta": {}}))
    assert out["isError"] is True
    assert "accepts" in out["structuredContent"]


def test_paid_tool_settles_and_attaches_receipt():
    offer = _offer()

    @paid_tool(
        PaidToolConfig(tool_name="quote", offer=offer),
        verify_payment=lambda p, o: asyncio.sleep(0, result={"ok": True}),
        settle_payment=lambda p, o: asyncio.sleep(0, result=_receipt()),
    )
    async def quote(_args, extra=None):
        return {"content": [{"type": "text", "text": "ok"}]}

    out = asyncio.run(
        quote({}, extra={"_meta": {"x402/payment": {"x402Version": 2}}})
    )
    assert out.get("isError") is not True
    assert out["_meta"][MCP_TOLLWAY_RECEIPT_META_KEY]["id"] == "r1"
