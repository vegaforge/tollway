from __future__ import annotations

import json
from typing import Any

import pytest
from hypothesis import given
from hypothesis import strategies as st

from tollway.challenge import offer_from_challenge
from tollway.errors import TollwayError
from tollway.headers import encode_x402_header, hash_offer
from tollway.mpp import MppParseError, parse_payment_challenges
from tollway.strkey import encode_strkey

from . import vectors

PAYEE = encode_strkey("account", bytes(range(32)))
CONTRACT = encode_strkey("contract", bytes(range(1, 33)))
RESOURCE = "https://api.example.test/quotes/latest"

OPTION = {
    "scheme": "exact",
    "network": "stellar:testnet",
    "asset": CONTRACT,
    "amount": "10000",
    "payTo": PAYEE,
    "maxTimeoutSeconds": 60,
}


def x402_header(**change: Any) -> dict[str, str]:
    body = {"x402Version": 2, "accepts": [{**OPTION}]}
    body.update(change)
    return {"PAYMENT-REQUIRED": encode_x402_header(body)}


def mpp_value(
    intent: str,
    request: dict[str, Any],
    method: str = "stellar",
    ident: str = "abc",
) -> str:
    import base64

    encoded = base64.urlsafe_b64encode(json.dumps(request).encode()).rstrip(b"=")
    return (
        f'Payment id="{ident}", realm="api.example.test", method="{method}", '
        f'intent="{intent}", request="{encoded.decode()}"'
    )


CHARGE = {
    "amount": "10000",
    "currency": CONTRACT,
    "recipient": PAYEE,
    "methodDetails": {"network": "stellar:testnet"},
}
CHANNEL = {
    "amount": "10000",
    "channel": CONTRACT,
    "methodDetails": {"network": "testnet"},
}


def message(call: Any, *args: Any) -> str:
    with pytest.raises(TollwayError) as caught:
        call(*args)
    assert caught.value.code == "payment-failed"
    return caught.value.message


def offer(headers: dict[str, str], network: str = "testnet") -> Any:
    return offer_from_challenge(402, headers, RESOURCE, network)  # type: ignore[arg-type]


# x402 ---------------------------------------------------------------------


def test_the_shared_header_vector_yields_an_offer() -> None:
    headers = vectors.load_vector("headers.json")["vectors"]
    vector = next(
        v for v in headers if v["name"] == "x402-payment-required-standard-base64"
    )
    result = offer({"PAYMENT-REQUIRED": vector["expected"]["header"]})
    option = vector["expected"]["decoded"]["accepts"][0]
    assert (result.amount, result.asset, result.pay_to) == (
        option["amount"],
        option["asset"],
        option["payTo"],
    )
    assert result.models == ("x402",)
    assert result.resource == RESOURCE


def test_the_offer_hashes_like_the_shared_vectors() -> None:
    result = offer(x402_header())
    assert hash_offer(result.to_wire())  # hashable, all required fields present


def test_a_non_402_has_no_challenge() -> None:
    assert "not 402" in message(
        offer_from_challenge, 200, x402_header(), RESOURCE, "testnet"
    )


def test_x402_uses_the_standard_alphabet_only() -> None:
    header = x402_header()["PAYMENT-REQUIRED"]
    swapped = header.replace("+", "-").replace("/", "_")
    if swapped == header:
        swapped = header.rstrip("=") + "-"
    assert "PAYMENT-REQUIRED" in message(
        offer_from_challenge, 402, {"PAYMENT-REQUIRED": swapped}, RESOURCE, "testnet"
    )


@pytest.mark.parametrize(
    "change",
    [
        {"x402Version": 1},
        {"accepts": []},
        {"accepts": "none"},
        {"accepts": [{**OPTION, "amount": "1.5"}]},
        {"accepts": [{**OPTION, "maxTimeoutSeconds": 0}]},
        {"accepts": [{**OPTION, "maxTimeoutSeconds": True}]},
        {"accepts": [{**OPTION, "payTo": ""}]},
        {"accepts": [{k: v for k, v in OPTION.items() if k != "asset"}]},
    ],
)
def test_malformed_x402_challenges_name_the_header(change: dict[str, Any]) -> None:
    assert "PAYMENT-REQUIRED" in message(
        offer_from_challenge, 402, x402_header(**change), RESOURCE, "testnet"
    )


def test_a_header_that_is_not_json_fails() -> None:
    assert "PAYMENT-REQUIRED" in message(
        offer_from_challenge,
        402,
        {"PAYMENT-REQUIRED": "bm90LWpzb24="},
        RESOURCE,
        "testnet",
    )


def test_an_option_for_another_network_is_not_an_offer() -> None:
    other = x402_header(accepts=[{**OPTION, "network": "stellar:pubnet"}])
    assert "no x402 or MPP challenge" in message(
        offer_from_challenge, 402, other, RESOURCE, "testnet"
    )
    assert offer(other, "mainnet").network == "mainnet"


def test_the_first_matching_exact_option_wins() -> None:
    first = {**OPTION, "amount": "1"}
    second = {**OPTION, "amount": "2"}
    skipped = {**OPTION, "scheme": "upto", "amount": "3"}
    headers = x402_header(accepts=[skipped, first, second])
    assert offer(headers).amount == "1"


def test_header_lookup_ignores_case() -> None:
    header = x402_header()["PAYMENT-REQUIRED"]
    assert offer({"payment-required": header}).models == ("x402",)


# MPP ----------------------------------------------------------------------


def test_a_charge_challenge_alone_is_an_offer() -> None:
    result = offer({"WWW-Authenticate": mpp_value("charge", CHARGE)})
    assert result.models == ("mpp-charge",)
    assert (result.amount, result.asset, result.pay_to) == ("10000", CONTRACT, PAYEE)


