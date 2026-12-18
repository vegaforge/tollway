"""Read a `TOLLWAY-QUOTE` token from a 402.

A dynamic-price route answers with a signed quote: `<base64url JSON>.<mac>`.
The MAC is keyed with the service's secret, so a client cannot verify it and
the TypeScript client forwards the token untouched. The gate checks the MAC
when the quote comes back. This reader checks everything a client can: the
token shape, the payload fields, and optionally that the quote is for the
resource and amount on the offer, so an obviously forged or mismatched token
fails early with `invalid-quote` instead of costing a round trip.
"""

from __future__ import annotations

import json
import re
from collections.abc import Mapping, Sequence
from dataclasses import dataclass

from .encoding import base64url_to_bytes
from .errors import TollwayError
from .headers import read_header

TOLLWAY_QUOTE_HEADER = "TOLLWAY-QUOTE"
MAX_QUOTE_LENGTH = 4096
_TOKEN = re.compile(r"[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+")
_AMOUNT = re.compile(r"[0-9]+")


@dataclass(frozen=True)
class Quote:
    """A parsed quote token. `token` is what to send back unchanged."""

    token: str
    id: str
    resource: str
    amount: str
    expires_at: int

    def is_expired(self, now_ms: int) -> bool:
        """True once the quote's lifetime is over, at `now_ms` milliseconds."""
        return self.expires_at < now_ms


def _invalid(detail: str) -> TollwayError:
    return TollwayError("invalid-quote", f"invalid quote: {detail}")


def parse_quote(token: str) -> Quote:
    """Parse a quote token, or raise `invalid-quote`."""
    if not isinstance(token, str) or not token or len(token) > MAX_QUOTE_LENGTH:
        raise _invalid("empty or too long")
    if not _TOKEN.fullmatch(token):
        raise _invalid("expected <payload>.<mac>")
    encoded, _mac = token.split(".")
    try:
        payload = json.loads(base64url_to_bytes(encoded).decode("utf-8"))
    except (TollwayError, ValueError) as exc:
        raise _invalid("payload is not base64url JSON") from exc
    if not isinstance(payload, dict) or payload.get("version") != 1:
        raise _invalid("payload is not a version 1 quote")
    ident, resource, amount = (payload.get(k) for k in ("id", "resource", "amount"))
    expires = payload.get("expiresAt")
    if (
        not isinstance(ident, str)
        or not isinstance(resource, str)
        or not isinstance(amount, str)
        or not _AMOUNT.fullmatch(amount)
        or isinstance(expires, bool)
        or not isinstance(expires, int)
    ):
        raise _invalid("payload fields are missing or malformed")
    return Quote(token, ident, resource, amount, expires)


def read_quote(
    headers: Mapping[str, str | Sequence[str] | None],
    *,
    resource: str | None = None,
    amount: str | None = None,
) -> Quote | None:
    """The quote on a 402, or None when it carries none.

    When `resource` or `amount` is given, a quote for another resource or
    amount is `invalid-quote`.
    """
    token = read_header(headers, TOLLWAY_QUOTE_HEADER)
    if token is None:
        return None
    quote = parse_quote(token)
    if resource is not None and quote.resource != resource:
        raise _invalid(f"it is for {quote.resource!r}, not {resource!r}")
    if amount is not None and quote.amount != amount:
        raise _invalid(f"it prices {quote.amount}, but the offer asks for {amount}")
    return quote
