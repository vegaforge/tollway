"""Offer hashing and the header codecs shared with the TypeScript SDK.

See docs/receipt-format.md, "Receipt v2", for the hashed fields and
packages/server/src/headers.ts for the wire conventions. x402 headers use the
standard base64 alphabet; Tollway's own headers use base64url JSON.
"""

from __future__ import annotations

import base64
import binascii
import hashlib
import json
import re
from collections.abc import Mapping, Sequence
from typing import Any

from .canonical import canonical_bytes
from .errors import TollwayError

PAYMENT_REQUIRED_HEADER = "PAYMENT-REQUIRED"
PAYMENT_SIGNATURE_HEADER = "PAYMENT-SIGNATURE"
PAYMENT_RESPONSE_HEADER = "PAYMENT-RESPONSE"
TOLLWAY_RECEIPT_HEADER = "TOLLWAY-RECEIPT"
TOLLWAY_QUOTE_HEADER = "TOLLWAY-QUOTE"
TOLLWAY_CHANNEL_HEADER = "TOLLWAY-CHANNEL"
MPP_AUTHORIZATION_HEADER = "Authorization"

_OFFER_FIELDS = ("resource", "amount", "asset", "payTo", "network", "models")
_OPTIONAL_OFFER_FIELDS = ("mppSessionSupported", "facilitatorUrl", "quote")


def hash_offer(offer: Mapping[str, Any]) -> str:
    """Return base64url(SHA-256(canonical offer projection))."""
    projection: dict[str, Any] = {}
    for field in _OFFER_FIELDS:
        if field not in offer:
            raise TollwayError("offer-rejected", f"offer has no {field}")
        projection[field] = offer[field]
    for field in _OPTIONAL_OFFER_FIELDS:
        if field in offer:
            projection[field] = offer[field]
    return (
        base64.urlsafe_b64encode(hashlib.sha256(canonical_bytes(projection)).digest())
        .rstrip(b"=")
        .decode("ascii")
    )


def _json_bytes(value: Any) -> bytes:
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def encode_x402_header(value: Any) -> str:
    """Encode a decoded x402 value as standard base64 JSON."""
    return base64.b64encode(_json_bytes(value)).decode("ascii")


def decode_x402_header(value: str) -> Any:  # noqa: ANN401 - decoded JSON is arbitrary
    """Decode a standard base64 x402 header, refusing base64url alphabets."""
    if "-" in value or "_" in value:
        raise TollwayError(
            "invalid-signature-encoding", "x402 headers use standard base64"
        )
    try:
        return json.loads(base64.b64decode(value, validate=True).decode("utf-8"))
    except (binascii.Error, UnicodeError, ValueError) as exc:
        raise TollwayError("invalid-signature-encoding", "invalid x402 header") from exc


_BASE64URL_BARE = re.compile(r"[A-Za-z0-9_-]*")
_BASE64_STD_BARE = re.compile(r"[A-Za-z0-9+/]*")


def encode_header(value: Any) -> str:
    """Encode a Tollway header as base64url JSON without padding."""
    return base64.urlsafe_b64encode(_json_bytes(value)).rstrip(b"=").decode("ascii")


def _decode_header_bytes(value: str) -> bytes:
    bare = value.rstrip("=")
    pad_len = len(value) - len(bare)
    if pad_len > 2 or (pad_len > 0 and len(value) % 4 != 0) or len(bare) % 4 == 1:
        raise TollwayError("invalid-signature-encoding", "invalid Tollway header")
    if not (_BASE64URL_BARE.fullmatch(bare) or _BASE64_STD_BARE.fullmatch(bare)):
        raise TollwayError("invalid-signature-encoding", "invalid Tollway header")
    url_bare = bare.replace("+", "-").replace("/", "_")
    padded = url_bare + "=" * (-len(url_bare) % 4)
    try:
        raw = base64.urlsafe_b64decode(padded)
    except (binascii.Error, ValueError) as exc:
        raise TollwayError(
            "invalid-signature-encoding", "invalid Tollway header"
        ) from exc
    if base64.urlsafe_b64encode(raw).rstrip(b"=").decode("ascii") != url_bare:
        raise TollwayError("invalid-signature-encoding", "invalid Tollway header")
    return raw


def decode_header(value: str) -> Any:  # noqa: ANN401 - decoded JSON is arbitrary
    """Decode a base64url Tollway header."""
    raw = _decode_header_bytes(value)
    try:
        return json.loads(raw.decode("utf-8"))
    except (UnicodeError, ValueError) as exc:
        raise TollwayError(
            "invalid-signature-encoding", "invalid Tollway header"
        ) from exc


def read_header(
    headers: Mapping[str, str | Sequence[str] | None], name: str
) -> str | None:
    """Case-insensitive lookup; a repeated header resolves to its first value."""
    wanted = name.lower()
    for key, value in headers.items():
        if key.lower() == wanted:
            if isinstance(value, str):
                return value
            if isinstance(value, Sequence) and value:
                return str(value[0])
            return None
    return None


_MPP_SCHEME = re.compile(r"^Payment\s+\S", re.IGNORECASE)


def read_mpp_credential(
    headers: Mapping[str, str | Sequence[str] | None],
) -> str | None:
    """Return the `Payment ...` scheme from Authorization, ignoring other schemes."""
    authorization = read_header(headers, MPP_AUTHORIZATION_HEADER)
    if not authorization:
        return None
    for scheme in authorization.split(","):
        candidate = scheme.strip()
        if _MPP_SCHEME.match(candidate):
            return candidate
    return None


encode_payment_required_header = encode_x402_header
decode_payment_required_header = decode_x402_header
encode_payment_signature_header = encode_x402_header
decode_payment_signature_header = decode_x402_header
encode_payment_response_header = encode_x402_header
decode_payment_response_header = decode_x402_header
