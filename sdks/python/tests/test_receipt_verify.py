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


def test_keyset_verifier_rejects_invalid_documents() -> None:
    from tollway.encoding import bytes_to_base64url
    from tollway.errors import TollwayError

    ed_jwk = Ed25519Signer.generate(key_id="ed-valid").public_jwk()
    ec_jwk = EcdsaP256Signer.generate(key_id="ec-valid").public_jwk()

    invalid_documents: list[tuple[str, Any]] = [
        ("unknown-state-typo", {"keys": [{**ed_jwk, "status": {"state": "revokd"}}]}),
        (
            "unknown-state-suspended",
            {"keys": [{**ed_jwk, "status": {"state": "suspended"}}]},
        ),
        ("non-dict-status-string", {"keys": [{**ed_jwk, "status": "active"}]}),
        ("non-dict-status-none", {"keys": [{**ed_jwk, "status": None}]}),
        ("non-dict-status-list", {"keys": [{**ed_jwk, "status": ["active"]}]}),
        (
            "status-extra-member",
            {"keys": [{**ed_jwk, "status": {"state": "active", "note": "x"}}]},
        ),
        (
            "retired-missing-timestamp",
            {"keys": [{**ed_jwk, "status": {"state": "retired"}}]},
        ),
        (
            "retired-bad-timestamp",
            {
                "keys": [
                    {**ed_jwk, "status": {"state": "retired", "retiredAt": "not-iso"}}
                ]
            },
        ),
        ("wrong-crv-okp", {"keys": [{**ed_jwk, "crv": "Ed448"}]}),
        ("wrong-crv-ec", {"keys": [{**ec_jwk, "crv": "P-384"}]}),
        ("alg-kty-mismatch-okp", {"keys": [{**ed_jwk, "alg": "ES256"}]}),
        ("alg-kty-mismatch-ec", {"keys": [{**ec_jwk, "alg": "EdDSA"}]}),
        ("wrong-kty", {"keys": [{**ed_jwk, "kty": "RSA"}]}),
        ("wrong-use", {"keys": [{**ed_jwk, "use": "enc"}]}),
        (
            "short-key-okp",
            {"keys": [{**ed_jwk, "x": bytes_to_base64url(b"\x01" * 16)}]},
        ),
        (
            "short-key-ec-x",
            {"keys": [{**ec_jwk, "x": bytes_to_base64url(b"\x01" * 31)}]},
        ),
        (
            "off-curve-ec-point",
            {
                "keys": [
                    {
                        **ec_jwk,
                        "x": bytes_to_base64url(b"\x01" * 32),
                        "y": bytes_to_base64url(b"\x01" * 32),
                    }
                ]
            },
        ),
        ("padded-key-x", {"keys": [{**ed_jwk, "x": ed_jwk["x"] + "="}]}),
        ("extra-member-on-entry", {"keys": [{**ed_jwk, "extra": True}]}),
        ("extra-member-on-document", {"keys": [ed_jwk], "unexpected": 1}),
        ("empty-kid", {"keys": [{**ed_jwk, "kid": ""}]}),
        ("duplicate-kid", {"keys": [ed_jwk, {**ed_jwk}]}),
        ("bad-doc-expires-at", {"keys": [ed_jwk], "expiresAt": "2026-12-18"}),
    ]

    for label, doc in invalid_documents:
        with pytest.raises(TollwayError, match=".+") as exc_info:
            KeySetVerifier(doc)
        assert exc_info.value.code == "invalid-key-set", label


def test_keyset_verifier_accepts_optional_metadata_and_resists_mutation() -> None:
    signer = Ed25519Signer.generate(key_id="ed-mut")
    entry: dict[str, Any] = {**signer.public_jwk()}
    doc: dict[str, Any] = {
        "keys": [entry],
        "issuedAt": "2026-12-18T00:00:00.000Z",
        "expiresAt": "2026-12-19T00:00:00.000Z",
    }
    verifier = KeySetVerifier(doc)
    entry["status"] = {"state": "revoked"}
    doc["keys"].clear()

    receipt = sign_receipt(
        build_receipt(
            id="r-mut",
            payer="GPAYER",
            payee="GPAYEE",
            amount="10",
            asset="USDC",
            resource="/mut",
            model="x402",
            settlement={"kind": "transaction", "txHash": "c" * 64},
            network="testnet",
            issued_at="2026-12-18T10:00:00.000Z",
        ),
        signer,
    )
    assert verify_receipt(receipt, verifier).valid


def test_ed25519_verifier_raises_on_malformed_configured_key() -> None:
    from tollway.encoding import bytes_to_base64url
    from tollway.errors import TollwayError

    signer = Ed25519Signer.generate(key_id="k1")
    malformed_configs: list[dict[str, Any]] = [
        {"k1": "not!!valid-base64url"},
        {"k1": bytes_to_base64url(signer.public_key) + "="},
        {"k1": bytes_to_base64url(b"\x00" * 16)},
        {"k1": b"\x00" * 31},
        {"k1": b"\x00" * 33},
        {"": signer.public_key},
    ]
    for config in malformed_configs:
        with pytest.raises(TollwayError) as exc_info:
            Ed25519Verifier(config)
        assert exc_info.value.code == "invalid-signing-key"
