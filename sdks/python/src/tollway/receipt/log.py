"""Hash-chained receipt log and offline checkpoint verification.

Ports packages/core/src/receipt/receipt-log.ts so Python callers can build
entries, sign checkpoints, and independently verify receipt logs offline.
"""

from __future__ import annotations

import hashlib
import re
from collections.abc import Sequence
from dataclasses import dataclass
from typing import Any, Literal

from ..canonical import canonical_bytes
from ..encoding import base64url_to_bytes, bytes_to_base64url
from ..errors import TollwayError
from ..receipts import validate_signed_receipt
from .verify import (
    ReceiptSigner,
    ReceiptVerifier,
    SignatureInput,
    _check_signature,
    _parse_iso_ms,
    verify_receipt,
)

RECEIPT_LOG_GENESIS_HASH = "0" * 64
RECEIPT_LOG_CHECKPOINT_TYPE = "tollway-receipt-log-checkpoint"
_SHA256_HEX = re.compile(r"[0-9a-f]{64}")

ReceiptLogFailureKind = Literal[
    "malformed-entry",
    "gap-or-reorder",
    "broken-link",
    "modified-entry",
    "receipt-signature",
    "truncated",
    "checkpoint-mismatch",
    "invalid-checkpoint",
]


@dataclass(frozen=True)
class ReceiptLogCheckpointVerification:
    """Outcome of verifying a signed receipt-log checkpoint."""

    valid: bool
    checkpoint: dict[str, Any] | None = None
    reason: str | None = None


@dataclass(frozen=True)
class ReceiptLogVerification:
    """Outcome of verifying a hash-chained receipt log."""

    valid: bool
    size: int | None = None
    head_hash: str | None = None
    kind: ReceiptLogFailureKind | None = None
    seq: int | None = None
    reason: str | None = None


def compute_receipt_log_entry_hash(entry: dict[str, Any]) -> str:
    """Compute SHA-256 hex digest over ``{seq, prevHash, receipt, appendedAt}``."""
    unhashed = {
        "seq": entry["seq"],
        "prevHash": entry["prevHash"],
        "receipt": entry["receipt"],
        "appendedAt": entry["appendedAt"],
    }
    return hashlib.sha256(canonical_bytes(unhashed)).hexdigest()


def build_receipt_log_entry(
    *,
    seq: int,
    prev_hash: str,
    receipt: dict[str, Any],
    appended_at: str,
) -> dict[str, Any]:
    """Assemble one hash-chained receipt log entry."""
    body: dict[str, Any] = {
        "seq": seq,
        "prevHash": prev_hash,
        "receipt": receipt,
        "appendedAt": appended_at,
    }
    body["entryHash"] = compute_receipt_log_entry_hash(body)
    return body


def sign_receipt_log_checkpoint(
    checkpoint: dict[str, Any], signer: ReceiptSigner
) -> dict[str, Any]:
    """Sign a receipt-log checkpoint body with ``signer``."""
    reason = _validate_checkpoint_body(checkpoint)
    if reason is not None:
        raise TollwayError("invalid-receipt", reason)
    sig = signer.sign(canonical_bytes(checkpoint))
    return {
        "checkpoint": dict(checkpoint),
        "signature": {
            "keyId": signer.key_id,
            "algorithm": signer.algorithm,
            "value": bytes_to_base64url(sig),
        },
    }


def _validate_checkpoint_body(body: Any) -> str | None:
    if not isinstance(body, dict):
        return "checkpoint must be an object"
    required = {"type", "version", "logId", "size", "headHash", "issuedAt"}
    if set(body) != required:
        return "checkpoint must contain type, version, logId, size, headHash, issuedAt"
    if body["type"] != RECEIPT_LOG_CHECKPOINT_TYPE:
        return f"checkpoint.type must be {RECEIPT_LOG_CHECKPOINT_TYPE!r}"
    if body["version"] != 1 or isinstance(body["version"], bool):
        return "checkpoint.version must be 1"
    if not isinstance(body["logId"], str) or not body["logId"]:
        return "checkpoint.logId must be a non-empty string"
    size = body["size"]
    if isinstance(size, bool) or not isinstance(size, int) or size < 0:
        return "checkpoint.size must be a non-negative integer"
    if not isinstance(body["headHash"], str) or not _SHA256_HEX.fullmatch(
        body["headHash"]
    ):
        return "checkpoint.headHash must be a 64-char lowercase hex SHA-256 digest"
    if not isinstance(body["issuedAt"], str) or _parse_iso_ms(body["issuedAt"]) is None:
        return "checkpoint.issuedAt must be an ISO 8601 timestamp"
    return None


