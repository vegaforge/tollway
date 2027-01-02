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
import pytest
from agents import Agent, ModelResponse, RunConfig, Runner, Usage
from agents.items import TResponseOutputItem
from agents.models.interface import Model, ModelTracing
from agents.tool_context import ToolContext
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


def _x402_challenge_header(price: str = "10000") -> str:
    payload = {
        "x402Version": 2,
        "resource": {"url": f"{ORIGIN}/quotes"},
        "accepts": [
            {
                "scheme": "exact",
                "network": "stellar:testnet",
                "asset": ASSET,
                "amount": price,
                "payTo": PAYEE,
                "maxTimeoutSeconds": 60,
            }
        ],
    }
    return base64.b64encode(json.dumps(payload).encode()).decode("ascii")


async def _invoke_through_framework(
    framework: str,
    executor: PaidFetchExecutor,
    args: dict[str, Any],
) -> dict[str, Any]:
    if framework == "langchain":
        tool = create_langchain_paid_fetch_tool(executor)
        raw = await tool.ainvoke(args)
        parsed: dict[str, Any] = json.loads(raw)
        return parsed
    if framework == "llamaindex":
        li_tool = create_llamaindex_paid_fetch_tool(executor)
        output = await li_tool.acall(**args)
        parsed_li: dict[str, Any] = json.loads(output.content)
        return parsed_li
    if framework == "openai_agents":
        oa_tool = create_openai_agents_paid_fetch_tool(executor)
        args_json = json.dumps(args)
        ctx: ToolContext[Any] = ToolContext(
            context=None,
            usage=Usage(),
            tool_name="paid_fetch",
            tool_call_id="call-test",
            tool_arguments=args_json,
        )
        raw_oa = await oa_tool.on_invoke_tool(ctx, args_json)
        parsed_oa: dict[str, Any] = json.loads(raw_oa)
        return parsed_oa
    raise AssertionError(f"unknown framework {framework!r}")


@pytest.mark.parametrize("framework", ["langchain", "llamaindex", "openai_agents"])
@pytest.mark.parametrize(
    ("failure_mode", "expected_rule"),
    [
        ("missing-receipt-200", "missing-receipt"),
        ("missing-receipt-500", "missing-receipt"),
        ("redirect-after-payment", "redirect-after-payment"),
        ("transport-error", "transport-error"),
        ("invalid-receipt", "invalid-receipt"),
    ],
)
async def test_unknown_outcome_commits_reservation_across_frameworks(
    framework: str, failure_mode: str, expected_rule: str
) -> None:
    from tollway.headers import TOLLWAY_RECEIPT_HEADER, encode_header
    from tollway.receipt import build_receipt

    trusted_signer = Ed25519Signer.generate(key_id="trusted-key")
    untrusted_signer = Ed25519Signer.generate(key_id="untrusted-key")
    verifier = Ed25519Verifier.for_signer(trusted_signer)
    now_ms = [1_700_000_000_000]
    policy = create_policy_engine(
        {"budgets": {"daily": "15000"}}, clock=lambda: now_ms[0]
    )

    forged_receipt = sign_receipt(
        build_receipt(
            id="rcpt-bad",
            payer=PAYER,
            payee=PAYEE,
            amount="10000",
            asset=ASSET,
            resource=f"{ORIGIN}/quotes",
            model="x402",
            settlement={"kind": "transaction", "txHash": "b" * 64},
            network="testnet",
            issued_at="2026-12-18T10:00:00.000Z",
        ),
        untrusted_signer,
    )

    def _handler(request: httpx.Request) -> httpx.Response:
        if "payment-signature" not in request.headers:
            return httpx.Response(
                402,
                headers={"PAYMENT-REQUIRED": _x402_challenge_header("10000")},
            )
        if failure_mode == "missing-receipt-200":
            return httpx.Response(200, text='{"data":"ok"}')
        if failure_mode == "missing-receipt-500":
            return httpx.Response(500, text="upstream failed")
        if failure_mode == "redirect-after-payment":
            return httpx.Response(
                302, headers={"Location": "https://other.example.test/next"}
            )
        if failure_mode == "transport-error":
            raise httpx.ReadTimeout("timeout after signed payment sent")
        if failure_mode == "invalid-receipt":
            return httpx.Response(
                200,
                headers={TOLLWAY_RECEIPT_HEADER: encode_header(forged_receipt)},
                text='{"data":"unverified"}',
            )
        raise AssertionError(failure_mode)

    async def _mock_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        return base64.b64encode(b'{"nonce":"n1"}').decode("ascii")

    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_mock_payer,
            network="testnet",
            policy=policy,
            verifier=verifier,
            transport=httpx.MockTransport(_handler),
        )
    )

    first = await _invoke_through_framework(
        framework, executor, {"url": f"{ORIGIN}/quotes"}
    )
    assert first["status"] == "outcome-unknown"
    assert first["paid"] is False
    assert first["rule"] == expected_rule
    assert first["remainingBudget"]["remaining"] == "5000"

    # Advance past the reservation TTL to verify spend stays committed and never
    # leaks back into available budget.
    now_ms[0] += 600_000
    assert policy.headroom(ASSET, PAYEE).headroom == "5000"

    second = await _invoke_through_framework(
        framework, executor, {"url": f"{ORIGIN}/quotes"}
    )
    assert second["status"] == "blocked"
    assert second["rule"] == "policy:budget"


