"""RFC 8785 JSON Canonicalization Scheme.

The algorithm follows docs/receipt-format.md, "Canonical bytes". Object keys
are ordered by UTF-16 code unit, numbers use ECMAScript Number::toString, and
a value that cannot be represented in the I-JSON subset is rejected with
TollwayError("canonicalization-failed"). No I/O and no clocks are involved.
"""

from __future__ import annotations

import json
import math
import re
from typing import Any

from .errors import TollwayError

_EXPONENT = re.compile(r"[eE]")


def _fail(subject: str, path: str) -> TollwayError:
    return TollwayError("canonicalization-failed", f"{subject} at {path}")


def _normalize(value: str) -> str:
    """Combine surrogate pairs, as JSON.parse does, and keep lone surrogates."""
    return value.encode("utf-16-be", "surrogatepass").decode(
        "utf-16-be", "surrogatepass"
    )


def _quote(value: str) -> str:
    text = json.dumps(_normalize(value), ensure_ascii=False)
    return "".join(
        f"\\u{ord(char):04x}" if 0xD800 <= ord(char) <= 0xDFFF else char
        for char in text
    )


def _number(value: float) -> str:
    if not math.isfinite(value):
        raise TollwayError("canonicalization-failed", f"non-finite number {value}")
    if value == 0:
        return "0"
    sign = "-" if value < 0 else ""
    text = repr(abs(value))
    if _EXPONENT.search(text):
        mantissa, exponent_text = _EXPONENT.split(text)
        exponent = int(exponent_text)
    else:
        mantissa, exponent = text, 0
    whole, _, fraction = mantissa.partition(".")
    combined = whole + fraction
    stripped = combined.lstrip("0")
    leading = len(combined) - len(stripped)
    digits = stripped.rstrip("0") or "0"
    k = len(digits)
    n = len(whole) + exponent - leading
    if k <= n <= 21:
        return sign + digits + "0" * (n - k)
    if 0 < n <= 21:
        return sign + digits[:n] + "." + digits[n:]
    if -6 < n <= 0:
        return sign + "0." + "0" * (-n) + digits
    exponent_out = n - 1
    marker = "+" if exponent_out >= 0 else "-"
    tail = digits[1:] if k > 1 else ""
    return (
        sign
        + digits[0]
        + ("." + tail if tail else "")
        + "e"
        + marker
        + str(abs(exponent_out))
    )


def _utf16_key(value: str) -> bytes:
    return value.encode("utf-16-be", "surrogatepass")


def _walk(value: Any, path: str) -> str:
    if value is None:
        return "null"
    if value is True:
        return "true"
    if value is False:
        return "false"
    if isinstance(value, str):
        if re.search(r"[\ud800-\udfff]", _normalize(value)):
            raise _fail("lone surrogate in string", path)
        return _quote(value)
    if isinstance(value, (int, float)):
        return _number(float(value))
    if isinstance(value, dict):
        parts: list[str] = []
        keys: list[tuple[str, str]] = []
        for key in value:
            text = _require_key(key, path)
            keys.append((_normalize(text), text))
        for normalized, original in sorted(keys, key=lambda item: _utf16_key(item[0])):
            member = f"{path}.{original}" if path else str(original)
            if re.search(r"[\ud800-\udfff]", normalized):
                raise _fail("lone surrogate in object key", member)
            parts.append(f"{_quote(normalized)}:{_walk(value[original], member)}")
        return "{" + ",".join(parts) + "}"
    if isinstance(value, (list, tuple)):
        return (
            "["
            + ",".join(
                _walk(item, f"{path}[{index}]") for index, item in enumerate(value)
            )
            + "]"
        )
    raise _fail(f"unsupported value of type {type(value).__name__}", path)


def _require_key(key: Any, path: str) -> str:
    if not isinstance(key, str):
        raise _fail("non-string object key", path)
    return key


def canonical_json(value: Any) -> str:
    """Return the RFC 8785 canonical text for a JSON-compatible value."""
    return _walk(value, "")


def canonical_bytes(value: Any) -> bytes:
    """Return the UTF-8 bytes of the canonical text, for hashing and signing."""
    return canonical_json(value).encode("utf-8")
