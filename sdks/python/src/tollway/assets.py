"""Asset identifiers on an offer.

An offer's `asset` is one of: a token contract address (`C...`), a classic
asset `CODE:ISSUER`, or `native` for XLM. These are the three forms
`offerAssetContract` in packages/client/src/mpp-charge-settler.ts accepts.
Beyond that function, a classic asset's issuer is checked against its strkey
checksum here.

Mapping a classic asset to its Stellar Asset Contract id needs XDR hashing and
is left to the code that signs; this module only classifies and validates.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Literal

from .errors import TollwayError
from .strkey import decode_strkey

_CLASSIC_CODE = re.compile(r"[A-Za-z0-9]{1,12}")


@dataclass(frozen=True)
class Asset:
    """A parsed asset identifier."""

    kind: Literal["native", "contract", "classic"]
    contract: str | None = None
    code: str | None = None
    issuer: str | None = None

    def __str__(self) -> str:
        if self.kind == "native":
            return "native"
        if self.kind == "contract":
            return self.contract or ""
        return f"{self.code}:{self.issuer}"


def parse_asset(text: str) -> Asset:
    """Parse and validate an asset identifier, or raise `payment-failed`."""
    if text == "native":
        return Asset(kind="native")
    if ":" not in text:
        decoded = decode_strkey(text)
        if decoded is not None and decoded[0] == "contract":
            return Asset(kind="contract", contract=text)
    else:
        code, _, issuer = text.partition(":")
        decoded = decode_strkey(issuer)
        if (
            _CLASSIC_CODE.fullmatch(code)
            and decoded is not None
            and decoded[0] == "account"
        ):
            return Asset(kind="classic", code=code, issuer=issuer)
    raise TollwayError(
        "payment-failed",
        f"the asset {text!r} is not a contract address, CODE:ISSUER or native",
    )
