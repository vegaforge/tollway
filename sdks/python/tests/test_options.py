from __future__ import annotations

import base64
import json
from typing import Any, cast

import pytest

from tollway.errors import TollwayError
from tollway.options import ChannelThreshold, Traffic, select_model
from tollway.quote import MAX_QUOTE_LENGTH, parse_quote, read_quote
from tollway.types import PaymentOffer, SettlementModel


def offer(*models: str) -> PaymentOffer:
    return PaymentOffer(
        resource="/r",
        amount="1",
        asset="USDC",
        pay_to="GP",
        network="testnet",
        models=cast(Any, models),
    )


def code(candidate: PaymentOffer | None, **kwargs: Any) -> str:
    with pytest.raises(TollwayError) as caught:
        select_model(candidate, **kwargs)
    return str(caught.value.code)


def test_the_cheapest_model_both_sides_accept_wins() -> None:
    decision = select_model(offer("mpp-channel", "mpp-charge", "x402"))
    assert (decision.model, decision.reason) == ("x402", "offer")
    assert select_model(offer("mpp-channel", "mpp-charge")).model == "mpp-charge"


def test_the_client_may_narrow_the_models() -> None:
    chosen = select_model(offer("x402", "mpp-charge"), allowed_models=["mpp-charge"])
    assert chosen.model == "mpp-charge"


def test_no_viable_model() -> None:
    assert code(offer("x402"), allowed_models=["mpp-charge"]) == "no-viable-model"
    assert code(offer("x402"), allowed_models=[]) == "no-viable-model"


def test_an_override_wins_even_without_an_offer() -> None:
    decision = select_model(None, override="mpp-charge")
    assert (decision.model, decision.reason) == ("mpp-charge", "override")


def test_overriding_to_a_channel_for_a_quarantined_counterparty_fails() -> None:
    assert (
        code(None, override="mpp-channel", quarantined=True, counterparty="G")
        == "counterparty-quarantined"
    )
    assert select_model(None, override="x402", quarantined=True).model == "x402"


def test_a_quarantined_counterparty_never_gets_a_channel() -> None:
    decision = select_model(offer("mpp-channel", "mpp-charge"), quarantined=True)
    assert (decision.model, decision.reason) == ("mpp-charge", "quarantined")
    assert code(offer("mpp-channel"), quarantined=True) == "no-viable-model"


def test_without_an_offer_x402_is_the_default() -> None:
    decision = select_model(None)
    assert (decision.model, decision.reason) == ("x402", "default")
    assert select_model(None, allowed_models=["mpp-channel"]).model == "mpp-channel"
    assert select_model(None, quarantined=True).reason == "quarantined"


def test_without_an_offer_and_nothing_allowed() -> None:
    assert code(None, allowed_models=[]) == "no-viable-model"
    assert (
        code(None, allowed_models=["mpp-channel"], quarantined=True)
        == "no-viable-model"
    )


def test_traffic_promotes_to_a_channel_only_when_configured() -> None:
    busy = Traffic(requests_per_minute=100, window_seconds=120)
    threshold = ChannelThreshold(requests_per_minute=60, min_window_seconds=60)
    both = offer("x402", "mpp-channel")
    assert select_model(both, traffic=busy).model == "x402"
    promoted = select_model(both, traffic=busy, channel_threshold=threshold)
    assert (promoted.model, promoted.reason) == ("mpp-channel", "traffic")


@pytest.mark.parametrize(
    "traffic",
    [Traffic(10, 120), Traffic(100, 5)],
)
def test_a_short_or_quiet_window_does_not_promote(traffic: Traffic) -> None:
    threshold = ChannelThreshold(60, 60)
    assert (
        select_model(
            offer("x402", "mpp-channel"), traffic=traffic, channel_threshold=threshold
        ).model
        == "x402"
    )


def test_promotion_needs_the_offer_the_policy_and_no_quarantine() -> None:
    busy = Traffic(100, 120)
    threshold = ChannelThreshold(60, 60)
    both = offer("x402", "mpp-channel")

    def pick(
        candidate: PaymentOffer | None,
        allowed: list[SettlementModel] | None = None,
        quarantined: bool = False,
    ) -> str:
        return select_model(
            candidate,
            allowed_models=allowed,
            quarantined=quarantined,
            traffic=busy,
            channel_threshold=threshold,
        ).model

    assert pick(offer("x402")) == "x402"
    assert pick(both, allowed=["x402"]) == "x402"
    assert pick(both, quarantined=True) == "x402"
    assert pick(None) == "mpp-channel"


def test_a_bad_threshold_is_refused() -> None:
    assert code(None, channel_threshold=ChannelThreshold(0, 60)) == "invalid-policy"
    assert code(None, channel_threshold=ChannelThreshold(60, -1)) == "invalid-policy"


# Quotes -------------------------------------------------------------------


def token(**change: object) -> str:
    payload = {
        "version": 1,
        "id": "q-1",
        "resource": "/r",
        "amount": "1",
        "expiresAt": 1_000,
        **change,
    }
    encoded = base64.urlsafe_b64encode(json.dumps(payload).encode()).rstrip(b"=")
    return f"{encoded.decode()}.mac"


def test_a_quote_parses_and_expires() -> None:
    quote = parse_quote(token())
    assert (quote.id, quote.resource, quote.amount, quote.expires_at) == (
        "q-1",
        "/r",
        "1",
        1000,
    )
    assert quote.token == token()
    assert not quote.is_expired(1000)
    assert quote.is_expired(1001)


def test_a_missing_header_is_no_quote() -> None:
    assert read_quote({}) is None
    quote = read_quote({"tollway-quote": token()}, resource="/r", amount="1")
    assert quote is not None and quote.id == "q-1"


@pytest.mark.parametrize(
    "bad",
    [
        "",
        "nodot",
        "a.b.c",
        "!!!.mac",
        "e30.mac",
        token(version=2),
        token(id=1),
        token(amount="1.5"),
        token(expiresAt="soon"),
        token(expiresAt=True),
        "bm90LWpzb24.mac",
        "A" * (MAX_QUOTE_LENGTH + 1) + ".m",
    ],
)
def test_bad_quotes_are_invalid(bad: str) -> None:
    with pytest.raises(TollwayError) as caught:
        parse_quote(bad)
    assert caught.value.code == "invalid-quote"


def test_a_quote_for_another_resource_or_price_is_invalid() -> None:
    wrong: list[dict[str, str]] = [{"resource": "/other"}, {"amount": "2"}]
    for kwargs in wrong:
        with pytest.raises(TollwayError) as caught:
            read_quote({"TOLLWAY-QUOTE": token()}, **kwargs)
        assert caught.value.code == "invalid-quote"
