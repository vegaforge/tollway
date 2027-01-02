from __future__ import annotations

import base64
from typing import Any

import pytest

from tollway import (
    PAYMENT_REQUIRED_HEADER,
    decode_header,
    decode_x402_header,
    encode_header,
    encode_x402_header,
    read_header,
    read_mpp_credential,
)
from tollway.errors import TollwayError

from . import vectors

HEADERS = vectors.load_vector("headers.json")


def _decoders(name: str) -> tuple[Any, Any]:
    if name.startswith("tollway-"):
        return encode_header, decode_header
    return encode_x402_header, decode_x402_header


@pytest.mark.parametrize(
    "vector", HEADERS["vectors"], ids=[vector["name"] for vector in HEADERS["vectors"]]
)
def test_header_codecs_match_shared_vectors(vector: dict[str, Any]) -> None:
    name, given, expected = vector["name"], vector["input"], vector["expected"]
    if name.startswith("mpp-authorization"):
        assert read_mpp_credential(given["headers"]) == expected["value"]
    elif name == "header-lookup-is-case-insensitive":
        assert read_header(given["headers"], given["name"]) == expected["value"]
    else:
        encode, decode = _decoders(name)
        if expected.get("throws"):
            with pytest.raises(TollwayError):
                decode(given["value"])
        elif "header" in expected:
            # The vector stores `value` with sorted keys while the header keeps
            # the sender's key order, so the encoder is checked by round trip.
            assert decode(encode(given["value"])) == given["value"]
            assert decode(expected["header"]) == expected["decoded"]
        else:
            # A decoder-only case: the value is already an encoded header.
            assert decode(given["value"]) == expected["decoded"]


def test_tollway_headers_decode_with_padding() -> None:
    value = {"resource": "https://example.test/quotes/latest"}
    encoded = encode_header(value)
    assert decode_header(encoded + "=" * (-len(encoded) % 4)) == value


def test_x402_headers_refuse_the_base64url_alphabet() -> None:
    with pytest.raises(TollwayError) as error:
        decode_x402_header("AAAA-w==")
    assert error.value.code == "invalid-signature-encoding"


def test_x402_headers_refuse_malformed_base64() -> None:
    with pytest.raises(TollwayError) as error:
        decode_x402_header("!!!")
    assert error.value.code == "invalid-signature-encoding"


def test_headers_refuse_payloads_that_are_not_json() -> None:
    encoded = base64.b64encode(b"not-json").decode("ascii")
    with pytest.raises(TollwayError) as error:
        decode_x402_header(encoded)
    assert error.value.code == "invalid-signature-encoding"


def test_header_lookup_is_case_insensitive_and_takes_the_first_value() -> None:
    headers = {
        "Content-Type": "application/json",
        "payment-signature": ["first", "second"],
        "PAYMENT-RESPONSE": "response",
    }
    assert read_header(headers, PAYMENT_REQUIRED_HEADER.lower()) is None
    assert read_header(headers, "payment-signature") == "first"
    assert read_header(headers, "PAYMENT-RESPONSE") == "response"


def test_header_lookup_returns_none_for_empty_or_missing_values() -> None:
    assert read_header({"X-Empty": []}, "x-empty") is None
    assert read_header({}, "missing") is None


@pytest.mark.parametrize(
    "bad_header",
    [
        "eyJh!!IjoxMjN9",  # non-alphabet characters in middle
        "eyJhIjoxMjN9!!",  # non-alphabet characters at end
        "eyJh IjoxfQ",  # whitespace inside payload
        "eyJhIjoxfQ===",  # excess trailing padding (3 '=')
        "eyJhIjoxfQ=",  # truncated padding (needs '==')
        "eyJhIjoxMjN9=",  # spurious padding on 4-char multiple
        "eyJhIjoxMn0==",  # extra padding when only one '=' is valid
        "eyJh=IjoxMjN9",  # interior '='
        "eyJhIjoxMjN9A",  # impossible base64 length (len % 4 == 1)
        "e31=",  # non-canonical trailing pad bits for "{}" (canonical is "e30=")
        "eyJhIjoi+/--In0",  # mixed standard base64 and base64url alphabets
    ],
)
def test_tollway_headers_reject_malformed_base64url_and_padding(
    bad_header: str,
) -> None:
    with pytest.raises(TollwayError) as error:
        decode_header(bad_header)
    assert error.value.code == "invalid-signature-encoding"
