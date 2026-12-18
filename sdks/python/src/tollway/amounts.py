"""Integer-string amounts in an asset's smallest unit.

Amounts cross the wire as strings matching `^[0-9]+$` and are held as Python
`int`, which has arbitrary precision. Floats and `Decimal` never touch an
amount. This follows `parseAmount` in packages/core/src/policy.ts.
"""

from __future__ import annotations

import re

from .errors import TollwayError

_AMOUNT = re.compile(r"[0-9]+")


def parse_amount(text: str) -> int:
    """Parse an amount string.

    Rejects the empty string, signs, whitespace, exponents, decimal points and
    non-ASCII digits with `invalid-amount`. Leading zeros are accepted, as in
    TypeScript; `format_amount` returns the canonical form.
    """
    if not isinstance(text, str) or not _AMOUNT.fullmatch(text):
        raise TollwayError("invalid-amount", f"invalid amount: {text!r}")
    return int(text)


def format_amount(value: int) -> str:
    """Format a non-negative `int` as an amount string."""
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise TollwayError("invalid-amount", f"invalid amount: {value!r}")
    return str(value)


def is_amount(text: object) -> bool:
    """True when `text` is a valid amount string."""
    return isinstance(text, str) and _AMOUNT.fullmatch(text) is not None
