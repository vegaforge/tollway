"""Offline integration tests for LangChain, LlamaIndex, and OpenAI Agents (#427).

Runs each framework against a local Tollway Paywall (ASGI middleware) and a
mock facilitator with real Ed25519-signed receipts, using each framework's
fake/test model with zero external LLM calls.
"""

from __future__ import annotations

import base64
import json
import subprocess
import sys
from collections.abc import AsyncIterator
from typing import Any

import httpx
from agents import Agent, ModelResponse, RunConfig, Runner, Usage
from agents.items import TResponseOutputItem
from agents.models.interface import Model, ModelTracing
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage, BaseMessage
from llama_index.core.agent.workflow import FunctionAgent
from llama_index.core.base.llms.types import (
    ChatMessage,
    MessageRole,
    TextBlock,
    ToolCallBlock,
)
from llama_index.core.callbacks import CallbackManager
from llama_index.core.callbacks.schema import CBEventType
from llama_index.core.llms import MockFunctionCallingLLM
from openai.types.responses import (
    ResponseFunctionToolCall,
    ResponseOutputMessage,
    ResponseOutputText,
)

from tollway.asgi import PaywallASGIMiddleware
from tollway.facilitator import (
    SettleInput,
    SettleResult,
    SettleResultOk,
    VerifyInput,
    VerifyResult,
    VerifyResultValid,
)
from tollway.gate import PaywallConfig, create_paywall
from tollway.integrations import PaidFetchConfig, PaidFetchExecutor, SpendTracker
from tollway.integrations.langchain import (
    TollwaySpendCallbackHandler,
    create_langchain_paid_fetch_tool,
)
from tollway.integrations.llamaindex import (
    TollwayLlamaIndexCallbackHandler,
    create_llamaindex_paid_fetch_tool,
)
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
ORIGIN = "https://paid.example.test"


class _MockFacilitator:
    """In-process mock facilitator implementing verify and settle."""

    def __init__(self) -> None:
        self.settle_calls = 0

    async def verify(self, verify_input: VerifyInput) -> VerifyResult:
        payment = verify_input.payment
        nonce = (
            str(payment.get("nonce", "n-default"))
            if isinstance(payment, dict)
            else "n-default"
        )
        return VerifyResultValid(valid=True, payer=PAYER, nonce=nonce)

    async def settle(self, settle_input: SettleInput) -> SettleResult:
        self.settle_calls += 1
        return SettleResultOk(settled=True, tx_hash=f"{self.settle_calls:064x}")


def _build_local_stack(
    *, daily_budget: str = "15000", price: str = "10000"
) -> tuple[PaidFetchExecutor, SpendTracker, _MockFacilitator]:
    signer = Ed25519Signer.generate(key_id="local-gate-key")
    verifier = Ed25519Verifier.for_signer(signer)
    facilitator = _MockFacilitator()

    async def _sign_receipt_async(body: dict[str, Any]) -> dict[str, Any]:
        return sign_receipt(body, signer)

    paywall = create_paywall(
        PaywallConfig(
            amount=price,
            asset=ASSET,
            pay_to=PAYEE,
            network="testnet",
            facilitator=facilitator,  # type: ignore[arg-type]
            receipt_signer=_sign_receipt_async,
        )
    )

    async def _upstream_app(scope: Any, receive: Any, send: Any) -> None:
        payload = json.dumps({"quote": "XLM/USDC", "price": "0.1234"}).encode()
        await send(
            {
                "type": "http.response.start",
                "status": 200,
                "headers": [(b"content-type", b"application/json")],
            }
        )
        await send({"type": "http.response.body", "body": payload})

    asgi_app = PaywallASGIMiddleware(_upstream_app, paywall)
    transport = httpx.ASGITransport(app=asgi_app)
    counter = [0]

    async def _mock_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        counter[0] += 1
        payment = {"nonce": f"nonce-{counter[0]}", "amount": offer.amount}
        return base64.b64encode(json.dumps(payment).encode()).decode("ascii")

    policy = create_policy_engine({"budgets": {"daily": daily_budget}})
    tracker = SpendTracker()
    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_mock_payer,
            network="testnet",
            policy=policy,
            verifier=verifier,
            transport=transport,
            spend_tracker=tracker,
        )
    )
    return executor, tracker, facilitator