class _CountingByteStream(httpx.AsyncByteStream):
    def __init__(self, chunk_size: int, chunk_count: int) -> None:
        self._chunk = b"a" * chunk_size
        self._chunk_count = chunk_count
        self.chunks_yielded = 0
        self.closed = False

    async def __aiter__(self) -> AsyncIterator[bytes]:
        for _ in range(self._chunk_count):
            self.chunks_yielded += 1
            yield self._chunk

    async def aclose(self) -> None:
        self.closed = True


@pytest.mark.parametrize("framework", ["langchain", "llamaindex", "openai_agents"])
async def test_streaming_body_stops_early_across_frameworks(framework: str) -> None:
    stream = _CountingByteStream(chunk_size=1_024, chunk_count=500)

    class _StreamTransport(httpx.AsyncBaseTransport):
        async def handle_async_request(self, request: httpx.Request) -> httpx.Response:
            return httpx.Response(
                200,
                headers={"content-type": "text/plain"},
                stream=stream,
            )

    async def _unused_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        raise AssertionError("free 200 should not call payer")

    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_unused_payer,
            max_body_bytes=64,
            max_download_bytes=2_048,
            transport=_StreamTransport(),
        )
    )

    result = await _invoke_through_framework(
        framework, executor, {"url": f"{ORIGIN}/large"}
    )
    assert result["status"] == "ok"
    assert result["truncated"] is True
    assert len(result["body"].encode("utf-8")) == 64
    assert stream.chunks_yielded <= 2
    assert stream.closed is True


async def test_hard_download_ceiling_caps_stream_below_max_body_bytes() -> None:
    stream = _CountingByteStream(chunk_size=64, chunk_count=200)

    class _StreamTransport(httpx.AsyncBaseTransport):
        async def handle_async_request(self, request: httpx.Request) -> httpx.Response:
            return httpx.Response(200, stream=stream)

    async def _unused_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        raise AssertionError("unused")

    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_unused_payer,
            max_body_bytes=512,
            max_download_bytes=128,
            transport=_StreamTransport(),
        )
    )
    result = await executor.execute(f"{ORIGIN}/huge")
    assert result.status == "ok"
    assert result.truncated is True
    assert len(result.body.encode("utf-8")) == 128
    assert stream.chunks_yielded <= 2
    assert stream.closed is True


@pytest.mark.parametrize("framework", ["langchain", "llamaindex", "openai_agents"])
async def test_request_body_size_limit_across_frameworks(framework: str) -> None:
    seen_requests = 0

    def _handler(request: httpx.Request) -> httpx.Response:
        nonlocal seen_requests
        seen_requests += 1
        return httpx.Response(200, text="accepted")

    async def _unused_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        raise AssertionError("unused")

    executor = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_unused_payer,
            methods=("GET", "POST"),
            max_request_body_bytes=64,
            transport=httpx.MockTransport(_handler),
        )
    )

    blocked = await _invoke_through_framework(
        framework,
        executor,
        {"url": f"{ORIGIN}/submit", "method": "POST", "body": "x" * 65},
    )
    assert blocked["status"] == "blocked"
    assert blocked["rule"] == "request-body-too-large"
    assert seen_requests == 0

    allowed = await _invoke_through_framework(
        framework,
        executor,
        {"url": f"{ORIGIN}/submit", "method": "POST", "body": "x" * 64},
    )
    assert allowed["status"] == "ok"
    assert allowed["httpStatus"] == 200
    assert seen_requests == 1


async def test_pre_payment_redirect_and_payer_error_preserve_budget() -> None:
    policy = create_policy_engine({"budgets": {"daily": "15000"}})

    def _redirect_handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(302, headers={"Location": "https://other.example.test/"})

    async def _failing_payer(offer: PaymentOffer, request: httpx.Request) -> str:
        raise RuntimeError("local signing key unavailable")

    redirect_exec = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_failing_payer,
            policy=policy,
            transport=httpx.MockTransport(_redirect_handler),
        )
    )
    red = await redirect_exec.execute(f"{ORIGIN}/redirect")
    assert red.status == "blocked"
    assert red.rule == "redirect-not-allowed"
    assert policy.headroom(ASSET, PAYEE).headroom == "15000"

    def _challenge_handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(
            402, headers={"PAYMENT-REQUIRED": _x402_challenge_header("10000")}
        )

    signer_fail_exec = PaidFetchExecutor(
        PaidFetchConfig(
            allowed_origins=[ORIGIN],
            payer=_failing_payer,
            policy=policy,
            transport=httpx.MockTransport(_challenge_handler),
        )
    )
    with pytest.raises(RuntimeError, match="local signing key unavailable"):
        await signer_fail_exec.execute(f"{ORIGIN}/quotes")
    # Reservation must be released when signing failed before sending payment.
    assert policy.headroom(ASSET, PAYEE).headroom == "15000"
