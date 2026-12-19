from __future__ import annotations

from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from typing import Any, Protocol

from tollway.mcp.server import (
    MCP_PAYMENT_META_KEY,
    MCP_PAYMENT_RESPONSE_META_KEY,
    MCP_TOLLWAY_RECEIPT_META_KEY,
)

X402_MCP_PAYMENT_META_KEY = MCP_PAYMENT_META_KEY
X402_MCP_PAYMENT_RESPONSE_META_KEY = MCP_PAYMENT_RESPONSE_META_KEY
TOLLWAY_MCP_RECEIPT_META_KEY = MCP_TOLLWAY_RECEIPT_META_KEY


class McpClientLike(Protocol):
    async def call_tool(
        self, name: str, arguments: dict[str, Any] | None = None, **kwargs: Any
    ) -> Any: ...


@dataclass
class TollwayMcpCallResult:
    result: Any
    paid: bool
    receipt: dict[str, Any] | None = None


def _is_payment_required(result: Any) -> dict[str, Any] | None:
    if not isinstance(result, dict):
        return None
    if not result.get("isError"):
        return None
    sc = result.get("structuredContent")
    if isinstance(sc, dict) and isinstance(sc.get("accepts"), list):
        return sc
    return None


class TollwayMcpClient:
    def __init__(
        self,
        client: McpClientLike,
        *,
        pay: Callable[[dict[str, Any]], Awaitable[dict[str, Any]]],
    ) -> None:
        self._client = client
        self._pay = pay

    async def call_tool(
        self, name: str, arguments: dict[str, Any] | None = None, **kwargs: Any
    ) -> TollwayMcpCallResult:
        first = await self._client.call_tool(name, arguments, **kwargs)
        required = _is_payment_required(first)
        if required is None:
            return TollwayMcpCallResult(result=first, paid=False)

        payment = await self._pay(required)
        meta = dict(kwargs.get("_meta") or {})
        meta[MCP_PAYMENT_META_KEY] = payment
        kwargs["_meta"] = meta
        second = await self._client.call_tool(name, arguments, **kwargs)
        receipt = None
        if isinstance(second, dict):
            m = second.get("_meta")
            if isinstance(m, dict) and isinstance(
                m.get(MCP_TOLLWAY_RECEIPT_META_KEY), dict
            ):
                receipt = m.get(MCP_TOLLWAY_RECEIPT_META_KEY)
        return TollwayMcpCallResult(result=second, paid=True, receipt=receipt)


def create_tollway_mcp_client(
    client: McpClientLike,
    *,
    pay: Callable[[dict[str, Any]], Awaitable[dict[str, Any]]],
) -> TollwayMcpClient:
    return TollwayMcpClient(client, pay=pay)