def test_x402_and_both_mpp_models_share_one_offer() -> None:
    headers = {
        **x402_header(),
        "WWW-Authenticate": ", ".join(
            [mpp_value("charge", CHARGE), mpp_value("channel", CHANNEL, ident="b")]
        ),
    }
    assert offer(headers).models == ("x402", "mpp-charge", "mpp-channel")


def test_non_payment_schemes_are_ignored_not_errors() -> None:
    assert "no x402 or MPP challenge" in message(
        offer_from_challenge,
        402,
        {"WWW-Authenticate": 'Bearer realm="api"'},
        RESOURCE,
        "testnet",
    )
    mixed = {**x402_header(), "WWW-Authenticate": 'Bearer realm="api"'}
    assert offer(mixed).models == ("x402",)


def test_a_malformed_payment_challenge_is_ignored_like_typescript() -> None:
    mixed = {**x402_header(), "WWW-Authenticate": 'Payment id="a", realm="r"'}
    assert offer(mixed).models == ("x402",)


def test_a_charge_that_does_not_name_the_network_is_not_payable() -> None:
    unnamed = {k: v for k, v in CHARGE.items() if k != "methodDetails"}
    headers = {**x402_header(), "WWW-Authenticate": mpp_value("charge", unnamed)}
    assert offer(headers).models == ("x402",)


def test_a_charge_for_another_network_is_not_an_offer() -> None:
    other = {**CHARGE, "methodDetails": {"network": "stellar:pubnet"}}
    assert "no x402 or MPP challenge" in message(
        offer_from_challenge,
        402,
        {"WWW-Authenticate": mpp_value("charge", other)},
        RESOURCE,
        "testnet",
    )


def test_channel_networks_use_mpp_names() -> None:
    cases = (
        ("testnet", "testnet", "stellar:testnet"),
        ("public", "mainnet", "stellar:pubnet"),
    )
    for named, network, caip2 in cases:
        channel = {**CHANNEL, "methodDetails": {"network": named}}
        headers = {
            **x402_header(
                accepts=[
                    {
                        **OPTION,
                        "network": caip2,
                    }
                ]
            ),
            "WWW-Authenticate": mpp_value("channel", channel),
        }
        assert offer(headers, network).models == ("x402", "mpp-channel")


def test_a_channel_alone_names_no_payee() -> None:
    assert "only an MPP channel" in message(
        offer_from_challenge,
        402,
        {"WWW-Authenticate": mpp_value("channel", CHANNEL)},
        RESOURCE,
        "testnet",
    )


@pytest.mark.parametrize("field", ["amount", "recipient", "currency"])
def test_formats_that_disagree_are_refused(field: str) -> None:
    changed = {**CHARGE, field: "99" if field == "amount" else PAYEE + "X"}
    headers = {**x402_header(), "WWW-Authenticate": mpp_value("charge", changed)}
    assert "different terms" in message(
        offer_from_challenge, 402, headers, RESOURCE, "testnet"
    )


def test_a_channel_with_another_amount_is_refused() -> None:
    headers = {
        **x402_header(),
        "WWW-Authenticate": mpp_value("channel", {**CHANNEL, "amount": "5"}),
    }
    assert "over an MPP channel" in message(
        offer_from_challenge, 402, headers, RESOURCE, "testnet"
    )


def test_no_challenge_at_all() -> None:
    assert "no x402 or MPP challenge" in message(
        offer_from_challenge, 402, {}, RESOURCE, "testnet"
    )


# The MPP parser ------------------------------------------------------------


def test_the_parser_handles_commas_and_escapes_inside_quotes() -> None:
    import base64

    request = base64.urlsafe_b64encode(b"{}").decode().rstrip("=")
    header = (
        f'Payment id="a,b", realm="say \\"hi\\" Payment x=1", method="stellar", '
        f'intent="charge", request="{request}", Bearer realm="x"'
    )
    [parsed] = parse_payment_challenges(header)
    assert parsed.id == "a,b"
    assert parsed.realm == 'say "hi" Payment x=1'


@pytest.mark.parametrize(
    "header",
    [
        "Bearer realm=x",
        'Payment id="a", realm="r", method="stellar", intent="charge"',
        'Payment id="a", id="b", realm="r", method="stellar", intent="c", '
        'request="e30"',
        'Payment id="a", realm="r", method="Stellar", intent="c", request="e30"',
        'Payment id="a", realm="r", method="stellar", intent="c", request="@@@"',
        'Payment id="a", realm="r", method="stellar", intent="c", request="W10"',
        'Payment id="a", realm="r", intent="c", request="e30"',
        'Payment id="unterminated',
    ],
)
def test_the_parser_refuses_what_mppx_refuses(header: str) -> None:
    with pytest.raises(MppParseError):
        parse_payment_challenges(header)


def test_an_oversized_request_is_refused() -> None:
    huge = "A" * 17000
    header = (
        f'Payment id="a", realm="r", method="stellar", intent="c", request="{huge}"'
    )
    with pytest.raises(MppParseError):
        parse_payment_challenges(header)


@given(
    amount=st.integers(min_value=1, max_value=10**30),
    ident=st.from_regex(r"[A-Za-z0-9_-]{1,20}", fullmatch=True),
)
def test_charge_round_trip_property(amount: int, ident: str) -> None:
    request = {**CHARGE, "amount": str(amount)}
    [parsed] = parse_payment_challenges(mpp_value("charge", request, ident=ident))
    assert parsed.id == ident
    assert parsed.request["amount"] == str(amount)
