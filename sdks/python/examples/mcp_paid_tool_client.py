import asyncio

from tollway.mcp import create_tollway_mcp_client


class FakeMcpClient:
    def __init__(self):
        self.calls = 0

    async def call_tool(self, name, arguments=None, **kwargs):
        self.calls += 1
        meta = kwargs.get("_meta") or {}
        if "x402/payment" not in meta:
            return {
                "isError": True,
                "structuredContent": {
                    "x402Version": 2,
                    "accepts": [
                        {
                            "scheme": "exact",
                            "network": "stellar:testnet",
                            "amount": "1000000",
                            "asset": "native",
                            "payTo": "G...",
                        }
                    ],
                    "resource": {"url": f"mcp://tool/{name}"},
                },
                "content": [{"type": "text", "text": "payment required"}],
            }
        return {
            "content": [{"type": "text", "text": "paid result"}],
            "_meta": {"tollway/receipt": {"id": "r1"}},
        }


async def pay(_required):
    return {"x402Version": 2, "payload": {"tx": "signed"}}


async def main():
    client = create_tollway_mcp_client(FakeMcpClient(), pay=pay)
    result = await client.call_tool("quote", {"symbol": "XLM"})
    print(result.paid, result.receipt)


if __name__ == "__main__":
    asyncio.run(main())
