"""Choose the settlement model for an offer, as the TypeScript router does.

A port of `createDefaultRouter().decide` in packages/core/src/router.ts, for an
offer already read from a 402. The service's order is honoured through the
fixed preference (cheapest accountable model first: x402, mpp-charge,
mpp-channel), narrowed to what both the offer and the client allow.

An `override` wins unless it asks for `mpp-channel` against a quarantined
counterparty. A quarantined counterparty never gets `mpp-channel`. When the
offer and the allowed models share nothing, selection raises `no-viable-model`.
"""

from __future__ import annotations

from collections.abc import Collection
from dataclasses import dataclass
from typing import Literal

from .errors import TollwayError
from .types import SETTLEMENT_MODELS, PaymentOffer, SettlementModel

RouteReason = Literal["override", "offer", "traffic", "default", "quarantined"]


@dataclass(frozen=True)
class RouteDecision:
    """The model chosen, and why."""

    model: SettlementModel
    reason: RouteReason


@dataclass(frozen=True)
class Traffic:
    """Observed request rate toward one counterparty."""

    requests_per_minute: float
    window_seconds: float


@dataclass(frozen=True)
class ChannelThreshold:
    """When a busy counterparty is promoted to `mpp-channel`."""

    requests_per_minute: int
    min_window_seconds: int


def _positive_int(field: str, value: int) -> None:
    if isinstance(value, bool) or not isinstance(value, int) or value <= 0:
        raise TollwayError(
            "invalid-policy",
            f"channel_threshold.{field} must be a positive integer, got {value!r}",
        )


def select_model(
    offer: PaymentOffer | None,
    *,
    counterparty: str = "",
    allowed_models: Collection[SettlementModel] | None = None,
    override: SettlementModel | None = None,
    quarantined: bool = False,
    traffic: Traffic | None = None,
    channel_threshold: ChannelThreshold | None = None,
) -> RouteDecision:
    """Decide how a payment settles."""
    if channel_threshold is not None:
        _positive_int("requests_per_minute", channel_threshold.requests_per_minute)
        _positive_int("min_window_seconds", channel_threshold.min_window_seconds)

    if override is not None:
        if override == "mpp-channel" and quarantined:
            raise TollwayError(
                "counterparty-quarantined",
                f'counterparty "{counterparty}" is quarantined; cannot override to'
                " mpp-channel",
            )
        return RouteDecision(override, "override")

    allowed = [
        m for m in SETTLEMENT_MODELS if allowed_models is None or m in allowed_models
    ]
    effective = [m for m in allowed if not (quarantined and m == "mpp-channel")]

    if (
        channel_threshold is not None
        and traffic is not None
        and traffic.requests_per_minute >= channel_threshold.requests_per_minute
        and traffic.window_seconds >= channel_threshold.min_window_seconds
        and "mpp-channel" in effective
        and (offer is None or "mpp-channel" in offer.models)
    ):
        return RouteDecision("mpp-channel", "traffic")

    reason: RouteReason = "quarantined" if quarantined else "offer"
    if offer is not None:
        for model in SETTLEMENT_MODELS:
            if model in offer.models and model in effective:
                return RouteDecision(model, reason)
        why = (
            f'counterparty "{counterparty}" is quarantined (mpp-channel excluded); '
            if quarantined
            else ""
        )
        raise TollwayError(
            "no-viable-model",
            f"{why}offer for {offer.resource} accepts [{', '.join(offer.models)}],"
            f" policy allows [{', '.join(effective)}]",
        )

    fallback: RouteReason = "quarantined" if quarantined else "default"
    if "x402" in effective:
        return RouteDecision("x402", fallback)
    for model in SETTLEMENT_MODELS:
        if model in effective:
            return RouteDecision(model, fallback)
    raise TollwayError(
        "no-viable-model",
        f'counterparty "{counterparty}" is quarantined and no non-channel model is'
        " allowed"
        if quarantined
        else "policy allows no settlement model",
    )
