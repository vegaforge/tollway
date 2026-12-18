from __future__ import annotations

from typing import Any

import pytest

from tollway import hash_offer
from tollway.errors import TollwayError

from . import vectors

OFFERS = vectors.load_vector("offers.json")["vectors"]
BASE = OFFERS[0]


@pytest.mark.parametrize("vector", OFFERS, ids=[vector["name"] for vector in OFFERS])
def test_hash_offer_matches_shared_vectors(vector: dict[str, Any]) -> None:
    assert hash_offer(vector["input"]) == vector["expected"]["offerHash"]


def test_model_order_changes_the_hash() -> None:
    reordered = OFFERS[1]
    assert hash_offer(reordered["input"]) == reordered["expected"]["offerHash"]
    assert reordered["expected"]["differentFrom"] == BASE["expected"]["offerHash"]
    assert hash_offer(reordered["input"]) != hash_offer(BASE["input"])


def test_hash_offer_ignores_key_order_and_unknown_fields() -> None:
    shuffled = dict(reversed(list(BASE["input"].items())))
    shuffled["unknown"] = "ignored"
    assert hash_offer(shuffled) == BASE["expected"]["offerHash"]


def test_hash_offer_includes_optional_fields() -> None:
    without = {k: v for k, v in BASE["input"].items() if k != "facilitatorUrl"}
    assert hash_offer(without) != BASE["expected"]["offerHash"]


def test_hash_offer_rejects_a_missing_field() -> None:
    offer = dict(BASE["input"])
    del offer["amount"]
    with pytest.raises(TollwayError) as error:
        hash_offer(offer)
    assert error.value.code == "offer-rejected"
