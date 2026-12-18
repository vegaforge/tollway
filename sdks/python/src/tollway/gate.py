"""Framework-agnostic paywall gate for the Tollway Python SDK.

Ports the core gate contract from packages/server/src/gate.ts. This module
defines the data types (GateRequest, GateResult, PaywallConfig), the
create_paywall factory, and the two possible outcomes: PassThrough and
PaymentRequired.

No framework dependency. Adapters (FastAPI, Flask, etc.) wrap the
Paywall callable returned by create_paywall.
"""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from typing import Any

from .cache import InMemorySettlementCache, SettlementCache, SettlementEntry
from .errors import TollwayError
from .facilitator import FacilitatorClient, VerifyInput, VerifyResultValid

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
    """

    amount: str
    asset: str
    pay_to: str
    network: str
    facilitator: FacilitatorClient
    resource: str | None = None
    cache: SettlementCache | None = None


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

        # Check the settlement cache first.
        # Nonce may be provided by the payment or derived later.
        nonce: str | None = None
        if isinstance(payment, dict):
            raw_nonce: object = payment.get("nonce")
            if raw_nonce is None and isinstance(payment.get("payload"), dict):
                raw_nonce = payment["payload"].get("nonce")
            if isinstance(raw_nonce, str):
                nonce = raw_nonce

        if nonce:
            cached = await self._cache.get(_cache_key(nonce))
            if cached is not None and cached.method == request.method.upper():
                return PassThrough(receipt=cached.receipt)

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

        # Check cache again with confirmed nonce.
        cached = await self._cache.get(_cache_key(nonce))
        if cached is not None and cached.method == request.method.upper():
            return PassThrough(receipt=cached.receipt)

        # Settle.
        from .facilitator import SettleInput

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

        # Build a minimal receipt.
        from .facilitator import SettleResultOk

        assert isinstance(settle_result, SettleResultOk)
        receipt: dict[str, Any] = {
            "receipt": {
                "resource": resource,
                "amount": config.amount,
                "asset": config.asset,
                "payee": config.pay_to,
                "network": config.network,
                "payer": payer,
                "model": "x402",
                "settlement": {
                    "kind": "transaction",
                    "txHash": settle_result.tx_hash,
                },
            },
            "signature": "",
        }

        # Store in cache.
        entry = SettlementEntry(receipt=receipt, method=request.method.upper())
        await self._cache.set(_cache_key(nonce), entry)

        return PassThrough(receipt=receipt)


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
    return Paywall(config)
