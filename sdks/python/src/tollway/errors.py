"""Typed errors shared by every module of the Python SDK.

The codes match packages/core/src/errors.ts exactly. Branch on `code`, never
on the message. See docs/receipt-format.md and docs/gate-errors.md.
"""

from __future__ import annotations

from typing import Literal

TollwayErrorCode = Literal[
    "not-implemented",
    "no-viable-model",
    "invalid-receipt",
    "invalid-signing-key",
    "signer-failed",
    "body-too-large",
    "invalid-amount",
    "invalid-quote",
    "invalid-discovery",
    "invalid-policy",
    "canonicalization-failed",
    "invalid-signature-encoding",
    "invalid-key-set",
    "key-set-unavailable",
    "budget-exceeded",
    "payment-failed",
    "outcome-unknown",
    "facilitator-unsupported",
    "facilitator-unavailable",
    "facilitator-invalid-response",
    "policy-blocked",
    "offer-rejected",
    "receipt-verification-failed",
    "receipt-offer-mismatch",
    "offer-network-mismatch",
    "channel-not-found",
    "channel-not-open",
    "channel-already-closed",
    "commitment-conflict",
    "policy-reservation",
    "channel-pool-exhausted",
    "invalid-store-config",
    "corrupt-channel-record",
    "commitment-exceeds-deposit",
    "settlement-mismatch",
    "recovery-not-effective",
    "counterparty-quarantined",
    "channel-open-failed",
    "invalid-metrics-query",
    "invalid-metric",
    "metrics-query-too-large",
    "invalid-receipt-query",
    "invalid-cursor",
    "corrupt-receipt",
    "receipt-conflict",
    "approval-timeout",
    "approval-denied",
    "receipt-log-conflict",
    "corrupt-receipt-log",
]


class TollwayError(Exception):
    """An error Tollway raises on purpose, with a stable code."""

    def __init__(
        self, code: TollwayErrorCode, message: str, cause: BaseException | None = None
    ) -> None:
        self.code = code
        self.message = message
        self.cause = cause
        super().__init__(message)
