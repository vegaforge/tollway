from __future__ import annotations

import re
from typing import Any

import pytest
from hypothesis import given
from hypothesis import strategies as st

from tollway.amounts import format_amount, is_amount, parse_amount
from tollway.assets import parse_asset
from tollway.encoding import (
    base64_to_bytes,
    base64url_to_bytes,
    bytes_to_base64,
    bytes_to_base64url,
)
from tollway.errors import TollwayError
from tollway.networks import (
    STELLAR_PUBNET_CAIP2,
    STELLAR_TESTNET_CAIP2,
    caip2_to_network,
    is_stellar_asset_address,
    is_stellar_destination_address,
    network_passphrase,
    network_to_caip2,
)
from tollway.strkey import decode_strkey, encode_strkey
from tollway.types import SETTLEMENT_MODELS, PaymentOffer

from . import vectors

ISSUER = encode_strkey("account", bytes(range(32)))
CONTRACT = encode_strkey("contract", bytes(range(1, 33)))

OFFER = {
    "resource": "https://example.test/quotes/latest",
    "amount": "10000",
    "asset": CONTRACT,
    "payTo": ISSUER,
    "network": "testnet",
    "models": ["x402", "mpp-charge"],
}


def _code(call: Any, *args: Any) -> str:
    with pytest.raises(TollwayError) as caught:
        call(*args)
    return str(caught.value.code)


# Amounts ------------------------------------------------------------------


@pytest.mark.parametrize("text", ["0", "1", "10000000", "9" * 40])
def test_amounts_round_trip(text: str) -> None:
    assert format_amount(parse_amount(text)) == text


@pytest.mark.parametrize(
    "text",
    ["", "-1", "+1", " 1", "1 ", "1.0", "1e3", "0x10", "1_000", "١٢٣", "1\n", "NaN"],
)
def test_amounts_reject_everything_but_ascii_digits(text: str) -> None:
    assert _code(parse_amount, text) == "invalid-amount"
    assert not is_amount(text)


def test_amounts_accept_leading_zeros_like_typescript_but_format_canonically() -> None:
    assert parse_amount("007") == 7
    assert format_amount(7) == "7"


@pytest.mark.parametrize("value", [-1, True, 1.5])
def test_format_amount_rejects_non_amounts(value: Any) -> None:
    assert _code(format_amount, value) == "invalid-amount"


@given(st.integers(min_value=0))
def test_amount_round_trip_property(value: int) -> None:
    assert parse_amount(format_amount(value)) == value


@given(
    st.text(alphabet="0123456789", min_size=1).filter(lambda s: s[0] != "0" or s == "0")
)
def test_amount_string_round_trip_property(text: str) -> None:
    assert format_amount(parse_amount(text)) == text


# Networks -----------------------------------------------------------------


def test_caip2_mapping_matches_the_wire() -> None:
    assert network_to_caip2("testnet") == STELLAR_TESTNET_CAIP2 == "stellar:testnet"
    assert network_to_caip2("mainnet") == STELLAR_PUBNET_CAIP2 == "stellar:pubnet"
    assert caip2_to_network("stellar:testnet") == "testnet"
    assert caip2_to_network("stellar:pubnet") == "mainnet"


@pytest.mark.parametrize("value", ["stellar:*", "eip155:1", "stellar:mainnet", ""])
def test_unknown_chains_are_rejected(value: str) -> None:
    assert _code(caip2_to_network, value) == "payment-failed"


def test_passphrases() -> None:
    assert network_passphrase("testnet") == "Test SDF Network ; September 2015"
    assert (
        network_passphrase("mainnet")
        == "Public Global Stellar Network ; September 2015"
    )


def test_address_shape_checks_match_typescript() -> None:
    assert is_stellar_destination_address(ISSUER)
    assert is_stellar_destination_address(CONTRACT)
    assert not is_stellar_destination_address("not-an-address")
    assert is_stellar_asset_address(CONTRACT)
    assert not is_stellar_asset_address(ISSUER)
    assert not is_stellar_asset_address("native")


# Strkey and assets ---------------------------------------------------------


def test_strkey_round_trips_and_checks_the_checksum() -> None:
    assert decode_strkey(ISSUER) == ("account", bytes(range(32)))
    assert decode_strkey(CONTRACT) == ("contract", bytes(range(1, 33)))
    broken = ISSUER[:-1] + ("A" if ISSUER[-1] != "A" else "B")
    assert decode_strkey(broken) is None
    assert decode_strkey("G" + "A" * 55) is None
    assert decode_strkey(ISSUER.lower()) is None


