"""Structural validation of a signed receipt, as `signedReceiptSchema` does.

This checks shape only: every field, no unknown keys, an integer-string
amount, a settlement reference that fits the model, and the v2 rules. It does
not check the signature. Signature checking belongs to the receipt verifier
(#406); stores take one as a hook.
"""

from __future__ import annotations

import copy
import re
from datetime import datetime
from typing import Any, Final

from .errors import TollwayError
from .networks import STELLAR_NETWORKS
from .types import SETTLEMENT_MODELS

_ISO = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z")
_AMOUNT = re.compile(r"[0-9]+")
_REF_KIND: Final = {
    "x402": "transaction",
    "mpp-charge": "transaction",
    "mpp-channel": "channel-commitment",
}
_COMMON = {
    "id",
    "payer",
    "payee",
    "amount",
    "asset",
    "resource",
    "model",
    "settlement",
    "network",
    "issuedAt",
}
_V1 = {"version"} | _COMMON
_V2 = _V1 | {"offerHash", "method", "expiresAt"}
_V2_REQUIRED = _V2 - {"expiresAt"}


def _moment(text: Any) -> datetime | None:
    if not isinstance(text, str) or not _ISO.fullmatch(text):
        return None
    try:
        return datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        return None


def _text(value: Any) -> bool:
    return isinstance(value, str) and value != ""


def _problems(receipt: Any) -> list[str]:
    if not isinstance(receipt, dict) or not isinstance(receipt.get("receipt"), dict):
        return ["receipt must be an object with a receipt body"]
    body: dict[str, Any] = receipt["receipt"]
    problems: list[str] = []
    extra = set(receipt) - {"receipt", "signature"}
    if extra:
        problems.append(f"unknown key(s) {sorted(extra)}")
    signature = receipt.get("signature")
    if not isinstance(signature, dict) or set(signature) != {
        "keyId",
        "algorithm",
        "value",
    }:
        problems.append("signature must be {keyId, algorithm, value}")
    elif not all(_text(signature[k]) for k in signature):
        problems.append("signature fields must be non-empty strings")

    version = body.get("version")
    if version not in (1, 2) or isinstance(version, bool):
        return [*problems, "version must be 1 or 2"]
    allowed = _V1 if version == 1 else _V2
    required = _V1 if version == 1 else _V2_REQUIRED
    problems.extend(f"{key} is missing" for key in sorted(required - set(body)))
    problems.extend(f"unknown key {key!r}" for key in sorted(set(body) - allowed))
    for key in ("id", "payer", "payee", "asset", "resource"):
        if key in body and not _text(body[key]):
            problems.append(f"{key} must be a non-empty string")
    if "amount" in body and not (
        isinstance(body["amount"], str) and _AMOUNT.fullmatch(body["amount"])
    ):
        problems.append("amount must be an integer string")
    if body.get("model") not in SETTLEMENT_MODELS:
        problems.append("model is not a settlement model")
    if body.get("network") not in STELLAR_NETWORKS:
        problems.append("network is not testnet or mainnet")
    issued = _moment(body.get("issuedAt"))
    if issued is None:
        problems.append("issuedAt must be a UTC ISO 8601 timestamp")
    problems.extend(_settlement_problems(body))
    if version == 2:
        for key in ("offerHash", "method"):
            if key in body and not _text(body[key]):
                problems.append(f"{key} must be a non-empty string")
        if "expiresAt" in body:
            expires = _moment(body["expiresAt"])
            if expires is None:
                problems.append("expiresAt must be a UTC ISO 8601 timestamp")
            elif issued is not None and expires <= issued:
                problems.append("expiresAt must be strictly after issuedAt")
    return problems


def _settlement_problems(body: dict[str, Any]) -> list[str]:
    ref = body.get("settlement")
    if not isinstance(ref, dict):
        return ["settlement must be an object"]
    kind = ref.get("kind")
    if kind == "transaction":
        if set(ref) != {"kind", "txHash"} or not _text(ref.get("txHash")):
            return ["settlement transaction needs only a txHash"]
    elif kind == "channel-commitment":
        sequence = ref.get("sequence")
        if (
            set(ref) != {"kind", "channelId", "sequence"}
            or not _text(ref.get("channelId"))
            or isinstance(sequence, bool)
            or not isinstance(sequence, int)
            or sequence < 0
        ):
            return ["settlement channel-commitment needs a channelId and a sequence"]
    else:
        return ["settlement.kind is unknown"]
    model = body.get("model")
    if model in _REF_KIND and kind != _REF_KIND[model]:
        return [f'model "{model}" settles via "{_REF_KIND[model]}", got "{kind}"']
    return []


def validate_signed_receipt(receipt: Any, context: str = "receipt") -> dict[str, Any]:
    """A deep copy of a structurally valid signed receipt, or `corrupt-receipt`."""
    problems = _problems(receipt)
    if problems:
        raise TollwayError(
            "corrupt-receipt",
            f"{context} does not match the signed receipt schema:"
            f" {'; '.join(problems)}",
        )
    result: dict[str, Any] = copy.deepcopy(receipt)
    return result
