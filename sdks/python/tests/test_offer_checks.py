from __future__ import annotations

from dataclasses import replace
from typing import Any

import pytest

from tollway.errors import TollwayError
from tollway.offer_checks import (
    OfferChecks,
    OfferNetworkMismatchError,
    OfferRejectedError,
    passes_allowlists,
    resource_identity,
    run_offer_checks,
    validate_offer_checks,
)
from tollway.types import PaymentOffer

OFFER = PaymentOffer(
    resource="https://api.example.test/quotes/latest?pair=usd",
    amount="100",
    asset="USDC",
    pay_to="GPAYEE",
    network="testnet",
    models=("x402",),
)
REQUEST = "https://api.example.test/quotes/latest?pair=usd"


def rejected(
    offer: PaymentOffer, checks: OfferChecks | None = None, request: str = REQUEST
) -> str:
    with pytest.raises(OfferRejectedError) as caught:
        run_offer_checks(offer, request, "testnet", checks)
    assert caught.value.code == "offer-rejected"
    return caught.value.check_name


def test_a_plain_offer_passes() -> None:
    run_offer_checks(OFFER, REQUEST, "testnet")


def test_resource_identity_is_path_and_query() -> None:
    assert resource_identity("https://a.test/x?y=1#frag") == "/x?y=1"
    assert resource_identity("https://a.test") == "/"
    assert resource_identity("/x?y=1") == "/x?y=1"


def test_origin_is_ignored_but_path_and_query_are_not() -> None:
    run_offer_checks(OFFER, "http://127.0.0.1:3000/quotes/latest?pair=usd", "testnet")
    assert rejected(OFFER, request="https://api.example.test/report") == "structural"
    assert rejected(OFFER, request=REQUEST.replace("usd", "eur")) == "structural"


@pytest.mark.parametrize(
    "change",
    [
        {"pay_to": " "},
        {"asset": ""},
        {"models": ()},
        {"amount": "-1"},
        {"amount": "1.5"},
        {"amount": "0"},
    ],
)
def test_structural_failures(change: dict[str, Any]) -> None:
    assert rejected(replace(OFFER, **change)) == "structural"


def test_zero_amount_is_allowed_when_configured() -> None:
    run_offer_checks(
        replace(OFFER, amount="0"),
        REQUEST,
        "testnet",
        OfferChecks(allow_zero_amount=True),
    )


def test_network_mismatch_has_its_own_code() -> None:
    with pytest.raises(OfferNetworkMismatchError) as caught:
        run_offer_checks(replace(OFFER, network="mainnet"), REQUEST, "testnet")
    assert caught.value.code == "offer-network-mismatch"


def test_structural_runs_before_network() -> None:
    assert rejected(replace(OFFER, network="mainnet", amount="x")) == "structural"


def test_allowed_assets() -> None:
    checks = OfferChecks(allowed_assets=["USDC"])
    run_offer_checks(OFFER, REQUEST, "testnet", checks)
    assert rejected(replace(OFFER, asset="EVIL"), checks) == "allowedAssets"


def test_max_amount_fails_closed_and_compares_as_integers() -> None:
    checks = OfferChecks(max_amount={"USDC": "100"})
    run_offer_checks(OFFER, REQUEST, "testnet", checks)
    assert rejected(replace(OFFER, amount="101"), checks) == "maxAmount"
    assert rejected(replace(OFFER, asset="OTHER"), checks) == "maxAmount"
    big = OfferChecks(max_amount={"USDC": "9" * 40})
    run_offer_checks(replace(OFFER, amount="9" * 39), REQUEST, "testnet", big)


def test_an_asset_named_like_a_dict_member_has_no_entry() -> None:
    checks = OfferChecks(max_amount={"USDC": "100"})
    assert rejected(replace(OFFER, asset="__class__"), checks) == "maxAmount"


def test_allowed_payees() -> None:
    checks = OfferChecks(allowed_payees=["GPAYEE"])
    run_offer_checks(OFFER, REQUEST, "testnet", checks)
    assert rejected(replace(OFFER, pay_to="GEVIL"), checks) == "allowedPayees"


def test_checks_run_in_the_documented_order() -> None:
    checks = OfferChecks(
        allowed_assets=["USDC"], max_amount={"USDC": "1"}, allowed_payees=["GOTHER"]
    )
    assert rejected(replace(OFFER, asset="X"), checks) == "allowedAssets"
    assert rejected(OFFER, checks) == "maxAmount"
    assert rejected(replace(OFFER, amount="1"), checks) == "allowedPayees"


def test_allowlists_for_option_selection() -> None:
    checks = OfferChecks(allowed_payees=["GPAYEE"], allowed_assets=["USDC"])
    assert passes_allowlists("GPAYEE", "USDC", checks)
    assert not passes_allowlists("GEVIL", "USDC", checks)
    assert not passes_allowlists("GPAYEE", "EVIL", checks)
    assert passes_allowlists("GANY", "ANY", None)


@pytest.mark.parametrize(
    "checks",
    [
        OfferChecks(max_amount={"": "1"}),
        OfferChecks(max_amount={"USDC": "1.5"}),
        OfferChecks(allowed_payees=[""]),
        OfferChecks(allowed_assets=[""]),
        OfferChecks(require_network="mainnet"),
    ],
)
def test_bad_configuration_fails_at_startup(checks: OfferChecks) -> None:
    with pytest.raises(ValueError):
        validate_offer_checks(checks, "testnet")


def test_good_configuration_validates() -> None:
    validate_offer_checks(
        OfferChecks(max_amount={"USDC": "1"}, require_network="testnet"), "testnet"
    )


def test_rejections_are_tollway_errors() -> None:
    assert issubclass(OfferRejectedError, TollwayError)
