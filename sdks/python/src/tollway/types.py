"""Core value types, with the same field names on the wire as TypeScript.

See packages/core/src/types.ts. A `PaymentOffer` is Tollway's view of a 402
challenge. It is a frozen dataclass; `from_wire` and `to_wire` convert to and
from the JSON object (camelCase keys) that `hash_offer` and the gate use.
"""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any, Final, Literal, cast

from .amounts import is_amount
from .errors import TollwayError
from .networks import STELLAR_NETWORKS, StellarNetwork

SettlementModel = Literal["x402", "mpp-charge", "mpp-channel"]

SETTLEMENT_MODELS: Final[tuple[SettlementModel, ...]] = (
    "x402",
    "mpp-charge",
    "mpp-channel",
)


def _reject(detail: str) -> TollwayError:
    return TollwayError("offer-rejected", f"invalid offer: {detail}")


@dataclass(frozen=True)
class PaymentOffer:
    """What a service declares about a paid resource."""

    resource: str
    amount: str
    asset: str
    pay_to: str
    network: StellarNetwork
    models: tuple[SettlementModel, ...]
    mpp_session_supported: bool | None = None
    facilitator_url: str | None = None
    quote: str | None = None

    @classmethod
    def from_wire(cls, data: Mapping[str, Any]) -> PaymentOffer:
        """Build an offer from its JSON object, validating every field."""
        for field in ("resource", "amount", "asset", "payTo", "network", "models"):
            if field not in data:
                raise _reject(f"{field} is missing")
        for field in ("resource", "amount", "asset", "payTo"):
            if not isinstance(data[field], str):
                raise _reject(f"{field} must be a string")
        if not is_amount(data["amount"]):
            raise _reject("amount must be an integer string in base units")
        if data["network"] not in STELLAR_NETWORKS:
            raise _reject(f"network {data['network']!r} is not testnet or mainnet")
        models = data["models"]
        if (
            not isinstance(models, list)
            or not models
            or any(model not in SETTLEMENT_MODELS for model in models)
        ):
            raise _reject("models must be a non-empty list of settlement models")
        optional: dict[str, Any] = {}
        session = data.get("mppSessionSupported")
        if session is not None:
            if not isinstance(session, bool):
                raise _reject("mppSessionSupported must be a boolean")
            optional["mpp_session_supported"] = session
        for wire, attr in (("facilitatorUrl", "facilitator_url"), ("quote", "quote")):
            value = data.get(wire)
            if value is not None:
                if not isinstance(value, str):
                    raise _reject(f"{wire} must be a string")
                optional[attr] = value
        return cls(
            resource=data["resource"],
            amount=data["amount"],
            asset=data["asset"],
            pay_to=data["payTo"],
            network=cast(StellarNetwork, data["network"]),
            models=tuple(cast(list[SettlementModel], models)),
            **optional,
        )

    def to_wire(self) -> dict[str, Any]:
        """The JSON object for this offer, omitting unset optional fields."""
        wire: dict[str, Any] = {
            "resource": self.resource,
            "amount": self.amount,
            "asset": self.asset,
            "payTo": self.pay_to,
            "network": self.network,
            "models": list(self.models),
        }
        if self.mpp_session_supported is not None:
            wire["mppSessionSupported"] = self.mpp_session_supported
        if self.facilitator_url is not None:
            wire["facilitatorUrl"] = self.facilitator_url
        if self.quote is not None:
            wire["quote"] = self.quote
        return wire
