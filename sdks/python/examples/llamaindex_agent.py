"""LlamaIndex agent calling a Tollway-gated API within a daily budget (#427).

Runs offline against an in-process ASGI Paywall and mock facilitator using
LlamaIndex's ``MockFunctionCallingLLM``.
"""

from __future__ import annotations

import asyncio
import base64
import json
from typing import Any

import httpx
from llama_index.core.agent.workflow import FunctionAgent
from llama_index.core.base.llms.types import (
    ChatMessage,
    MessageRole,
    TextBlock,
    ToolCallBlock,
)
from llama_index.core.callbacks import CallbackManager
from llama_index.core.llms import MockFunctionCallingLLM

from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.integrations import PaidFetchConfig, PaidFetchExecutor, SpendTracker
from tollway.integrations.llamaindex import (
    TollwayLlamaIndexCallbackHandler,
    create_llamaindex_paid_fetch_tool,
)
from tollway.policy import create_policy_engine
from tollway.receipt import Ed25519Signer, Ed25519Verifier, sign_receipt
from tollway.types import PaymentOffer

ASSET = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA"
PAYEE = "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM"
PAYER = "GPAYER4FQMHOXSP5XGSAK5JRTVLWJUJHLAI6NTGCIWBYLBH2F4QRAFXN"
ORIGIN = "https://quotes.example.test"


class _MockFacilitator:
    async def verify(self, verify_input: VerifyInput) -> VerifyResultValid:
        nonce = str(verify_input.payment.get("nonce", "li-1"))
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResultOk:
        return SettleResultOk(settled=True, tx_hash="b" * 64)


async def main() -> dict[str, Any]:
    signer = Ed25519Signer.generate(key_id="demo-key")

    async def _sign(body: dict[str, Any]) -> dict[str, Any]:
        return sign_receipt(body, signer)

    paywall = create_paywall(
        PaywallConfig(
            amount="10000",
            asset=ASSET,
            pay_to=PAYEE,
            network="testnet",
            facilitator=_MockFacilitator(),  # type: ignore[arg-type]
            receipt_signer=_sign,
        )
    )

    async def _app(scope: Any, receive: Any, send: Any) -> None:
        await send(
            {
                "type": "http.response.start",
                "status": 200,
                "headers": [(b"content-type", b"application/json")],
            }
        )
        await send(
            {"type": "http.response.body", "body": b'{"pair":"XLM/USDC","bid":"0.12"}'}
        )

    nonce_seq = [0]

    async def _payer(offer: PaymentOffer, request: httpx.Request) -> str:
        nonce_seq[0] += 1
        return base64.b64encode(
            json.dumps({"nonce": f"li-{nonce_seq[0]}"}).encode()
        ).decode("ascii")

    tracker = SpendTracker()
    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_payer,
            policy=create_policy_engine({"budgets": {"daily": "15000"}}),
            verifier=Ed25519Verifier.for_signer(signer),
            transport=httpx.ASGITransport(app=PaywallASGIMiddleware(_app, paywall)),
            spend_tracker=tracker,
        )
    )
    tool = create_llamaindex_paid_fetch_tool(executor)
    cb_handler = TollwayLlamaIndexCallbackHandler(tracker)

    turn = [0]

    def _next(*args: Any, **kwargs: Any) -> ChatMessage:
        turn[0] += 1
        if turn[0] == 1:
            return ChatMessage(
                role=MessageRole.ASSISTANT,
                blocks=[
                    ToolCallBlock(
                        tool_call_id="li-1",
                        tool_name="paid_fetch",
                        tool_kwargs={"url": f"{ORIGIN}/latest"},
                    )
                ],
            )
        return ChatMessage(
            role=MessageRole.ASSISTANT,
            blocks=[TextBlock(text="Quote fetched and paid.")],
        )

    agent = FunctionAgent(
        tools=[tool],
        llm=MockFunctionCallingLLM(
            callback_manager=CallbackManager([cb_handler]),
            response_generator=_next,
        ),
        streaming=False,
    )
    out = await agent.run(user_msg="Get the latest XLM/USDC quote")
    parsed: dict[str, Any] = json.loads(out.tool_calls[0].tool_output.content)
    print("LlamaIndex paid_fetch result:", parsed)
    print("Spend tracked:", cb_handler.spend_summary())
    return parsed


if __name__ == "__main__":
    asyncio.run(main())
