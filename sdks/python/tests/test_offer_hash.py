from __future__ import annotations

from typing import Any

import pytest

from tollway import hash_offer
from tollway.errors import TollwayError

from . import vectors

OFFERS = vectors.load_vector("offers.json")


@pytest.mark.parametrize(
    "vector", OFFERS["vectors"], ids=[vector["name"] for vector in OFFERS["vectors"]]
)
def test_hash_offer_matches_shared_vectors(vector: dict[str, Any]) -> None:
    assert hash_offer(vector["offer"]) == vector["hash"]


def test_hash_offer_ignores_key_order_and_unknown_fields() -> None:
    offer = OFFERS["vectors"][0]["offer"]
    shuffled = dict(reversed(list(offer.items())))
    shuffled["unknown"] = "ignored"
    assert hash_offer(shuffled) == OFFERS["vectors"][0]["hash"]


def test_hash_offer_includes_optional_fields() -> None:
    minimal = OFFERS["vectors"][0]
    optional = OFFERS["vectors"][2]
    assert hash_offer(optional["offer"]) == optional["hash"]
    assert hash_offer(optional["offer"]) != minimal["hash"]


def test_hash_offer_rejects_a_missing_field() -> None:
    offer = dict(OFFERS["vectors"][0]["offer"])
    del offer["amount"]
    with pytest.raises(TollwayError) as error:
        hash_offer(offer)
    assert error.value.code == "offer-rejected"
