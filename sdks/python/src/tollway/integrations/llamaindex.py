"""LlamaIndex integration for Tollway (#427).

Install with ``pip install 'vegaforge-tollway[llamaindex]'``.
"""

from __future__ import annotations

import json
from typing import Any

from llama_index.core.callbacks.base_handler import BaseCallbackHandler
from llama_index.core.callbacks.schema import CBEventType
from llama_index.core.tools import FunctionTool
from pydantic import BaseModel, Field

from ._base import (
    PaidFetchConfig,
    PaidFetchExecutor,
    SpendTracker,
    create_paid_fetch_executor,
)


class PaidFetchArgs(BaseModel):
    """Input schema for the LlamaIndex ``paid_fetch`` tool."""

    url: str = Field(description="The http or https URL to fetch.")
    method: str = Field(
        default="GET",
        description="HTTP method (GET, POST, PUT, PATCH, DELETE).",
    )
    headers: dict[str, str] | None = Field(
        default=None,
        description="Optional request headers (payment/auth headers are refused).",
    )
    body: str | None = Field(
        default=None,
        description="Optional request body for non-GET methods.",
    )


class TollwayLlamaIndexCallbackHandler(BaseCallbackHandler):
    """LlamaIndex callback handler exposing cumulative Tollway spend to tracing."""

    def __init__(self, tracker: SpendTracker) -> None:
        super().__init__(event_starts_to_ignore=[], event_ends_to_ignore=[])
        self.tracker = tracker
        self.trace_events: list[dict[str, Any]] = []

    def spend_summary(self) -> dict[str, Any]:
        """Return the current spend-so-far snapshot."""
        return self.tracker.snapshot()

    def start_trace(self, trace_id: str | None = None) -> None:
        self.trace_events.append(
            {
                "phase": "trace_start",
                "trace_id": trace_id,
                "spend_so_far": self.tracker.snapshot(),
            }
        )

    def end_trace(
        self,
        trace_id: str | None = None,
        trace_map: dict[str, list[str]] | None = None,
    ) -> None:
        self.trace_events.append(
            {
                "phase": "trace_end",
                "trace_id": trace_id,
                "spend_so_far": self.tracker.snapshot(),
            }
        )

    def on_event_start(
        self,
        event_type: CBEventType,
        payload: dict[str, Any] | None = None,
        event_id: str = "",
        parent_id: str = "",
        **kwargs: Any,
    ) -> str:
        return event_id

    def on_event_end(
        self,
        event_type: CBEventType,
        payload: dict[str, Any] | None = None,
        event_id: str = "",
        **kwargs: Any,
    ) -> None:
        if event_type != CBEventType.FUNCTION_CALL:
            return
        parsed: dict[str, Any] | None = None
        if payload:
            raw_out = payload.get("function_call_response")
            if isinstance(raw_out, str):
                try:
                    cand = json.loads(raw_out)
                    if isinstance(cand, dict):
                        parsed = cand
                except ValueError:
                    parsed = None
        self.trace_events.append(
            {
                "phase": "function_call_end",
                "event_id": event_id,
                "event_type": str(event_type),
                "spend_so_far": self.tracker.snapshot(),
                "status": parsed.get("status") if parsed else None,
                "receipt": parsed.get("receipt") if parsed else None,
                "rule": parsed.get("rule") if parsed else None,
            }
        )


def create_llamaindex_paid_fetch_tool(
    config: PaidFetchConfig | PaidFetchExecutor,
    *,
    name: str = "paid_fetch",
) -> FunctionTool:
    """Create a LlamaIndex ``FunctionTool`` backed by a Tollway paying client."""
    executor = (
        config
        if isinstance(config, PaidFetchExecutor)
        else create_paid_fetch_executor(config)
    )

    async def _paid_fetch(
        url: str,
        method: str = "GET",
        headers: dict[str, str] | None = None,
        body: str | None = None,
    ) -> str:
        result = await executor.execute(url, method=method, headers=headers, body=body)
        return result.to_json()

    return FunctionTool.from_defaults(
        async_fn=_paid_fetch,
        name=name,
        description=executor.description,
        fn_schema=PaidFetchArgs,
    )


__all__ = [
    "PaidFetchArgs",
    "TollwayLlamaIndexCallbackHandler",
    "create_llamaindex_paid_fetch_tool",
]