def verify_receipt_log_checkpoint(
    candidate: Any,
    verifier: ReceiptVerifier,
    *,
    log_id: str | None = None,
) -> ReceiptLogCheckpointVerification:
    """Verify a signed checkpoint's structure, log id, and signature."""
    if not isinstance(candidate, dict) or set(candidate) != {"checkpoint", "signature"}:
        return ReceiptLogCheckpointVerification(
            valid=False, reason="checkpoint envelope must have checkpoint and signature"
        )
    body = candidate["checkpoint"]
    reason = _validate_checkpoint_body(body)
    if reason is not None:
        return ReceiptLogCheckpointVerification(valid=False, reason=reason)
    if log_id is not None and body["logId"] != log_id:
        return ReceiptLogCheckpointVerification(
            valid=False,
            reason=f'checkpoint is for log "{body["logId"]}", expected "{log_id}"',
        )
    sig = candidate["signature"]
    if not isinstance(sig, dict) or set(sig) != {"keyId", "algorithm", "value"}:
        return ReceiptLogCheckpointVerification(
            valid=False, reason="signature must be {keyId, algorithm, value}"
        )
    if not all(isinstance(sig[k], str) and sig[k] for k in sig):
        return ReceiptLogCheckpointVerification(
            valid=False, reason="signature fields must be non-empty strings"
        )
    try:
        sig_bytes = base64url_to_bytes(sig["value"])
    except TollwayError:
        return ReceiptLogCheckpointVerification(
            valid=False, reason="signature.value is not base64url"
        )
    check = _check_signature(
        verifier,
        SignatureInput(
            message=canonical_bytes(body),
            signature=sig_bytes,
            key_id=sig["keyId"],
            algorithm=sig["algorithm"],
        ),
    )
    if not check.valid:
        return ReceiptLogCheckpointVerification(valid=False, reason=check.reason)
    return ReceiptLogCheckpointVerification(valid=True, checkpoint=dict(candidate))


def _validate_entry(entry: Any) -> str | None:
    if not isinstance(entry, dict):
        return "log entry must be an object"
    required = {"seq", "prevHash", "receipt", "appendedAt", "entryHash"}
    if set(entry) != required:
        return "log entry must contain seq, prevHash, receipt, appendedAt, entryHash"
    seq = entry["seq"]
    if isinstance(seq, bool) or not isinstance(seq, int) or seq < 0:
        return "seq must be a non-negative integer"
    for field in ("prevHash", "entryHash"):
        if not isinstance(entry[field], str) or not _SHA256_HEX.fullmatch(entry[field]):
            return f"{field} must be a 64-char lowercase hex SHA-256 digest"
    if (
        not isinstance(entry["appendedAt"], str)
        or _parse_iso_ms(entry["appendedAt"]) is None
    ):
        return "appendedAt must be an ISO 8601 timestamp"
    try:
        validate_signed_receipt(entry["receipt"], "log entry receipt")
    except TollwayError as exc:
        return exc.message
    return None


def verify_receipt_log(
    entries: Sequence[Any],
    *,
    verifier: ReceiptVerifier | None = None,
    checkpoint: Any = None,
    checkpoint_verifier: ReceiptVerifier | None = None,
    log_id: str | None = None,
) -> ReceiptLogVerification:
    """Verify a hash-chained receipt log from seq 0, optionally against a checkpoint."""
    anchor: dict[str, Any] | None = None
    if checkpoint is not None:
        cp_verifier = checkpoint_verifier or verifier
        if cp_verifier is None:
            return ReceiptLogVerification(
                valid=False,
                kind="invalid-checkpoint",
                seq=None,
                reason="a checkpoint was given without a verifier for its signature",
            )
        cp_check = verify_receipt_log_checkpoint(checkpoint, cp_verifier, log_id=log_id)
        if not cp_check.valid or cp_check.checkpoint is None:
            return ReceiptLogVerification(
                valid=False,
                kind="invalid-checkpoint",
                seq=None,
                reason=cp_check.reason or "invalid checkpoint",
            )
        anchor = cp_check.checkpoint["checkpoint"]

    hashes: list[str] = []
    prev_hash = RECEIPT_LOG_GENESIS_HASH
    for position, raw_entry in enumerate(entries):
        malformed = _validate_entry(raw_entry)
        if malformed is not None:
            return ReceiptLogVerification(
                valid=False, kind="malformed-entry", seq=position, reason=malformed
            )
        entry: dict[str, Any] = raw_entry
        if entry["seq"] != position:
            return ReceiptLogVerification(
                valid=False,
                kind="gap-or-reorder",
                seq=position,
                reason=f"entry at position {position} has seq {entry['seq']}",
            )
        if entry["prevHash"] != prev_hash:
            return ReceiptLogVerification(
                valid=False,
                kind="broken-link",
                seq=position,
                reason=f"prevHash does not match the entryHash of seq {position - 1}",
            )
        if compute_receipt_log_entry_hash(entry) != entry["entryHash"]:
            return ReceiptLogVerification(
                valid=False,
                kind="modified-entry",
                seq=position,
                reason="entryHash does not match the entry's contents",
            )
        if verifier is not None:
            receipt_check = verify_receipt(
                entry["receipt"], verifier, now=entry["appendedAt"]
            )
            if not receipt_check.valid:
                return ReceiptLogVerification(
                    valid=False,
                    kind="receipt-signature",
                    seq=position,
                    reason=receipt_check.reason or "receipt signature invalid",
                )
        hashes.append(entry["entryHash"])
        prev_hash = entry["entryHash"]

    if anchor is not None:
        anchor_size = int(anchor["size"])
        if len(entries) < anchor_size:
            return ReceiptLogVerification(
                valid=False,
                kind="truncated",
                seq=len(entries),
                reason=f"log has {len(entries)} entries; "
                f"the checkpoint covers {anchor_size}",
            )
        anchored_hash = (
            RECEIPT_LOG_GENESIS_HASH if anchor_size == 0 else hashes[anchor_size - 1]
        )
        if anchored_hash != anchor["headHash"]:
            return ReceiptLogVerification(
                valid=False,
                kind="checkpoint-mismatch",
                seq=None if anchor_size == 0 else anchor_size - 1,
                reason="the log does not match the checkpoint's headHash",
            )

    return ReceiptLogVerification(valid=True, size=len(entries), head_hash=prev_hash)
