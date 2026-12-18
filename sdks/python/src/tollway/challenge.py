"""Read a 402 into one `PaymentOffer`, before policy or routing sees it.

This is `offerFromChallenge` in packages/client/src/challenge.ts. It takes a
status and headers, never an HTTP library's response, and returns an offer or
raises `TollwayError("payment-failed")`.

A 402 can carry two formats at once: x402 V2 in `PAYMENT-REQUIRED` (standard
base64 JSON) and MPP in `WWW-Authenticate: Payment`. Every advertised model
goes on the one offer. The formats must agree on amount, payee and asset, and
a 402 that asks for different terms over each is refused, not guessed at.

One difference from TypeScript, stated plainly: TypeScript compares an x402
asset with MPP's `currency` by mapping a classic asset to its Stellar Asset
Contract. That needs XDR hashing, which this SDK does not carry yet, so here
the two must be the same contract address string; a classic or native asset
offered next to an MPP charge is refused as unverifiable.
"""

from __future__ import annotations

import re
from collections.abc import Mapping, Sequence
from typing import Any

from .errors import TollwayError
from .headers import PAYMENT_REQUIRED_HEADER, decode_x402_header, read_header
from .mpp import MppChallenge, MppParseError, parse_payment_challenges
from .networks import StellarNetwork, network_to_caip2
from .types import PaymentOffer, SettlementModel

Headers = Mapping[str, str | Sequence[str] | None]

_AMOUNT = re.compile(r"[0-9]+")
# `@stellar/mpp`'s channel method names networks "testnet" and "public".
_MPP_CHANNEL_NETWORKS: dict[StellarNetwork, tuple[str, ...]] = {
    "testnet": ("testnet", "stellar:testnet"),
    "mainnet": ("public", "stellar:pubnet"),
}


def _fail(message: str) -> TollwayError:
    return TollwayError("payment-failed", message)


def _is_amount(value: Any) -> bool:
    return isinstance(value, str) and _AMOUNT.fullmatch(value) is not None


def _text(value: Any) -> bool:
    return isinstance(value, str) and value != ""


def _x402_terms(
    headers: Headers, resource: str, network: StellarNetwork
) -> dict[str, str] | None:
    header = read_header(headers, PAYMENT_REQUIRED_HEADER)
    if not header:
        return None
    try:
        decoded = decode_x402_header(header)
    except TollwayError as exc:
        raise _fail(
            f"the {PAYMENT_REQUIRED_HEADER} header from {resource} is not valid"
            f" x402: {exc.message}"
        ) from exc
    problems: list[str] = []
    accepts: Any = None
    if not isinstance(decoded, dict):
        problems.append("it is not a JSON object")
    else:
        if decoded.get("x402Version") != 2:
            problems.append("x402Version must be 2")
        accepts = decoded.get("accepts")
        if not isinstance(accepts, list) or not accepts:
            problems.append("accepts must be a non-empty array")
        else:
            for position, option in enumerate(accepts):
                if not _valid_requirements(option):
                    problems.append(
                        f"accepts.{position} is not valid payment requirements"
                    )
    if problems:
        raise _fail(
            f"the {PAYMENT_REQUIRED_HEADER} header from {resource} is not an"
            f" x402 V2 challenge: {'; '.join(problems)}"
        )
    caip2 = network_to_caip2(network)
    for option in accepts:
        if option["scheme"] == "exact" and option["network"] == caip2:
            return {
                "amount": option["amount"],
                "asset": option["asset"],
                "payTo": option["payTo"],
            }
    return None


def _valid_requirements(option: Any) -> bool:
    if not isinstance(option, dict):
        return False
    timeout = option.get("maxTimeoutSeconds")
    return (
        _text(option.get("scheme"))
        and _text(option.get("network"))
        and _text(option.get("asset"))
        and _is_amount(option.get("amount"))
        and _text(option.get("payTo"))
        and isinstance(timeout, int)
        and not isinstance(timeout, bool)
        and timeout > 0
    )


def _mpp_terms(
    headers: Headers, network: StellarNetwork
) -> tuple[dict[str, str] | None, str | None]:
    """The Stellar charge terms and the channel amount for `network`."""
    header = read_header(headers, "WWW-Authenticate")
    if not header:
        return None, None
    try:
        challenges = parse_payment_challenges(header)
    except MppParseError:
        # Not a Payment challenge (a Bearer realm, say); nothing for MPP here.
        return None, None
    charge: dict[str, str] | None = None
    channel_amount: str | None = None
    for challenge in challenges:
        if challenge.method != "stellar":
            continue
        if challenge.intent == "charge" and charge is None:
            charge = _charge_terms(challenge, network)
        elif challenge.intent == "channel" and channel_amount is None:
            channel_amount = _channel_amount(challenge, network)
    return charge, channel_amount


def _charge_terms(
    challenge: MppChallenge, network: StellarNetwork
) -> dict[str, str] | None:
    request = challenge.request
    details = request.get("methodDetails")
    named = details.get("network") if isinstance(details, dict) else None
    # The charge settler needs the network named, so an unnamed one is not payable.
    if (
        _is_amount(request.get("amount"))
        and _text(request.get("currency"))
        and _text(request.get("recipient"))
        and named == network_to_caip2(network)
    ):
        return {
            "amount": request["amount"],
            "asset": request["currency"],
            "payTo": request["recipient"],
        }
    return None


def _channel_amount(challenge: MppChallenge, network: StellarNetwork) -> str | None:
    request = challenge.request
    details = request.get("methodDetails")
    named = details.get("network") if isinstance(details, dict) else None
    if (
        _is_amount(request.get("amount"))
        and _text(request.get("channel"))
        and named in _MPP_CHANNEL_NETWORKS[network]
    ):
        return str(request["amount"])
    return None


def offer_from_challenge(
    status: int, headers: Headers, resource: str, network: StellarNetwork
) -> PaymentOffer:
    """The offer a 402 makes for `resource` on `network`.

    Raises `payment-failed` when the response is not a 402, a challenge header
    is malformed, no challenge fits the network, or the formats disagree.
    """
    if status != 402:
        raise _fail(f"{resource} answered {status}, not 402; there is no challenge")
    models: list[SettlementModel] = []
    x402 = _x402_terms(headers, resource, network)
    if x402:
        models.append("x402")
    charge, channel_amount = _mpp_terms(headers, network)

    terms = x402
    if charge:
        if terms:
            if (
                terms["amount"] != charge["amount"]
                or terms["payTo"] != charge["payTo"]
                or terms["asset"] != charge["asset"]
            ):
                raise _fail(
                    f"the 402 from {resource} asks for different terms over x402"
                    " and MPP charge; refusing to pick one"
                )
        else:
            terms = charge
        models.append("mpp-charge")
    if channel_amount is not None:
        if not terms:
            raise _fail(
                f"the 402 from {resource} offers only an MPP channel, which names"
                " no payee or asset"
            )
        if channel_amount != terms["amount"]:
            raise _fail(
                f"the 402 from {resource} asks for {channel_amount} over an MPP"
                f" channel and {terms['amount']} otherwise"
            )
        models.append("mpp-channel")
    if not terms:
        raise _fail(
            f"the 402 from {resource} has no x402 or MPP challenge for Stellar"
            f" {network}"
        )
    return PaymentOffer(
        resource=resource,
        amount=terms["amount"],
        asset=terms["asset"],
        pay_to=terms["payTo"],
        network=network,
        models=tuple(models),
    )
