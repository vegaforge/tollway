from __future__ import annotations

import json
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from typing import Any

from tollway.types import PaymentOffer

MCP_PAYMENT_META_KEY = "x402/payment"
MCP_PAYMENT_RESPONSE_META_KEY = "x402/payment-response"
MCP_TOLLWAY_RECEIPT_META_KEY = "tollway/receipt"
MCP_TOOL_CALL_METHOD = "tools/call"


def _resource_for_tool(tool_name: str, resource: str | None) -> str:
    if resource:
        return resource
    return f"mcp://tool/{tool_name}"


def payment_required_result(
    offer: PaymentOffer, message: str = "Payment required"
) -> dict[str, Any]:
    required = {
        "x402Version": 2,
        "error": message,
        "resource": {"url": offer.resource, "description": offer.resource},
        "accepts": [
            {
                "scheme": "exact",
                "network": (
                    "stellar:testnet"
                    if offer.network == "testnet"
                    else "stellar:pubnet"
                ),
                "amount": offer.amount,
                "asset": offer.asset,
                "payTo": offer.pay_to,
                "maxTimeoutSeconds": 60,
            }
        ],
    }
    return {
        "isError": True,
        "structuredContent": required,
        "content": [
            {"type": "text", "text": json.dumps(required, separators=(",", ":"))}
        ],
    }


def with_settlement(
    result: dict[str, Any], receipt: dict[str, Any]
) -> dict[str, Any]:
    meta = dict(result.get("_meta") or {})
    settlement = receipt.get("settlement") or {}
    network = (
        "stellar:testnet"
        if receipt.get("network") == "testnet"
        else "stellar:pubnet"
    )
    meta[MCP_PAYMENT_RESPONSE_META_KEY] = {
        "success": True,
        "transaction": settlement.get("txHash", ""),
        "network": network,
        "payer": receipt.get("payer"),
    }
    meta[MCP_TOLLWAY_RECEIPT_META_KEY] = receipt
    out = dict(result)
    out["_meta"] = meta
    return out


@dataclass
class PaidToolConfig:
    tool_name: str
    offer: PaymentOffer
    resource: str | None = None


def paid_tool(
    config: PaidToolConfig,
    *,
    verify_payment: Callable[
        [dict[str, Any], PaymentOffer], Awaitable[dict[str, Any] | None]
    ],
    settle_payment: Callable[
        [dict[str, Any], PaymentOffer], Awaitable[dict[str, Any]]
    ],
) -> Callable[
    [Callable[..., Awaitable[dict[str, Any]]]],
    Callable[..., Awaitable[dict[str, Any]]],
]:
    """Wrap an MCP tool handler so it requires x402 payment before execution.

    The handler is executed only after a payment payload is present and verified.
    On successful tool execution (no isError), the payment is settled and receipt
    metadata is attached. If settlement fails after tool execution, only the
    payment error is returned.
    """
    resource = _resource_for_tool(config.tool_name, config.resource)
    offer = PaymentOffer(
        resource=resource,
        amount=config.offer.amount,
        asset=config.offer.asset,
        pay_to=config.offer.pay_to,
        network=config.offer.network,
        models=config.offer.models,
        mpp_session_supported=config.offer.mpp_session_supported,
        facilitator_url=config.offer.facilitator_url,
        quote=config.offer.quote,
    )

    def decorate(
        handler: Callable[..., Awaitable[dict[str, Any]]],
    ) -> Callable[..., Awaitable[dict[str, Any]]]:
        async def wrapped(*args: Any, **kwargs: Any) -> dict[str, Any]:
            extra = kwargs.get("extra")
            if extra is None and args:
                extra = args[-1]
            meta = getattr(extra, "_meta", None)
            if meta is None and isinstance(extra, dict):
                meta = extra.get("_meta")
            if not isinstance(meta, dict):
                meta = {}

            payment = meta.get(MCP_PAYMENT_META_KEY)
            if payment is None:
                return payment_required_result(offer)

            verified = await verify_payment(payment, offer)
            if verified is None:
                return payment_required_result(offer, "Payment verification failed")

            result = await handler(*args, **kwargs)
            if not isinstance(result, dict):
                return {"content": [{"type": "text", "text": str(result)}]}
            if result.get("isError"):
                return result

            try:
                receipt = await settle_payment(payment, offer)
            except Exception as exc:  # pragma: no cover - surfaced to caller
                return payment_required_result(
                    offer, f"Payment settlement failed: {exc}"
                )

            signed = receipt.get("receipt", receipt)
            return with_settlement(result, signed)

        return wrapped

    return decorate
