"""Byte and base64 helpers that match packages/core/src/encoding.ts.

Everything here is pure. The base64url functions are strict: they accept only
the URL-safe alphabet and no padding, which is what Tollway emits. The
TypeScript decoder is looser (it also takes the standard alphabet), so a
Python reader never accepts something a TypeScript writer would not produce.
"""

from __future__ import annotations

import base64
import binascii
import re

from .errors import TollwayError

_BASE64URL = re.compile(r"[A-Za-z0-9_-]*")
_BASE64 = re.compile(r"[A-Za-z0-9+/]*={0,2}")


def utf8_bytes(text: str) -> bytes:
    """Return the UTF-8 bytes of `text`."""
    return text.encode("utf-8")


def bytes_to_base64url(data: bytes) -> str:
    """Encode bytes as unpadded base64url."""
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def base64url_to_bytes(text: str) -> bytes:
    """Decode unpadded base64url, refusing padding and the standard alphabet."""
    if not _BASE64URL.fullmatch(text) or len(text) % 4 == 1:
        raise TollwayError(
            "invalid-signature-encoding", "value is not unpadded base64url"
        )
    padded = text + "=" * (-len(text) % 4)
    try:
        return base64.urlsafe_b64decode(padded)
    except (binascii.Error, ValueError) as exc:  # pragma: no cover - guarded above
        raise TollwayError(
            "invalid-signature-encoding", "value is not unpadded base64url"
        ) from exc


def bytes_to_base64(data: bytes) -> str:
    """Encode bytes as padded standard base64."""
    return base64.b64encode(data).decode("ascii")


def base64_to_bytes(text: str) -> bytes:
    """Decode padded standard base64, refusing the URL-safe alphabet."""
    if not _BASE64.fullmatch(text) or len(text) % 4 != 0:
        raise TollwayError("invalid-signature-encoding", "value is not padded base64")
    try:
        return base64.b64decode(text, validate=True)
    except (binascii.Error, ValueError) as exc:
        raise TollwayError(
            "invalid-signature-encoding", "value is not padded base64"
        ) from exc
