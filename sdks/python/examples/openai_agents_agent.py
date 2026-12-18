"""OpenAI Agents SDK agent calling a Tollway-gated API within budget (#427).

Runs offline against an in-process ASGI Paywall and mock facilitator using a
deterministic ``Model`` test double.
"""

from __future__ import annotations

import asyncio
import base64
import json
from collections.abc import AsyncIterator
from typing import Any

import httpx
from agents import Agent, ModelResponse, RunConfig, Runner, Usage
from agents.items import TResponseOutputItem
from agents.models.interface import Model, ModelTracing
from openai.types.responses import (
    ResponseFunctionToolCall,
    ResponseOutputMessage,
    ResponseOutputText,
)

from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import (
    SettleInput,
    SettleResultOk,
    VerifyInput,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.integrations import PaidFetchConfig, PaidFetchExecutor, SpendTracker
from tollway.integrations.openai_agents import (
    TollwayRunHooks,
    create_openai_agents_paid_fetch_tool,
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
        nonce = str(verify_input.payment.get("nonce", "oa-1"))
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResultOk:
        return SettleResultOk(settled=True, tx_hash="c" * 64)


class _DemoModel(Model):
    def __init__(self, url: str) -> None:
        self._url = url
        self._turn = 0

    async def get_response(
        self,
        system_instructions: str | None,
        input: Any,
        model_settings: Any,
        tools: Any,
        output_schema: Any,
        handoffs: Any,
        tracing: ModelTracing,
        *,
        previous_response_id: str | None,
        conversation_id: str | None,
        prompt: Any,
    ) -> ModelResponse:
        self._turn += 1
        items: list[TResponseOutputItem]
        if self._turn == 1:
            items = [
                ResponseFunctionToolCall(
                    id="fc_1",
                    call_id="call_1",
                    name="paid_fetch",
                    arguments=json.dumps({"url": self._url}),
                    type="function_call",
                )
            ]
        else:
            items = [
                ResponseOutputMessage(
                    id="msg_1",
                    role="assistant",
                    status="completed",
                    type="message",
                    content=[
                        ResponseOutputText(
                            text="Quote fetched and paid.",
                            type="output_text",
                            annotations=[],
                        )
                    ],
                )
            ]
        return ModelResponse(output=items, usage=Usage(), response_id=f"r_{self._turn}")

    def stream_response(self, *args: Any, **kwargs: Any) -> AsyncIterator[Any]:
        raise NotImplementedError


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
            json.dumps({"nonce": f"oa-{nonce_seq[0]}"}).encode()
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
    tool = create_openai_agents_paid_fetch_tool(executor)
    hooks = TollwayRunHooks(tracker)
    agent = Agent(name="QuotesAgent", instructions="Fetch paid quotes.", tools=[tool])
    await Runner.run(
        agent,
        input="Get the latest XLM/USDC quote",
        hooks=hooks,
        run_config=RunConfig(
            model=_DemoModel(f"{ORIGIN}/latest"), tracing_disabled=True
        ),
    )
    summary = hooks.spend_summary()
    print("OpenAI Agents spend tracked:", summary)
    return summary


if __name__ == "__main__":
    asyncio.run(main())
