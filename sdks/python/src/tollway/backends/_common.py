"""Helpers shared by the storage backends."""

from __future__ import annotations

import json
import re
from typing import Any

_IDENTIFIER = re.compile(
    r"[A-Za-z_][A-Za-z0-9_]{0,62}(?:\.[A-Za-z_][A-Za-z0-9_]{0,62})?"
)


def check_table_name(name: str) -> str:
    """Return `name` if it is a plain SQL identifier, optionally `schema.table`.

    Table names are placed in SQL text, because a table cannot be a bound
    parameter, so anything else is refused rather than quoted.
    """
    if not isinstance(name, str) or not _IDENTIFIER.fullmatch(name):
        raise ValueError(
            f"table name {name!r} must be a plain SQL identifier"
            " (letters, digits and underscores), optionally schema.table"
        )
    return name


def json_object(raw: object) -> dict[str, Any] | None:
    """A stored JSON value as an object, or None when it is not one.

    Accepts the text or bytes a store returns and the dict a JSONB driver may
    already have decoded. Anything that is not a JSON object is treated as
    absent, so a corrupt or foreign value is never handed on as an entry.
    """
    if isinstance(raw, dict):
        return raw
    if isinstance(raw, (bytes, bytearray, str)):
        try:
            parsed = json.loads(raw)
        except ValueError:
            return None
        return parsed if isinstance(parsed, dict) else None
    return None
