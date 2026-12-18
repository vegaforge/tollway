"""LangChain integration for Tollway (#427).

Install with ``pip install 'vegaforge-tollway[langchain]'``.
"""

from __future__ import annotations

import json
from typing import Any
from uuid import UUID

from langchain_core.callbacks import BaseCallbackHandler
from langchain_core.tools import StructuredTool
from pydantic import BaseModel, Field

from ._base import (
    PaidFetchConfig,
    PaidFetchExecutor,
    SpendTracker,
    create_paid_fetch_executor,
)


class PaidFetchArgs(BaseModel):
    """Input schema for the LangChain ``paid_fetch`` tool."""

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


class TollwaySpendCallbackHandler(BaseCallbackHandler):
    """LangChain callback handler that exposes cumulative Tollway spend to tracing."""

    def __init__(self, tracker: SpendTracker) -> None:
        super().__init__()
        self.tracker = tracker
        self.trace_events: list[dict[str, Any]] = []

    def spend_summary(self) -> dict[str, Any]:
        """Return the current spend-so-far snapshot."""
        return self.tracker.snapshot()

    def on_tool_end(
        self,
        output: Any,
        *,
        run_id: UUID,
        parent_run_id: UUID | None = None,
        **kwargs: Any,
    ) -> None:
        """Record spend-so-far metadata on every completed LangChain tool run."""
        parsed: dict[str, Any] | None = None
        if isinstance(output, str):
            try:
                candidate = json.loads(output)
                if isinstance(candidate, dict):
                    parsed = candidate
            except ValueError:
                parsed = None
        elif hasattr(output, "content") and isinstance(output.content, str):
            try:
                candidate = json.loads(output.content)
                if isinstance(candidate, dict):
                    parsed = candidate
            except ValueError:
                parsed = None

        snapshot = self.tracker.snapshot()
        event: dict[str, Any] = {
            "run_id": str(run_id),
            "parent_run_id": str(parent_run_id) if parent_run_id else None,
            "spend_so_far": snapshot,
            "status": parsed.get("status") if parsed else None,
            "receipt": parsed.get("receipt") if parsed else None,
            "rule": parsed.get("rule") if parsed else None,
        }
        self.trace_events.append(event)


def create_langchain_paid_fetch_tool(
    config: PaidFetchConfig | PaidFetchExecutor,
    *,
    name: str = "paid_fetch",
) -> StructuredTool:
    """Create a LangChain ``StructuredTool`` backed by a Tollway paying client."""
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

    return StructuredTool.from_function(
        coroutine=_paid_fetch,
        name=name,
        description=executor.description,
        args_schema=PaidFetchArgs,
    )


__all__ = [
    "PaidFetchArgs",
    "TollwaySpendCallbackHandler",
    "create_langchain_paid_fetch_tool",
]
