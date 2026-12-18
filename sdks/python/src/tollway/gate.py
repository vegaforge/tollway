"""Framework-agnostic paywall gate for the Tollway Python SDK.

Ports the core gate contract from packages/server/src/gate.ts. This module
defines the data types (GateRequest, GateResult, PaywallConfig), the
create_paywall factory, and the two possible outcomes: PassThrough and
PaymentRequired.

No framework dependency. Adapters (FastAPI, Flask, etc.) wrap the
Paywall callable returned by create_paywall.
"""

from __future__ import annotations

import asyncio
import json
import uuid
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field
from datetime import UTC, datetime
from typing import Any

from .cache import InMemorySettlementCache, SettlementCache, SettlementEntry
from .errors import TollwayError
from .facilitator import FacilitatorClient, VerifyInput, VerifyResultValid
from .receipts import validate_signed_receipt

#: Signs a receipt body and returns the signed receipt:
#: ``{"receipt": body, "signature": {"keyId", "algorithm", "value"}}``.
ReceiptSigner = Callable[[dict[str, Any]], Awaitable[dict[str, Any]]]

# ---------------------------------------------------------------------------
# Request / result types
# ---------------------------------------------------------------------------


@dataclass
class GateRequest:
    """A minimal framework-agnostic HTTP request."""

    method: str
    url: str
    headers: dict[str, str]
    body: bytes = b""


@dataclass
class PassThrough:
    """The payment was verified and settled; the request may proceed."""

    receipt: dict[str, Any]


@dataclass
class PaymentRequired:
    """The request carries no valid payment; return 402."""

    status: int = 402
    headers: dict[str, str] = field(default_factory=dict)
    body: bytes = b""


GateResult = PassThrough | PaymentRequired


# ---------------------------------------------------------------------------
# Config
# ---------------------------------------------------------------------------


@dataclass
class PaywallConfig:
    """What the service charges for a resource.

    amount: integer string in the asset's smallest unit.
    asset: Soroban contract address (C...).
    pay_to: Stellar destination address.
    network: 'testnet' or 'mainnet'.
    facilitator: FacilitatorClient used to verify and settle.
    resource: Override for the resource URL in the receipt.
    cache: SettlementCache for idempotency. Defaults to an in-memory cache.
    receipt_signer: Signs each receipt body. Required: the gate never issues a
        receipt with a placeholder signature. The Python Ed25519 signer lands
        with the receipt verifier (#509); until then the caller supplies one.
    """

    amount: str
    asset: str
    pay_to: str
    network: str
    facilitator: FacilitatorClient
    resource: str | None = None
    cache: SettlementCache | None = None
    receipt_signer: ReceiptSigner | None = None


# ---------------------------------------------------------------------------
# Header constants
# ---------------------------------------------------------------------------

PAYMENT_SIGNATURE_HEADER = "payment-signature"
WWW_AUTHENTICATE = "www-authenticate"
TOLLWAY_RECEIPT_HEADER = "tollway-receipt"

# ---------------------------------------------------------------------------
# Gate logic
# ---------------------------------------------------------------------------


def _make_challenge_body(config: PaywallConfig, resource: str) -> dict[str, Any]:
    return {
        "x402Version": 2,
        "accepts": [
            {
                "scheme": "exact",
                "network": config.network,
                "amount": config.amount,
                "asset": config.asset,
                "payTo": config.pay_to,
                "maxTimeoutSeconds": 60,
            }
        ],
        "error": None,
        "resource": resource,
    }


def _make_402(config: PaywallConfig, resource: str) -> PaymentRequired:
    challenge = _make_challenge_body(config, resource)
    body_bytes = json.dumps(challenge).encode()
    www_auth = "Payment " + json.dumps(challenge)
    return PaymentRequired(
        status=402,
        headers={
            "content-type": "application/json",
            WWW_AUTHENTICATE: www_auth,
        },
        body=body_bytes,
    )


def _make_409(code: str, message: str) -> PaymentRequired:
    body = json.dumps({"error": {"code": code, "message": message}}).encode()
    return PaymentRequired(
        status=409, headers={"content-type": "application/json"}, body=body
    )


def _cache_key(nonce: str) -> str:
    return f"x402:{nonce}"


