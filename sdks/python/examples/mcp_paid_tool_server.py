"""Minimal example of a paid MCP tool server."""

import asyncio

from tollway.mcp import paid_tool
from tollway.mcp.server import PaidToolConfig
from tollway.types import PaymentOffer


async def verify_payment(payment, offer):
    # Replace with facilitator verification in production.
    return payment if isinstance(payment, dict) else None


async def settle_payment(payment, offer):
    return {
        "receipt": {
            "id": "rcpt_demo",
            "network": offer.network,
            "payer": "G...",
            "settlement": {"kind": "transaction", "txHash": "demo"},
        }
    }


@paid_tool(
    PaidToolConfig(
        tool_name="quote",
        offer=PaymentOffer(
            resource="mcp://tool/quote",
            amount="1000000",
            asset="USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
            pay_to="GB7TAYRUZGE6TVT7NHP5SMIZRNQA6PLM423EYISAOAP3MKYIQMVYP2JO",
            network="testnet",
            models=("x402",),
        ),
    ),
    verify_payment=verify_payment,
    settle_payment=settle_payment,
)
async def quote(args, extra=None):
    return {"content": [{"type": "text", "text": "ok"}], "isError": False}


async def main():
    # No payment => payment-required result
    print(await quote({"symbol": "XLM"}, extra={"_meta": {}}))


if __name__ == "__main__":
    asyncio.run(main())
