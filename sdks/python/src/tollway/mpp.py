"""Parse `WWW-Authenticate: Payment ...` challenges the way `mppx` does.

Several `Payment` challenges can share one header value, separated by commas.
Each carries auth-params (`id`, `realm`, `method`, `intent`, `request`, ...)
with quoted-string values. `request` is base64url JSON. This follows
`Challenge.deserializeList` in mppx 0.8: scheme boundaries are found outside
quoted strings, a repeated parameter or a missing required parameter makes the
challenge malformed, and `request` is capped at 16 KiB.
"""

from __future__ import annotations

import base64
import binascii
import json
import re
from dataclasses import dataclass
from typing import Any

MAX_REQUEST_LENGTH = 16 * 1024
_SCHEME = "payment"
_KEY = re.compile(r"[A-Za-z0-9_-]+")
_METHOD = re.compile(r"[a-z][a-z0-9:_-]*")
_REQUEST_ALPHABET = re.compile(r"[A-Za-z0-9_+/=-]+")


@dataclass(frozen=True)
class MppChallenge:
    """One parsed `Payment` challenge."""

    id: str
    realm: str
    method: str
    intent: str
    request: dict[str, Any]


class MppParseError(ValueError):
    """A `Payment` challenge that mppx would refuse."""


def _scheme_starts(value: str) -> list[int]:
    starts: list[int] = []
    in_quotes = False
    escaped = False
    for index, char in enumerate(value):
        if in_quotes:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_quotes = False
            continue
        if char == '"':
            in_quotes = True
            continue
        end = index + len(_SCHEME)
        if value[index:end].lower() != _SCHEME:
            continue
        if end >= len(value) or not value[end].isspace():
            continue
        before = index - 1
        while before >= 0 and value[before].isspace():
            before -= 1
        if before >= 0 and value[before] != ",":
            continue
        starts.append(index)
    return starts


def _read_quoted(text: str, start: int) -> tuple[str, int]:
    parts: list[str] = []
    index = start
    while index < len(text):
        char = text[index]
        index += 1
        if char == "\\":
            if index >= len(text):
                break
            nxt = text[index]
            index += 1
            hex_digits = text[index : index + 4]
            if nxt == "u" and re.fullmatch(r"[0-9A-Fa-f]{4}", hex_digits):
                parts.append(chr(int(hex_digits, 16)))
                index += 4
            else:
                parts.append(nxt)
        elif char == '"':
            return "".join(parts), index
        else:
            parts.append(char)
    raise MppParseError("unterminated quoted-string")


def _auth_params(text: str) -> dict[str, str]:
    result: dict[str, str] = {}
    index = 0
    while index < len(text):
        while index < len(text) and (text[index].isspace() or text[index] == ","):
            index += 1
        if index >= len(text):
            break
        match = _KEY.match(text, index)
        if match is None:
            raise MppParseError("malformed auth-param")
        key = match.group(0).lower()
        index = match.end()
        while index < len(text) and text[index].isspace():
            index += 1
        if index >= len(text) or text[index] != "=":
            break  # another auth scheme begins here
        index += 1
        while index < len(text) and text[index].isspace():
            index += 1
        if index < len(text) and text[index] == '"':
            value, index = _read_quoted(text, index + 1)
        else:
            end = text.find(",", index)
            end = len(text) if end == -1 else end
            value, index = text[index:end].strip(), end
        if key in result:
            raise MppParseError(f"duplicate parameter: {key}")
        result[key] = value
    return result


def _decode_request(encoded: str) -> dict[str, Any]:
    if not _REQUEST_ALPHABET.fullmatch(encoded):
        raise MppParseError("request is not base64url")
    text = encoded.replace("-", "+").replace("_", "/").rstrip("=")
    if len(text) % 4 == 1:
        raise MppParseError("request is not base64url")
    try:
        decoded = json.loads(base64.b64decode(text + "=" * (-len(text) % 4)))
    except (binascii.Error, ValueError) as exc:
        raise MppParseError("request is not base64url JSON") from exc
    if not isinstance(decoded, dict):
        raise MppParseError("request is not a JSON object")
    return decoded


def _challenge(chunk: str) -> MppChallenge:
    params = _auth_params(chunk[len(_SCHEME) :].lstrip())
    request = params.get("request")
    if not request:
        raise MppParseError("missing request parameter")
    if len(request) > MAX_REQUEST_LENGTH:
        raise MppParseError("request parameter too large")
    method = params.get("method", "")
    if method and not _METHOD.fullmatch(method):
        raise MppParseError(f"invalid method: {method!r}")
    for field in ("id", "realm", "method", "intent"):
        if not params.get(field):
            raise MppParseError(f"missing {field} parameter")
    return MppChallenge(
        id=params["id"],
        realm=params["realm"],
        method=method,
        intent=params["intent"],
        request=_decode_request(request),
    )


def parse_payment_challenges(header: str) -> list[MppChallenge]:
    """Every `Payment` challenge in a `WWW-Authenticate` value.

    Raises `MppParseError` when there is no `Payment` scheme or one is
    malformed. Other schemes (Bearer, Basic) are skipped, not errors.
    """
    starts = _scheme_starts(header)
    if not starts:
        raise MppParseError("no Payment schemes found")
    challenges: list[MppChallenge] = []
    for position, start in enumerate(starts):
        end = starts[position + 1] if position + 1 < len(starts) else len(header)
        chunk = re.sub(r",\s*$", "", header[start:end])
        challenges.append(_challenge(chunk))
    return challenges
