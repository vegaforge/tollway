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
)
from tollway.errors import TollwayError

from . import vectors

HEADERS = vectors.load_vector("headers.json")


@pytest.mark.parametrize(
    "vector", HEADERS["vectors"], ids=[vector["name"] for vector in HEADERS["vectors"]]
)
def test_header_codecs_match_shared_vectors(vector: dict[str, Any]) -> None:
    assert encode_x402_header(vector["value"]) == vector["standardBase64"]
    assert decode_x402_header(vector["standardBase64"]) == vector["value"]
    assert encode_header(vector["value"]) == vector["base64Url"]
    assert decode_header(vector["base64Url"]) == vector["value"]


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
