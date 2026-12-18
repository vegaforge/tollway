"""OpenAI Agents SDK integration for Tollway (#427).

Install with ``pip install 'vegaforge-tollway[openai-agents]'``.
"""

from __future__ import annotations

import json
from typing import Any

from agents import Agent, FunctionTool, RunContextWrapper, RunHooks, Tool
from agents.tool_context import ToolContext
from agents.tracing import custom_span

from ._base import (
    PaidFetchConfig,
    PaidFetchExecutor,
    SpendTracker,
    create_paid_fetch_executor,
)

_PAID_FETCH_JSON_SCHEMA: dict[str, Any] = {
    "type": "object",
    "properties": {
        "url": {"type": "string", "description": "The http or https URL to fetch."},
        "method": {
            "type": "string",
            "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"],
            "description": "HTTP method. Defaults to GET.",
        },
        "headers": {
            "type": "object",
            "additionalProperties": {"type": "string"},
            "description": "Optional request headers (payment/auth headers refused).",
        },
        "body": {
            "type": "string",
            "description": "Optional request body for non-GET methods.",
        },
    },
    "required": ["url"],
    "additionalProperties": False,
}


class TollwayRunHooks(RunHooks[Any]):
    """OpenAI Agents SDK ``RunHooks`` exposing cumulative Tollway spend to tracing."""

    def __init__(self, tracker: SpendTracker) -> None:
        self.tracker = tracker
        self.trace_events: list[dict[str, Any]] = []

    def spend_summary(self) -> dict[str, Any]:
        """Return the current spend-so-far snapshot."""
        return self.tracker.snapshot()

    async def on_tool_end(
        self,
        context: RunContextWrapper[Any],
        agent: Agent[Any],
        tool: Tool,
        result: object,
    ) -> None:
        """Record spend-so-far metadata in tracing spans after each tool call."""
        parsed: dict[str, Any] | None = None
        if isinstance(result, str):
            try:
                cand = json.loads(result)
                if isinstance(cand, dict):
                    parsed = cand
            except ValueError:
                parsed = None
        snapshot = self.tracker.snapshot()
        with custom_span(
            name="tollway.spend",
            data={
                "agent": agent.name,
                "tool": tool.name,
                "paid_calls": snapshot["paidCalls"],
                "totals_by_asset": snapshot["totalsByAsset"],
                "receipt_ids": snapshot["receiptIds"],
            },
        ):
            pass
        self.trace_events.append(
            {
                "phase": "tool_end",
                "agent": agent.name,
                "tool": tool.name,
                "spend_so_far": snapshot,
                "status": parsed.get("status") if parsed else None,
                "receipt": parsed.get("receipt") if parsed else None,
                "rule": parsed.get("rule") if parsed else None,
            }
        )

    async def on_agent_end(
        self,
        context: RunContextWrapper[Any],
        agent: Agent[Any],
        output: Any,
    ) -> None:
        self.trace_events.append(
            {
                "phase": "agent_end",
                "agent": agent.name,
                "spend_so_far": self.tracker.snapshot(),
            }
        )


def create_openai_agents_paid_fetch_tool(
    config: PaidFetchConfig | PaidFetchExecutor,
    *,
    name: str = "paid_fetch",
) -> FunctionTool:
    """Create an OpenAI Agents ``FunctionTool`` backed by a Tollway paying client."""
    executor = (
        config
        if isinstance(config, PaidFetchExecutor)
        else create_paid_fetch_executor(config)
    )

    async def _invoke(ctx: ToolContext[Any], args_json: str) -> str:
        try:
            args = json.loads(args_json) if args_json else {}
        except ValueError as exc:
            return json.dumps(
                {
                    "status": "blocked",
                    "rule": "invalid-arguments",
                    "detail": f"tool arguments were not valid JSON: {exc}",
                }
            )
        if not isinstance(args, dict) or not isinstance(args.get("url"), str):
            return json.dumps(
                {
                    "status": "blocked",
                    "rule": "invalid-arguments",
                    "detail": "tool arguments must be an object with a string url",
                }
            )
        result = await executor.execute(
            args["url"],
            method=str(args.get("method", "GET")),
            headers=args.get("headers"),
            body=args.get("body"),
        )
        return result.to_json()

    return FunctionTool(
        name=name,
        description=executor.description,
        params_json_schema=_PAID_FETCH_JSON_SCHEMA,
        on_invoke_tool=_invoke,
        strict_json_schema=False,
    )


__all__ = [
    "TollwayRunHooks",
    "create_openai_agents_paid_fetch_tool",
]
