"""Differential Hypothesis tests comparing Python against TypeScript (#428).

Drives ``scripts/spec/ts-oracle.mjs`` over JSON lines in a single Node child
process and asserts exact agreement between Python and ``@vegaforge/tollway-core``
on four operations:
1. ``canonical_json``
2. ``hash_offer``
3. ``verify_receipt`` (valid and invalid receipts)
4. ``PolicyEngine.decide`` (valid and invalid policies + spend histories)

Any disagreement prints a ready-to-add JSON conformance vector snippet so the
shrunk counterexample can be locked into ``spec/vectors/`` immediately.
"""

from __future__ import annotations

import json
import shutil
import subprocess
from collections.abc import Iterator
from datetime import datetime
from typing import Any

import pytest
from hypothesis import given
from hypothesis import strategies as st

from tollway.canonical import canonical_json
from tollway.errors import TollwayError
from tollway.headers import hash_offer
from tollway.policy import (
    PaymentIntent,
    PolicyEngine,
    PolicyValidationError,
    create_policy_engine,
)
from tollway.receipt import (
    Ed25519Signer,
    Ed25519Verifier,
    sign_receipt,
    verify_receipt,
)

from . import strategies as strat
from . import vectors

REPO_ROOT = vectors.repo_root()
ORACLE_SCRIPT = REPO_ROOT / "scripts" / "spec" / "ts-oracle.mjs"
CORE_DIST = REPO_ROOT / "packages" / "core" / "dist" / "index.js"

# Fixed RFC 8032 test seed for deterministic differential receipt tests.
_FIXED_SEED = "TM0Imyj_ltqdtsNG7BFOD1uKMZ81q6Yk2oz27U-4pvs"
_SIGNER = Ed25519Signer.from_seed(_FIXED_SEED, key_id="diff-ed25519-key")
_VERIFIER = Ed25519Verifier.for_signer(_SIGNER)
_KEYS_MAP = {_SIGNER.key_id: _SIGNER.public_jwk()["x"]}