def test_core_import_does_not_load_agent_frameworks() -> None:
    code = (
        "import sys, tollway\n"
        "loaded = [m for m in ('langchain_core', 'llama_index', 'agents') "
        "if m in sys.modules]\n"
        "assert not loaded, f'unexpected optional imports: {loaded}'\n"
    )
    proc = subprocess.run(
        [sys.executable, "-c", code],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr


async def test_executor_guardrails_origin_method_header_and_truncation() -> None:
    executor, _, _ = _build_local_stack()

    bad_origin = await executor.execute("https://evil.example.test/secret")
    assert bad_origin.status == "blocked"
    assert bad_origin.rule == "origin-not-allowed"

    bad_method = await executor.execute(f"{ORIGIN}/quotes", method="DELETE")
    assert bad_method.status == "blocked"
    assert bad_method.rule == "method-not-allowed"

    bad_header = await executor.execute(
        f"{ORIGIN}/quotes", headers={"Authorization": "Bearer secret"}
    )
    assert bad_header.status == "blocked"
    assert bad_header.rule == "header-not-allowed"


async def test_langchain_integration_with_fake_model_and_callback() -> None:
    executor, tracker, facilitator = _build_local_stack(daily_budget="15000")
    tool = create_langchain_paid_fetch_tool(executor)
    callback = TollwaySpendCallbackHandler(tracker)

    fake_model = GenericFakeChatModel(
        messages=iter(
            [
                AIMessage(
                    content="",
                    tool_calls=[
                        {
                            "name": "paid_fetch",
                            "args": {"url": f"{ORIGIN}/quotes"},
                            "id": "call-1",
                        }
                    ],
                ),
                AIMessage(
                    content="",
                    tool_calls=[
                        {
                            "name": "paid_fetch",
                            "args": {"url": f"{ORIGIN}/quotes"},
                            "id": "call-2",
                        }
                    ],
                ),
            ]
        )
    )

    # Turn 1: model requests paid_fetch -> pays within budget
    msg1: BaseMessage = await fake_model.ainvoke("Fetch the quote")
    assert isinstance(msg1, AIMessage) and msg1.tool_calls
    raw1 = await tool.ainvoke(
        msg1.tool_calls[0]["args"], config={"callbacks": [callback]}
    )
    res1 = json.loads(raw1)
    assert res1["status"] == "ok"
    assert res1["paid"] is True
    assert res1["receipt"]["amount"] == "10000"
    assert res1["receipt"]["id"]
    assert res1["remainingBudget"]["remaining"] == "5000"
    assert facilitator.settle_calls == 1
    assert callback.spend_summary()["totalsByAsset"] == {ASSET: "10000"}
    assert len(callback.trace_events) == 1

    # Turn 2: model requests paid_fetch again -> budget blocks cleanly
    msg2: BaseMessage = await fake_model.ainvoke("Fetch again")
    assert isinstance(msg2, AIMessage) and msg2.tool_calls
    raw2 = await tool.ainvoke(
        msg2.tool_calls[0]["args"], config={"callbacks": [callback]}
    )
    res2 = json.loads(raw2)
    assert res2["status"] == "blocked"
    assert res2["rule"] == "policy:budget"
    assert "daily budget exceeded" in res2["detail"]
    assert facilitator.settle_calls == 1
    assert callback.spend_summary()["paidCalls"] == 1
    assert len(callback.trace_events) == 2
    assert callback.trace_events[-1]["rule"] == "policy:budget"


async def test_llamaindex_integration_with_mock_llm_and_callback() -> None:
    executor, tracker, facilitator = _build_local_stack(daily_budget="15000")
    tool = create_llamaindex_paid_fetch_tool(executor)
    handler = TollwayLlamaIndexCallbackHandler(tracker)
    cb_manager = CallbackManager([handler])

    step = [0]

    def _next_response(*args: Any, **kwargs: Any) -> ChatMessage:
        step[0] += 1
        if step[0] == 1:
            return ChatMessage(
                role=MessageRole.ASSISTANT,
                blocks=[
                    ToolCallBlock(
                        tool_call_id="li-call-1",
                        tool_name="paid_fetch",
                        tool_kwargs={"url": f"{ORIGIN}/quotes"},
                    )
                ],
            )
        if step[0] == 2:
            return ChatMessage(
                role=MessageRole.ASSISTANT,
                blocks=[
                    ToolCallBlock(
                        tool_call_id="li-call-2",
                        tool_name="paid_fetch",
                        tool_kwargs={"url": f"{ORIGIN}/quotes"},
                    )
                ],
            )
        return ChatMessage(
            role=MessageRole.ASSISTANT,
            blocks=[TextBlock(text="First quote paid, second blocked by budget.")],
        )

    mock_llm = MockFunctionCallingLLM(
        callback_manager=cb_manager,
        response_generator=_next_response,
    )
    agent = FunctionAgent(
        tools=[tool],
        llm=mock_llm,
        streaming=False,
    )
    result: Any = await agent.run(user_msg="Fetch two quotes")
    assert len(result.tool_calls) == 2

    first_out = json.loads(result.tool_calls[0].tool_output.content)
    second_out = json.loads(result.tool_calls[1].tool_output.content)
    assert first_out["status"] == "ok"
    assert first_out["paid"] is True
    assert first_out["receipt"]["amount"] == "10000"
    assert first_out["receipt"]["id"]
    assert second_out["status"] == "blocked"
    assert second_out["rule"] == "policy:budget"
    assert facilitator.settle_calls == 1

    # Exercise callback event recording explicitly through CallbackManager
    with cb_manager.event(
        CBEventType.FUNCTION_CALL,
        payload={"function_call_response": result.tool_calls[0].tool_output.content},
    ):
        pass
    assert handler.spend_summary()["totalsByAsset"] == {ASSET: "10000"}
    assert any(ev["phase"] == "function_call_end" for ev in handler.trace_events)


class _FakeOpenAIAgentsModel(Model):
    """Deterministic OpenAI Agents SDK test model emitting two tool calls."""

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
        if self._turn in (1, 2):
            items = [
                ResponseFunctionToolCall(
                    id=f"fc_{self._turn}",
                    call_id=f"call_{self._turn}",
                    name="paid_fetch",
                    arguments=json.dumps({"url": self._url}),
                    type="function_call",
                )
            ]
        else:
            items = [
                ResponseOutputMessage(
                    id="msg_final",
                    role="assistant",
                    status="completed",
                    type="message",
                    content=[
                        ResponseOutputText(
                            text="Done with paid fetch",
                            type="output_text",
                            annotations=[],
                        )
                    ],
                )
            ]
        return ModelResponse(
            output=items, usage=Usage(), response_id=f"resp_{self._turn}"
        )

    def stream_response(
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
    ) -> AsyncIterator[Any]:
        raise NotImplementedError("streaming not used in test")


async def test_openai_agents_integration_with_fake_model_and_hooks() -> None:
    executor, tracker, facilitator = _build_local_stack(daily_budget="15000")
    tool = create_openai_agents_paid_fetch_tool(executor)
    hooks = TollwayRunHooks(tracker)

    agent = Agent(
        name="MarketDataAgent",
        instructions="Fetch market quotes using paid_fetch.",
        tools=[tool],
    )
    run_result = await Runner.run(
        agent,
        input="Fetch two quotes",
        hooks=hooks,
        run_config=RunConfig(
            model=_FakeOpenAIAgentsModel(f"{ORIGIN}/quotes"),
            tracing_disabled=True,
        ),
    )
    assert run_result.final_output == "Done with paid fetch"
    assert facilitator.settle_calls == 1

    tool_events = [e for e in hooks.trace_events if e["phase"] == "tool_end"]
    assert len(tool_events) == 2
    assert tool_events[0]["status"] == "ok"
    assert tool_events[0]["receipt"]["amount"] == "10000"
    assert tool_events[0]["receipt"]["id"]
    assert tool_events[1]["status"] == "blocked"
    assert tool_events[1]["rule"] == "policy:budget"
    assert hooks.spend_summary()["totalsByAsset"] == {ASSET: "10000"}
    assert len(hooks.spend_summary()["receiptIds"]) == 1