class Paywall:
    """A callable paywall gate for one resource.

    Call it with a GateRequest; it returns either a PassThrough (the payment
    is valid) or a PaymentRequired (402).
    """

    def __init__(self, config: PaywallConfig) -> None:
        self._config = config
        self._cache: SettlementCache = config.cache or InMemorySettlementCache()
        # One lock per verified nonce, so concurrent retries of one payment
        # settle once and the others are served from the cache.
        self._locks: dict[str, asyncio.Lock] = {}

    async def __call__(self, request: GateRequest) -> GateResult:
        config = self._config
        resource = config.resource or request.url

        # Normalise headers to lowercase for lookup.
        headers_lower = {k.lower(): v for k, v in request.headers.items()}
        raw_sig = headers_lower.get(PAYMENT_SIGNATURE_HEADER)

        if not raw_sig:
            return _make_402(config, resource)

        # Decode the PAYMENT-SIGNATURE header.
        try:
            import base64

            sig_json = base64.b64decode(raw_sig + "==").decode("utf-8")
            payment = json.loads(sig_json)
        except Exception:
            # Cannot decode: treat as unpaid.
            return _make_402(config, resource)

        # Build a minimal offer dict for the facilitator.
        offer: dict[str, Any] = {
            "resource": resource,
            "amount": config.amount,
            "asset": config.asset,
            "payTo": config.pay_to,
            "network": config.network,
            "models": ["x402"],
        }

        # The nonce inside the payment is the payer's own claim, so nothing is
        # served from the cache until the facilitator has verified the payment
        # and returned the nonce itself.
        # Verify with the facilitator.
        try:
            verify_result = await config.facilitator.verify(
                VerifyInput(payment=payment, offer=offer)
            )
        except TollwayError:
            raise
        except Exception as exc:
            raise TollwayError(
                "facilitator-unavailable",
                f"facilitator verify failed: {exc}",
                exc,
            ) from exc

        if not verify_result.valid:
            return _make_402(config, resource)

        assert isinstance(verify_result, VerifyResultValid)
        payer = verify_result.payer
        nonce = verify_result.nonce

        lock = self._locks.setdefault(nonce, asyncio.Lock())
        try:
            async with lock:
                return await self._settle_once(
                    request, config, resource, offer, payment, payer, nonce
                )
        finally:
            if not lock.locked() and not getattr(lock, "_waiters", None):
                self._locks.pop(nonce, None)

    async def _settle_once(
        self,
        request: GateRequest,
        config: PaywallConfig,
        resource: str,
        offer: dict[str, Any],
        payment: Any,  # noqa: ANN401 - the decoded payment is arbitrary JSON
        payer: str,
        nonce: str,
    ) -> GateResult:
        method = request.method.upper()
        cached = await self._cache.get(_cache_key(nonce))
        if cached is not None:
            if cached.method != method:
                return _make_409(
                    "offer-mismatch", "this payment was made for another method"
                )
            mismatch = _binding_mismatch(cached.receipt, offer)
            if mismatch is not None:
                return _make_409(
                    "offer-mismatch", f"this payment was made for another {mismatch}"
                )
            return PassThrough(receipt=cached.receipt)

        from .facilitator import SettleInput, SettleResultOk

        try:
            settle_result = await config.facilitator.settle(
                SettleInput(payment=payment, offer=offer, payer=payer, nonce=nonce)
            )
        except TollwayError:
            raise
        except Exception as exc:
            raise TollwayError(
                "facilitator-unavailable",
                f"facilitator settle failed: {exc}",
                exc,
            ) from exc

        if not settle_result.settled:
            return _make_402(config, resource)

        assert isinstance(settle_result, SettleResultOk)
        issued = datetime.now(UTC)
        body: dict[str, Any] = {
            "version": 1,
            "id": str(uuid.uuid4()),
            "payer": payer,
            "payee": config.pay_to,
            "amount": config.amount,
            "asset": config.asset,
            "resource": resource,
            "model": "x402",
            "settlement": {"kind": "transaction", "txHash": settle_result.tx_hash},
            "network": config.network,
            "issuedAt": issued.strftime("%Y-%m-%dT%H:%M:%S.")
            + f"{issued.microsecond // 1000:03d}Z",
        }
        assert config.receipt_signer is not None
        signed = await config.receipt_signer(body)
        try:
            receipt = validate_signed_receipt(signed, "the signed receipt")
        except TollwayError as exc:
            raise TollwayError(
                "invalid-receipt",
                f"the receipt signer returned an invalid receipt: {exc.message}",
                exc,
            ) from exc
        if receipt["receipt"] != body:
            raise TollwayError(
                "invalid-receipt",
                "the receipt signer changed the receipt body it was asked to sign",
            )

        await self._cache.set(_cache_key(nonce), SettlementEntry(receipt, method))
        return PassThrough(receipt=receipt)


def _binding_mismatch(receipt: dict[str, Any], offer: dict[str, Any]) -> str | None:
    """The first field of a cached receipt that differs from this offer, or None."""
    body = receipt.get("receipt")
    if not isinstance(body, dict):
        return "offer"
    pairs = (
        ("resource", "resource"),
        ("amount", "amount"),
        ("asset", "asset"),
        ("payee", "payTo"),
        ("network", "network"),
    )
    for receipt_field, offer_field in pairs:
        if body.get(receipt_field) != offer[offer_field]:
            return receipt_field
    return None


def create_paywall(config: PaywallConfig) -> Paywall:
    """Build a paywall gate for one resource.

    Returns a Paywall callable. Call it with a GateRequest for each
    incoming request; it returns PassThrough or PaymentRequired.
    """
    if not config.amount:
        raise ValueError("PaywallConfig.amount is required")
    if not config.asset:
        raise ValueError("PaywallConfig.asset is required")
    if not config.pay_to:
        raise ValueError("PaywallConfig.pay_to is required")
    if not config.network:
        raise ValueError("PaywallConfig.network is required")
    if config.receipt_signer is None:
        raise ValueError(
            "PaywallConfig.receipt_signer is required: the gate never issues a"
            " receipt with a placeholder signature"
        )
    return Paywall(config)