class _TsOracle:
    """Persistent JSON-lines client wrapping ``scripts/spec/ts-oracle.mjs``."""

    def __init__(self) -> None:
        if not CORE_DIST.is_file():
            pnpm = shutil.which("pnpm")
            if pnpm is None:
                raise RuntimeError(
                    f"{CORE_DIST} is missing and pnpm is not on PATH; "
                    "run `pnpm --filter @vegaforge/tollway-core build`"
                )
            build_args = ["--filter", "@vegaforge/tollway-core", "build"]
            try:
                subprocess.run(
                    [pnpm, *build_args],
                    cwd=REPO_ROOT,
                    check=True,
                    capture_output=True,
                    text=True,
                )
            except OSError:
                subprocess.run(
                    ["sh", pnpm, *build_args],
                    cwd=REPO_ROOT,
                    check=True,
                    capture_output=True,
                    text=True,
                )
        node = shutil.which("node")
        if node is None:
            raise RuntimeError("node is required to run differential tests")
        self._proc = subprocess.Popen(
            [node, str(ORACLE_SCRIPT)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            cwd=REPO_ROOT,
        )

    def call(self, payload: dict[str, Any]) -> dict[str, Any]:
        assert self._proc.stdin is not None
        assert self._proc.stdout is not None
        self._proc.stdin.write(json.dumps(payload, separators=(",", ":")) + "\n")
        self._proc.stdin.flush()
        line = self._proc.stdout.readline()
        if not line:
            stderr = self._proc.stderr.read() if self._proc.stderr else ""
            raise RuntimeError(f"ts-oracle exited unexpectedly: {stderr}")
        result: dict[str, Any] = json.loads(line)
        return result

    def close(self) -> None:
        if self._proc.stdin:
            self._proc.stdin.close()
        self._proc.wait(timeout=10)


@pytest.fixture(scope="module")
def ts_oracle() -> Iterator[_TsOracle]:
    oracle = _TsOracle()
    try:
        yield oracle
    finally:
        oracle.close()


def _format_vector_snippet(
    op: str, inp: dict[str, Any], py_out: Any, ts_out: Any
) -> str:
    vector = {
        "name": f"diff-{op}-regression",
        "why": f"Shrunk Hypothesis counterexample for Python vs TS on {op}.",
        "input": inp,
        "python": py_out,
        "typescript": ts_out,
    }
    return "Ready-to-add conformance vector:\n" + json.dumps(
        vector, indent=2, sort_keys=True
    )


def _ms(iso: str) -> int:
    return int(
        round(datetime.fromisoformat(iso.replace("Z", "+00:00")).timestamp() * 1000)
    )


@given(value=strat.canonical_json_values())
def test_differential_canonicalize(ts_oracle: _TsOracle, value: Any) -> None:
    ts = ts_oracle.call({"op": "canonicalize", "value": value})
    try:
        py_text = canonical_json(value)
        py = {"ok": True, "result": py_text}
    except TollwayError as exc:
        py = {"ok": False, "code": exc.code, "error": exc.message}

    assert py["ok"] == ts["ok"], _format_vector_snippet(
        "canonicalize", {"value": value}, py, ts
    )
    if py["ok"]:
        assert py["result"] == ts["result"], _format_vector_snippet(
            "canonicalize", {"value": value}, py, ts
        )


@given(offer=strat.valid_offers())
def test_differential_hash_offer(ts_oracle: _TsOracle, offer: dict[str, Any]) -> None:
    ts = ts_oracle.call({"op": "hash_offer", "offer": offer})
    py_hash = hash_offer(offer)
    assert ts["ok"] is True
    assert py_hash == ts["result"], _format_vector_snippet(
        "hash_offer", {"offer": offer}, py_hash, ts["result"]
    )


@given(
    body=strat.valid_receipt_bodies(),
    tamper_amount=st.booleans(),
    clock_offset_sec=st.integers(min_value=-3600, max_value=100_000),
)
def test_differential_verify_valid_and_tampered_receipts(
    ts_oracle: _TsOracle,
    body: dict[str, Any],
    tamper_amount: bool,
    clock_offset_sec: int,
) -> None:
    signed = sign_receipt(body, _SIGNER)
    if tamper_amount:
        signed = {
            "receipt": {**signed["receipt"], "amount": str(int(body["amount"]) + 1)},
            "signature": signed["signature"],
        }
    issued_ms = _ms(body["issuedAt"])
    now_ms = issued_ms + clock_offset_sec * 1000
    now_iso = datetime.fromtimestamp(
        now_ms / 1000,
        tz=datetime.fromisoformat(body["issuedAt"].replace("Z", "+00:00")).tzinfo,
    ).strftime("%Y-%m-%dT%H:%M:%S.000Z")

    py_res = verify_receipt(signed, _VERIFIER, now=now_iso)
    ts_res = ts_oracle.call(
        {
            "op": "verify",
            "signed": signed,
            "keys": _KEYS_MAP,
            "keyKind": "ed25519",
            "now": now_iso,
        }
    )
    assert ts_res["ok"] is True
    ts_valid = ts_res["result"]["valid"]
    assert py_res.valid is ts_valid, _format_vector_snippet(
        "verify",
        {"signed": signed, "keys": _KEYS_MAP, "now": now_iso},
        {"valid": py_res.valid, "reason": py_res.reason},
        ts_res["result"],
    )


@given(bad_body=strat.invalid_receipt_bodies())
def test_differential_verify_invalid_receipts(
    ts_oracle: _TsOracle, bad_body: dict[str, Any]
) -> None:
    candidate = {
        "receipt": bad_body,
        "signature": {
            "keyId": _SIGNER.key_id,
            "algorithm": "Ed25519",
            "value": "A" * 86,
        },
    }
    now_iso = "2026-06-01T00:00:00.000Z"
    py_res = verify_receipt(candidate, _VERIFIER, now=now_iso)
    ts_res = ts_oracle.call(
        {
            "op": "verify",
            "signed": candidate,
            "keys": _KEYS_MAP,
            "keyKind": "ed25519",
            "now": now_iso,
        }
    )
    assert ts_res["ok"] is True
    assert py_res.valid is False
    assert ts_res["result"]["valid"] is False, _format_vector_snippet(
        "verify-invalid",
        {"signed": candidate, "keys": _KEYS_MAP, "now": now_iso},
        {"valid": py_res.valid, "reason": py_res.reason},
        ts_res["result"],
    )


@given(
    policy=strat.valid_policies(),
    hist_and_now=strat.valid_spend_histories(),
    intent_dict=strat.valid_payment_intents(),
)
def test_differential_policy_decide(
    ts_oracle: _TsOracle,
    policy: dict[str, Any],
    hist_and_now: tuple[list[dict[str, Any]], str],
    intent_dict: dict[str, Any],
) -> None:
    history, now_iso = hist_and_now
    clock_ms = [_ms(history[0]["at"]) if history else _ms(now_iso)]
    engine = PolicyEngine(policy, clock=lambda: clock_ms[0])
    for ev in history:
        clock_ms[0] = _ms(ev["at"])
        ev_intent = PaymentIntent(**ev["intent"])
        if ev["kind"] == "payment":
            engine.record(ev_intent)
        elif ev["kind"] == "attempt":
            engine.record_attempt(ev_intent)
    clock_ms[0] = _ms(now_iso)
    py_dec = engine.decide(PaymentIntent(**intent_dict)).to_dict()

    ts_res = ts_oracle.call(
        {
            "op": "policy_decide",
            "policy": policy,
            "history": history,
            "now": now_iso,
            "intent": intent_dict,
        }
    )
    assert ts_res["ok"] is True, _format_vector_snippet(
        "policy_decide",
        {"policy": policy, "history": history, "now": now_iso, "intent": intent_dict},
        py_dec,
        ts_res,
    )
    ts_dec = ts_res["result"]
    assert py_dec == ts_dec, _format_vector_snippet(
        "policy_decide",
        {"policy": policy, "history": history, "now": now_iso, "intent": intent_dict},
        py_dec,
        ts_dec,
    )


@given(bad_policy=strat.invalid_policies(), intent_dict=strat.valid_payment_intents())
def test_differential_policy_rejects_invalid_policies(
    ts_oracle: _TsOracle,
    bad_policy: dict[str, Any],
    intent_dict: dict[str, Any],
) -> None:
    now_iso = "2026-06-01T00:00:00.000Z"
    py_rejected = False
    try:
        create_policy_engine(bad_policy)
    except PolicyValidationError:
        py_rejected = True

    ts_res = ts_oracle.call(
        {
            "op": "policy_decide",
            "policy": bad_policy,
            "history": [],
            "now": now_iso,
            "intent": intent_dict,
        }
    )
    assert py_rejected is True
    assert ts_res["ok"] is False and ts_res["code"] == "invalid-policy", (
        _format_vector_snippet(
            "policy_invalid",
            {"policy": bad_policy, "now": now_iso, "intent": intent_dict},
            {"rejected": py_rejected},
            ts_res,
        )
    )


def test_vector_snippet_formatter_outputs_valid_json() -> None:
    snippet = _format_vector_snippet(
        "hash_offer",
        {"offer": {"resource": "/api/q"}},
        "py-hash",
        "ts-hash",
    )
    prefix = "Ready-to-add conformance vector:\n"
    assert snippet.startswith(prefix)
    parsed = json.loads(snippet[len(prefix) :])
    assert parsed["name"] == "diff-hash_offer-regression"
    assert parsed["python"] == "py-hash"
    assert parsed["typescript"] == "ts-hash"
