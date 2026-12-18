"""Conformance vector tests for tollway.policy against spec/vectors/policy.json."""

from __future__ import annotations

from datetime import datetime
from typing import Any

import pytest

from tollway.policy import (
    MemoryQuarantine,
    PaymentIntent,
    PolicyEngine,
    PolicyValidationError,
    create_policy_engine,
)

from . import vectors

POLICY_VECTORS: list[dict[str, Any]] = vectors.load_vector("policy.json")["vectors"]


def _ms(iso: str) -> int:
    return int(
        round(datetime.fromisoformat(iso.replace("Z", "+00:00")).timestamp() * 1000)
    )


def _intent(raw: dict[str, Any]) -> PaymentIntent:
    return PaymentIntent(
        payee=raw["payee"],
        resource=raw["resource"],
        amount=raw["amount"],
        asset=raw["asset"],
        model=raw["model"],
    )


@pytest.mark.parametrize(
    "vector", POLICY_VECTORS, ids=[v["name"] for v in POLICY_VECTORS]
)
def test_policy_conformance_vector(vector: dict[str, Any]) -> None:
    if "error" in vector:
        with pytest.raises(PolicyValidationError) as exc_info:
            create_policy_engine(vector["policy"])
        assert exc_info.value.code == "invalid-policy"
        return

    now_iso = vector["now"]
    clock_ms = [_ms(vector["history"][0]["at"]) if vector["history"] else _ms(now_iso)]
    clock_iso = [vector["history"][0]["at"] if vector["history"] else now_iso]

    engine = PolicyEngine(vector["policy"], clock=lambda: clock_ms[0])
    quarantine = MemoryQuarantine(now=lambda: clock_iso[0])

    for event in vector["history"]:
        clock_ms[0] = _ms(event["at"])
        clock_iso[0] = event["at"]
        kind = event["kind"]
        if kind == "payment":
            engine.record(_intent(event["intent"]))
        elif kind == "attempt":
            engine.record_attempt(_intent(event["intent"]))
        elif kind == "quarantine":
            inp = event["input"]
            quarantine.quarantine(inp["counterparty"], inp["reason"], inp["drift"])
        elif kind == "release":
            inp = event["input"]
            quarantine.release(inp["counterparty"], inp["releasedBy"])

    clock_ms[0] = _ms(now_iso)
    clock_iso[0] = now_iso

    req = vector["request"]
    intent = _intent(req["intent"])
    trace = engine.evaluate(intent)
    decision = engine.decide(intent)

    assert decision.to_dict() == vector["decision"], vector["why"]
    assert trace == vector["trace"], vector["why"]

    if "channelOpen" in vector:
        co = req["channelOpen"]
        co_res = engine.evaluate_channel_open(co["payee"], co["asset"], co["deposit"])
        expected_co = vector["channelOpen"]
        assert co_res.allowed == expected_co["allowed"]
        assert co_res.would_block == expected_co["wouldBlock"]
        assert co_res.rule == expected_co["rule"]
        assert co_res.detail == expected_co["detail"]

    if "quarantine" in vector:
        expected_q = vector["quarantine"]
        active = quarantine.lookup(intent.payee)
        assert (active.to_dict() if active else None) == expected_q["active"]
        hist = [e.to_dict() for e in quarantine.history(intent.payee)]
        assert hist == expected_q["history"]
