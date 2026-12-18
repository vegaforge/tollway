"""LangChain agent calling a Tollway-gated API within a daily budget (#427).

Runs offline against an in-process ASGI Paywall and mock facilitator using
LangChain's ``GenericFakeChatModel``. Swap ``GenericFakeChatModel`` for any
tool-calling chat model and pass a real Stellar payer for production.
"""

from __future__ import annotations

import asyncio
import base64
import json
from typing import Any

import httpx
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage

from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.integrations import PaidFetchConfig, PaidFetchExecutor, SpendTracker
from tollway.integrations.langchain import (
    TollwaySpendCallbackHandler,
    create_langchain_paid_fetch_tool,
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
        nonce = str(verify_input.payment.get("nonce", "lc-1"))
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResultOk:
        return SettleResultOk(settled=True, tx_hash="a" * 64)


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
            json.dumps({"nonce": f"lc-{nonce_seq[0]}"}).encode()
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
    tool = create_langchain_paid_fetch_tool(executor)
    callbacks = TollwaySpendCallbackHandler(tracker)

    model = GenericFakeChatModel(
        messages=iter(
            [
                AIMessage(
                    content="",
                    tool_calls=[
                        {
                            "name": "paid_fetch",
                            "args": {"url": f"{ORIGIN}/latest"},
                            "id": "call-1",
                        }
                    ],
                )
            ]
        )
    )
    msg = await model.ainvoke("Get the latest XLM/USDC quote")
    assert isinstance(msg, AIMessage)
    raw = await tool.ainvoke(
        msg.tool_calls[0]["args"], config={"callbacks": [callbacks]}
    )
    result: dict[str, Any] = json.loads(raw)
    print("LangChain paid_fetch result:", result)
    print("Spend tracked:", callbacks.spend_summary())
    return result


if __name__ == "__main__":
    asyncio.run(main())
