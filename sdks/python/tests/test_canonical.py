from __future__ import annotations

import json
import random
import struct
from typing import Any

import pytest

from tollway import canonical_bytes, canonical_json
from tollway.errors import TollwayError

from . import vectors

CANONICAL = vectors.load_vector("canonical-and-ed25519.json")
NUMBERS = vectors.load_vector("numbers.json")


@pytest.mark.parametrize(
    "vector",
    CANONICAL["vectors"],
    ids=[vector["name"] for vector in CANONICAL["vectors"]],
)
def test_canonical_json_matches_shared_vectors(vector: dict[str, Any]) -> None:
    assert canonical_json(vector["input"]) == vector["canonicalJson"]
    assert canonical_bytes(vector["input"]).hex() == vector["canonicalHex"]


@pytest.mark.parametrize(
    "vector",
    CANONICAL["es256Vectors"],
    ids=[vector["name"] for vector in CANONICAL["es256Vectors"]],
)
def test_es256_vector_canonical_bytes_match(vector: dict[str, Any]) -> None:
    assert canonical_bytes(vector["input"]).hex() == vector["canonicalHex"]


@pytest.mark.parametrize(
    "vector", NUMBERS["vectors"], ids=[vector["bits"] for vector in NUMBERS["vectors"]]
)
def test_number_serialization_matches_ecmascript(vector: dict[str, Any]) -> None:
    value = struct.unpack(">d", bytes.fromhex(vector["bits"]))[0]
    assert canonical_json(value) == vector["serialization"]


def _random_value(rng: random.Random, depth: int = 0) -> Any:  # noqa: ANN401
    kinds = ["null", "bool", "int", "float", "string", "list", "dict"]
    if depth >= 3:
        kinds = kinds[:5]
    kind = rng.choice(kinds)
    if kind == "null":
        return None
    if kind == "bool":
        return rng.choice([True, False])
    if kind == "int":
        return rng.randint(-(2**53), 2**53)
    if kind == "float":
        return rng.uniform(-1e20, 1e20) / 10 ** rng.randint(0, 20)
    if kind == "string":
        return "".join(
            rng.choice(["a", "\\", "\n", "€", "😀", "\r", '"']) for _ in range(5)
        )
    if kind == "list":
        return [_random_value(rng, depth + 1) for _ in range(rng.randint(0, 3))]
    return {
        rng.choice(["a", "b", "😀", "\r", "€"]): _random_value(rng, depth + 1)
        for _ in range(rng.randint(0, 3))
    }


def test_canonicalization_is_idempotent() -> None:
    rng = random.Random(0)
    for _ in range(200):
        value = _random_value(rng)
        text = canonical_json(value)
        assert canonical_json(json.loads(text)) == text


@pytest.mark.parametrize("value", [float("nan"), float("inf"), float("-inf")])
def test_non_finite_numbers_are_rejected(value: float) -> None:
    with pytest.raises(TollwayError) as error:
        canonical_json(value)
    assert error.value.code == "canonicalization-failed"


def test_non_string_keys_are_rejected() -> None:
    with pytest.raises(TollwayError) as error:
        canonical_json({1: "x"})
    assert error.value.code == "canonicalization-failed"


def test_unsupported_values_are_rejected() -> None:
    with pytest.raises(TollwayError) as error:
        canonical_json({1, 2})
    assert error.value.code == "canonicalization-failed"


def test_lone_surrogates_are_rejected() -> None:
    with pytest.raises(TollwayError) as error:
        canonical_json({"x": "\ud800"})
    assert error.value.code == "canonicalization-failed"


def test_surrogate_pairs_are_combined() -> None:
    assert canonical_json({"x": "\ud83d\ude00"}) == '{"x":"😀"}'
    assert canonical_json({"\ud83d\ude00": 1}) == '{"😀":1}'


def test_duplicate_keys_are_rejected_when_parsing() -> None:
    with pytest.raises(ValueError, match="duplicate JSON key"):
        vectors.parse_json('{"a":1,"a":2}')
