"""Conformance and unit tests for receipt signing, verification, and receipt logs."""

from __future__ import annotations

from typing import Any

import pytest

from tollway.receipt import (
    RECEIPT_LOG_CHECKPOINT_TYPE,
    RECEIPT_LOG_GENESIS_HASH,
    EcdsaP256Signer,
    EcdsaP256Verifier,
    Ed25519Signer,
    Ed25519Verifier,
    KeySetVerifier,
    build_receipt,
    build_receipt_log_entry,
    sign_receipt,
    sign_receipt_log_checkpoint,
    verify_receipt,
    verify_receipt_log,
)

from . import vectors

RECEIPT_VECTORS: list[dict[str, Any]] = vectors.load_vector("receipts.json")["vectors"]


def _build_verifier(keys: dict[str, Any]) -> Any:
    if keys.get("kty") == "EC":
        return EcdsaP256Verifier(
            {str(keys["kid"]): {"x": str(keys["x"]), "y": str(keys["y"])}}
        )
    return Ed25519Verifier(keys)


@pytest.mark.parametrize(
    "vector", RECEIPT_VECTORS, ids=[v["name"] for v in RECEIPT_VECTORS]
)
def test_receipt_conformance_vectors(vector: dict[str, Any]) -> None:
    inp = vector["input"]
    expected = vector["expected"]
    verifier = _build_verifier(inp["keys"])
    signed = inp.get("signed") or {
        "receipt": inp["body"],
        "signature": inp["signature"],
    }
    now = inp.get("now")
    result = verify_receipt(signed, verifier, now=now)
    assert result.valid is expected["valid"], vector["why"]
    if expected["valid"]:
        assert result.receipt is not None
        assert result.receipt["receipt"] == expected["receipt"]


def test_ed25519_and_es256_round_trip_and_keyset_statuses() -> None:
    ed_signer = Ed25519Signer.generate(key_id="ed-1")
    ec_signer = EcdsaP256Signer.generate(key_id="ec-1")

    body = build_receipt(
        id="rcpt-001",
        payer="GPAYER",
        payee="GPAYEE",
        amount="10000",
        asset="CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA",
        resource="https://api.example.test/data",
        model="x402",
        settlement={"kind": "transaction", "txHash": "a" * 64},
        network="testnet",
        issued_at="2026-12-18T10:00:00.000Z",
        offer_hash="ozoBBvqbNXOJr_SLQJIJEjeBSNNBOyXN_rWlDtKm3rI",
        method="GET",
        expires_at="2026-12-18T12:00:00.000Z",
    )

    signed_ed = sign_receipt(body, ed_signer)
    signed_ec = sign_receipt(body, ec_signer)

    assert verify_receipt(
        signed_ed, Ed25519Verifier.for_signer(ed_signer), now="2026-12-18T11:00:00.000Z"
    ).valid
    assert not verify_receipt(
        signed_ed, Ed25519Verifier.for_signer(ed_signer), now="2026-12-18T12:00:00.000Z"
    ).valid
    assert verify_receipt(
        signed_ec,
        EcdsaP256Verifier.for_signer(ec_signer),
        now="2026-12-18T11:00:00.000Z",
    ).valid

    # KeySetVerifier with active, retired, and revoked keys
    keyset = KeySetVerifier(
        {
            "keys": [
                {**ed_signer.public_jwk(), "status": {"state": "active"}},
                {
                    **ec_signer.public_jwk(),
                    "status": {
                        "state": "retired",
                        "retiredAt": "2026-12-18T09:00:00.000Z",
                    },
                },
            ]
        }
    )
    assert verify_receipt(signed_ed, keyset, now="2026-12-18T11:00:00.000Z").valid
    retired_res = verify_receipt(signed_ec, keyset, now="2026-12-18T11:00:00.000Z")
    assert not retired_res.valid
    assert retired_res.reason is not None and "retired" in retired_res.reason

    revoked_ks = KeySetVerifier(
        {"keys": [{**ed_signer.public_jwk(), "status": {"state": "revoked"}}]}
    )
    revoked_res = verify_receipt(signed_ed, revoked_ks, now="2026-12-18T11:00:00.000Z")
    assert not revoked_res.valid
    assert revoked_res.reason is not None and "revoked" in revoked_res.reason


def test_receipt_log_verification_valid_tamper_and_truncation() -> None:
    signer = Ed25519Signer.generate(key_id="log-key")
    verifier = Ed25519Verifier.for_signer(signer)

    r0 = sign_receipt(
        build_receipt(
            id="r0",
            payer="GPAYER",
            payee="GPAYEE",
            amount="100",
            asset="USDC",
            resource="/a",
            model="x402",
            settlement={"kind": "transaction", "txHash": "a" * 64},
            network="testnet",
            issued_at="2026-12-18T10:00:00.000Z",
        ),
        signer,
    )
    r1 = sign_receipt(
        build_receipt(
            id="r1",
            payer="GPAYER",
            payee="GPAYEE",
            amount="200",
            asset="USDC",
            resource="/b",
            model="x402",
            settlement={"kind": "transaction", "txHash": "b" * 64},
            network="testnet",
            issued_at="2026-12-18T10:01:00.000Z",
        ),
        signer,
    )

    e0 = build_receipt_log_entry(
        seq=0,
        prev_hash=RECEIPT_LOG_GENESIS_HASH,
        receipt=r0,
        appended_at="2026-12-18T10:00:01.000Z",
    )
    e1 = build_receipt_log_entry(
        seq=1,
        prev_hash=e0["entryHash"],
        receipt=r1,
        appended_at="2026-12-18T10:01:01.000Z",
    )
    cp = sign_receipt_log_checkpoint(
        {
            "type": RECEIPT_LOG_CHECKPOINT_TYPE,
            "version": 1,
            "logId": "service-log",
            "size": 2,
            "headHash": e1["entryHash"],
            "issuedAt": "2026-12-18T10:02:00.000Z",
        },
        signer,
    )

    ok = verify_receipt_log(
        [e0, e1], verifier=verifier, checkpoint=cp, log_id="service-log"
    )
    assert ok.valid
    assert ok.size == 2
    assert ok.head_hash == e1["entryHash"]

    # Truncation detected by checkpoint
    trunc = verify_receipt_log(
        [e0], verifier=verifier, checkpoint=cp, log_id="service-log"
    )
    assert not trunc.valid
    assert trunc.kind == "truncated"

    # Tampered entry detected
    tampered = {**e1, "appendedAt": "2026-12-18T10:09:00.000Z"}
    mod = verify_receipt_log([e0, tampered], verifier=verifier)
    assert not mod.valid
    assert mod.kind == "modified-entry"
    assert mod.seq == 1
