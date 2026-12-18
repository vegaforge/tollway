"""Offer sanity checks, a port of packages/client/src/offer-checks.ts.

A 402 challenge is attacker-controlled input. These checks run before the
policy engine and before anything is signed, so an offer that breaks a
configured bound is refused before any budget is touched.

Always applied:
- structural: `pay_to` and `asset` are non-empty, `models` is non-empty,
  `amount` is an integer string and not zero (unless `allow_zero_amount`), and
  the offer's resource names the URL the agent requested (same path and query).
- network: the offer's network equals the client's network. A mismatch raises
  `offer-network-mismatch`; every other rejection is `offer-rejected` with the
  failing check in `check_name`.

Applied when configured, in this order: `allowed_assets`, `max_amount` (an
asset with no entry is refused: it fails closed) and `allowed_payees`.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Literal
from urllib.parse import urlsplit

from .amounts import is_amount, parse_amount
from .errors import TollwayError
from .networks import StellarNetwork
from .types import PaymentOffer

OfferCheckName = Literal[
    "structural", "network", "allowedAssets", "maxAmount", "allowedPayees"
]


class OfferRejectedError(TollwayError):
    """An offer failed a check. `check_name` names the check."""

    def __init__(self, check_name: OfferCheckName, detail: str) -> None:
        super().__init__(
            "offer-rejected", f'offer rejected by check "{check_name}": {detail}'
        )
        self.check_name = check_name


class OfferNetworkMismatchError(TollwayError):
    """The offer is for a different network than the client pays on."""

    def __init__(self, offer_network: str, client_network: str) -> None:
        super().__init__(
            "offer-network-mismatch",
            f'offer is for network "{offer_network}" but the client pays on'
            f' "{client_network}"',
        )


@dataclass(frozen=True)
class OfferChecks:
    """Per-client offer checks. Every field is optional."""

    max_amount: Mapping[str, str] | None = None
    allowed_payees: Sequence[str] | None = None
    allowed_assets: Sequence[str] | None = None
    require_network: StellarNetwork | None = None
    allow_zero_amount: bool = False


def validate_offer_checks(checks: OfferChecks, client_network: StellarNetwork) -> None:
    """Validate a configuration once, so a typo fails at startup.

    Raises `ValueError` naming the bad field.
    """
    if checks.max_amount is not None:
        for asset, ceiling in checks.max_amount.items():
            if asset == "":
                raise ValueError("offer checks max_amount has an empty asset key")
            if not is_amount(ceiling):
                raise ValueError(
                    f"offer checks max_amount[{asset!r}] must be an integer string"
                    f" in the asset's smallest unit, got {ceiling!r}"
                )
    for field, items in (
        ("allowed_payees", checks.allowed_payees),
        ("allowed_assets", checks.allowed_assets),
    ):
        if items is not None and any(
            not isinstance(item, str) or item == "" for item in items
        ):
            raise ValueError(f"offer checks {field} must be non-empty strings")
    if checks.require_network is not None and checks.require_network != client_network:
        raise ValueError(
            f'offer checks require_network is "{checks.require_network}" but the'
            f' client settles on "{client_network}"'
        )


def resource_identity(resource: str) -> str:
    """The path and query of an absolute URL; anything else is compared as written."""
    parts = urlsplit(resource)
    if not parts.scheme or not parts.netloc:
        return resource
    return f"{parts.path or '/'}{'?' + parts.query if parts.query else ''}"


def passes_allowlists(pay_to: str, asset: str, checks: OfferChecks | None) -> bool:
    """True when a payee and asset pass the configured allowlists."""
    if checks is None:
        return True
    if checks.allowed_payees is not None and pay_to not in checks.allowed_payees:
        return False
    return not (
        checks.allowed_assets is not None and asset not in checks.allowed_assets
    )


def run_offer_checks(
    offer: PaymentOffer,
    request_resource: str,
    client_network: StellarNetwork,
    checks: OfferChecks | None = None,
) -> None:
    """Run the built-in and configured checks, raising on the first failure."""
    _structural(offer, request_resource, bool(checks and checks.allow_zero_amount))
    required = (checks.require_network if checks else None) or client_network
    if offer.network != required:
        raise OfferNetworkMismatchError(offer.network, required)
    if checks is None:
        return
    if checks.allowed_assets is not None and offer.asset not in checks.allowed_assets:
        raise OfferRejectedError(
            "allowedAssets", f'asset "{offer.asset}" is not in the allowed-assets list'
        )
    if checks.max_amount is not None:
        ceiling = checks.max_amount.get(offer.asset)
        if ceiling is None:
            raise OfferRejectedError(
                "maxAmount",
                f'asset "{offer.asset}" has no max_amount entry, and max_amount'
                " fails closed",
            )
        if parse_amount(offer.amount) > parse_amount(ceiling):
            raise OfferRejectedError(
                "maxAmount",
                f"offer amount {offer.amount} exceeds the maximum {ceiling} for"
                f' asset "{offer.asset}"',
            )
    if checks.allowed_payees is not None and offer.pay_to not in checks.allowed_payees:
        raise OfferRejectedError(
            "allowedPayees", f'payee "{offer.pay_to}" is not in the allowed-payees list'
        )


def _structural(offer: PaymentOffer, request_resource: str, allow_zero: bool) -> None:
    if offer.pay_to.strip() == "":
        raise OfferRejectedError("structural", "offer.pay_to is empty")
    if offer.asset.strip() == "":
        raise OfferRejectedError("structural", "offer.asset is empty")
    if not offer.models:
        raise OfferRejectedError("structural", "offer.models is empty")
    if not is_amount(offer.amount):
        raise OfferRejectedError(
            "structural",
            f"offer.amount {offer.amount!r} is not an integer string in base units",
        )
    if not allow_zero and parse_amount(offer.amount) == 0:
        raise OfferRejectedError(
            "structural",
            "offer.amount is zero; set allow_zero_amount to accept free offers",
        )
    if resource_identity(offer.resource) != resource_identity(request_resource):
        raise OfferRejectedError(
            "structural",
            f'the offer is for "{resource_identity(offer.resource)}" but the agent'
            f' requested "{resource_identity(request_resource)}"',
        )