def test_asset_forms() -> None:
    assert parse_asset("native").kind == "native"
    contract = parse_asset(CONTRACT)
    assert (contract.kind, contract.contract) == ("contract", CONTRACT)
    classic = parse_asset(f"USDC:{ISSUER}")
    assert (classic.kind, classic.code, classic.issuer) == ("classic", "USDC", ISSUER)
    assert str(classic) == f"USDC:{ISSUER}"


@pytest.mark.parametrize(
    "text",
    ["", "XLM", "USDC:", ":" + ISSUER, f"USDC:{CONTRACT}", f"TOOLONGASSET99:{ISSUER}"],
)
def test_bad_assets_are_rejected(text: str) -> None:
    assert _code(parse_asset, text) == "payment-failed"


def test_classic_asset_with_a_bad_issuer_checksum_is_rejected() -> None:
    broken = ISSUER[:-1] + ("A" if ISSUER[-1] != "A" else "B")
    assert _code(parse_asset, f"USDC:{broken}") == "payment-failed"


@given(
    st.from_regex(r"[A-Za-z0-9]{1,12}", fullmatch=True),
    st.binary(min_size=32, max_size=32),
)
def test_classic_asset_round_trip_property(code: str, key: bytes) -> None:
    text = f"{code}:{encode_strkey('account', key)}"
    assert str(parse_asset(text)) == text


# Encoding -----------------------------------------------------------------


@given(st.binary())
def test_base64url_round_trip_property(data: bytes) -> None:
    encoded = bytes_to_base64url(data)
    assert "=" not in encoded
    assert base64url_to_bytes(encoded) == data


@given(st.binary())
def test_base64_round_trip_property(data: bytes) -> None:
    assert base64_to_bytes(bytes_to_base64(data)) == data


@pytest.mark.parametrize("text", ["AA==", "AA+/", "A", "AA AA", "AAAA\n"])
def test_base64url_is_strict(text: str) -> None:
    assert _code(base64url_to_bytes, text) == "invalid-signature-encoding"


@pytest.mark.parametrize("text", ["AA-_", "AAA", "AA=A", "AAAA\n"])
def test_base64_is_strict(text: str) -> None:
    assert _code(base64_to_bytes, text) == "invalid-signature-encoding"


# Offers -------------------------------------------------------------------


def test_offer_round_trips_over_the_wire() -> None:
    offer = PaymentOffer.from_wire(OFFER)
    assert offer.pay_to == ISSUER
    assert offer.models == ("x402", "mpp-charge")
    assert offer.to_wire() == OFFER
    full = {
        **OFFER,
        "mppSessionSupported": True,
        "facilitatorUrl": "https://f.test",
        "quote": "q",
    }
    assert PaymentOffer.from_wire(full).to_wire() == full


@pytest.mark.parametrize(
    "change",
    [
        {"amount": "1.5"},
        {"amount": 5},
        {"network": "pubnet"},
        {"models": []},
        {"models": ["x402", "lightning"]},
        {"models": "x402"},
        {"resource": None},
        {"mppSessionSupported": "yes"},
        {"quote": 3},
    ],
)
def test_bad_offers_are_rejected(change: dict[str, Any]) -> None:
    assert _code(PaymentOffer.from_wire, {**OFFER, **change}) == "offer-rejected"


def test_missing_offer_fields_are_rejected() -> None:
    for field in OFFER:
        broken = {k: v for k, v in OFFER.items() if k != field}
        assert _code(PaymentOffer.from_wire, broken) == "offer-rejected"


def test_settlement_models_match_typescript() -> None:
    assert SETTLEMENT_MODELS == ("x402", "mpp-charge", "mpp-channel")


# Error codes --------------------------------------------------------------


def test_error_codes_match_the_typescript_union() -> None:
    from typing import get_args

    from tollway.errors import TollwayErrorCode

    source = (vectors.REPO_ROOT / "packages/core/src/errors.ts").read_text("utf-8")
    union = source.split("export type TollwayErrorCode =")[1].split(";")[0]
    typescript = re.findall(r'"([a-z0-9-]+)"', union)
    assert typescript, "found no error codes in errors.ts"
    assert list(get_args(TollwayErrorCode)) == typescript


def test_error_carries_code_message_and_cause() -> None:
    cause = ValueError("boom")
    error = TollwayError("payment-failed", "failed", cause)
    assert (error.code, error.message, error.cause) == (
        "payment-failed",
        "failed",
        cause,
    )
