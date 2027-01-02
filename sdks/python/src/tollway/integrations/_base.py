"""Shared paid-fetch tool core and spend tracker for Python agent frameworks (#427).

Mirrors ``packages/ai-sdk/src/index.ts``:
- Refuses disallowed origins, methods, redirects, and reserved headers before
  sending any request.
- Uses Tollway's paying ``httpx`` transport (``AsyncPaymentTransport``) with
  ``PolicyEngine`` budget enforcement and ``OfferChecks`` ceilings.
- Caps returned response bodies to ``max_body_bytes`` so large payloads do not
  overflow a model's context.
- Returns structured JSON-serializable results carrying cost and receipt id
  (never the raw signature) on success, or ``status="blocked"`` with the policy
  reason when the budget or policy blocks payment.
- Tracks cumulative spend in ``SpendTracker`` so framework callbacks/hooks can
  expose spend so far to tracing.
"""

from __future__ import annotations

import json
from collections.abc import Awaitable, Callable, Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any
from urllib.parse import urlsplit

import httpx

from ..challenge import offer_from_challenge
from ..client import AsyncPaymentTransport
from ..errors import TollwayError
from ..headers import (
    TOLLWAY_RECEIPT_HEADER,
    decode_header,
    encode_x402_header,
    read_header,
)
from ..networks import StellarNetwork
from ..offer_checks import OfferChecks, run_offer_checks
from ..policy import PaymentIntent, PolicyEngine, PolicyReservation
from ..receipt.verify import ReceiptVerifier, verify_receipt
from ..receipts import validate_signed_receipt
from ..types import PaymentOffer

PAID_FETCH_METHODS: tuple[str, ...] = ("GET", "POST", "PUT", "PATCH", "DELETE")
DEFAULT_MAX_BODY_BYTES = 32_768
DEFAULT_MAX_DOWNLOAD_BYTES = 262_144
DEFAULT_MAX_REQUEST_BODY_BYTES = 65_536
RESERVED_HEADERS: frozenset[str] = frozenset(
    {
        "authorization",
        "cookie",
        "payment-signature",
        "x-payment",
        "tollway-receipt",
    }
)

#: Builds the ``PAYMENT-SIGNATURE`` header string for an approved offer.
OfferPayer = Callable[[PaymentOffer, httpx.Request], Awaitable[str]]


@dataclass(frozen=True)
class ReceiptSummary:
    """Compact receipt details safe to place in an LLM tool result."""

    id: str
    amount: str
    asset: str
    payee: str
    model: str

    def to_dict(self) -> dict[str, str]:
        return {
            "id": self.id,
            "amount": self.amount,
            "asset": self.asset,
            "payee": self.payee,
            "model": self.model,
        }


@dataclass(frozen=True)
class RemainingBudget:
    """Spend room remaining for the asset and payee just paid."""

    asset: str
    payee: str
    remaining: str | None
    limited_by: str | None

    def to_dict(self) -> dict[str, str | None]:
        return {
            "asset": self.asset,
            "payee": self.payee,
            "remaining": self.remaining,
            "limitedBy": self.limited_by,
        }


@dataclass(frozen=True)
class SpendRecord:
    """One recorded paid tool call for tracing callbacks and hooks."""

    url: str
    method: str
    receipt_id: str
    amount: str
    asset: str
    payee: str
    model: str

    def to_dict(self) -> dict[str, str]:
        return {
            "url": self.url,
            "method": self.method,
            "receiptId": self.receipt_id,
            "amount": self.amount,
            "asset": self.asset,
            "payee": self.payee,
            "model": self.model,
        }


@dataclass
class SpendTracker:
    """Accumulates spend across paid tool calls for framework tracing hooks."""

    records: list[SpendRecord] = field(default_factory=list)
    _totals: dict[str, int] = field(default_factory=dict)

    def record(self, item: SpendRecord) -> None:
        self.records.append(item)
        self._totals[item.asset] = self._totals.get(item.asset, 0) + int(item.amount)

    def total_spent(self, asset: str) -> int:
        """Total base units spent so far for ``asset``."""
        return self._totals.get(asset, 0)

    def totals_by_asset(self) -> dict[str, str]:
        """Map of ``asset -> integer string total`` spent so far."""
        return {asset: str(total) for asset, total in sorted(self._totals.items())}

    def snapshot(self) -> dict[str, Any]:
        """JSON-safe summary for tracing spans, callbacks, and run hooks."""
        return {
            "paidCalls": len(self.records),
            "totalsByAsset": self.totals_by_asset(),
            "receiptIds": [r.receipt_id for r in self.records],
        }


@dataclass(frozen=True)
class PaidFetchResult:
    """Structured result returned to an agent framework tool caller."""

    status: str  # "ok", "blocked", or "outcome-unknown"
    http_status: int | None = None
    paid: bool = False
    body: str = ""
    truncated: bool = False
    content_type: str | None = None
    receipt: ReceiptSummary | None = None
    remaining_budget: RemainingBudget | None = None
    rule: str | None = None
    detail: str | None = None

    def to_dict(self) -> dict[str, Any]:
        if self.status == "blocked":
            return {
                "status": "blocked",
                "rule": self.rule,
                "detail": self.detail,
            }
        if self.status == "outcome-unknown":
            unknown_out: dict[str, Any] = {
                "status": "outcome-unknown",
                "paid": False,
                "rule": self.rule or "outcome-unknown",
                "detail": self.detail,
            }
            if self.http_status is not None:
                unknown_out["httpStatus"] = self.http_status
            if self.remaining_budget is not None:
                unknown_out["remainingBudget"] = self.remaining_budget.to_dict()
            return unknown_out
        out: dict[str, Any] = {
            "status": "ok",
            "httpStatus": self.http_status,
            "paid": self.paid,
            "body": self.body,
            "truncated": self.truncated,
        }
        if self.content_type is not None:
            out["contentType"] = self.content_type
        if self.receipt is not None:
            out["receipt"] = self.receipt.to_dict()
        if self.remaining_budget is not None:
            out["remainingBudget"] = self.remaining_budget.to_dict()
        return out

    def to_json(self) -> str:
        return json.dumps(self.to_dict(), sort_keys=True)


class _PaymentBlocked(Exception):
    """Internal sentinel carrying a policy or offer refusal across httpx."""

    def __init__(self, rule: str, detail: str) -> None:
        super().__init__(detail)
        self.rule = rule
        self.detail = detail


@dataclass(frozen=True)
class PaidFetchConfig:
    """Configuration for a model-facing paid HTTP tool."""

    allowed_origins: Sequence[str]
    payer: OfferPayer
    network: StellarNetwork = "testnet"
    methods: Sequence[str] = ("GET",)
    max_body_bytes: int = DEFAULT_MAX_BODY_BYTES
    max_download_bytes: int | None = None
    max_request_body_bytes: int = DEFAULT_MAX_REQUEST_BODY_BYTES
    policy: PolicyEngine | None = None
    offer_checks: OfferChecks | None = None
    verifier: ReceiptVerifier | None = None
    transport: httpx.AsyncBaseTransport | None = None
    spend_tracker: SpendTracker | None = None
    description: str | None = None


def _normalise_origin(raw: str) -> str:
    parts = urlsplit(raw)
    if parts.scheme not in ("http", "https") or not parts.netloc:
        raise ValueError(f"{raw!r} is not an http or https origin")
    return f"{parts.scheme}://{parts.netloc}"


def _normalise_origins(origins: Sequence[str]) -> frozenset[str]:
    if not origins:
        raise ValueError("allowed_origins must name at least one origin")
    return frozenset(_normalise_origin(origin) for origin in origins)


async def _read_capped_body(
    response: httpx.Response,
    max_body_bytes: int,
    max_download_bytes: int,
) -> tuple[bytes, bool]:
    """Stream response bytes up to ``max_body_bytes`` within ``max_download_bytes``."""
    keep_limit = min(max_body_bytes, max_download_bytes)
    collected = bytearray()
    downloaded = 0
    truncated = False
    async for chunk in response.aiter_bytes():
        if not chunk:
            continue
        remaining_keep = keep_limit - len(collected)
        if remaining_keep > 0:
            collected.extend(chunk[:remaining_keep])
        downloaded += len(chunk)
        if downloaded > keep_limit:
            truncated = True
            break
        if downloaded >= max_download_bytes:
            content_length = response.headers.get("content-length")
            if content_length is not None and content_length.isdigit():
                truncated = int(content_length) > len(collected)
            else:
                truncated = True
            break
    return bytes(collected), truncated


def _extract_receipt(
    response: httpx.Response, verifier: ReceiptVerifier | None
) -> dict[str, Any] | None:
    raw = read_header(dict(response.headers), TOLLWAY_RECEIPT_HEADER)
    if raw is None:
        return None
    decoded = decode_header(raw)
    if verifier is not None:
        check = verify_receipt(decoded, verifier)
        if not check.valid or check.receipt is None:
            raise TollwayError(
                "invalid-receipt",
                f"response receipt failed verification: {check.reason}",
            )
        return check.receipt
    return validate_signed_receipt(decoded, "response receipt")


def _extract_offer_from_402(
    response: httpx.Response,
    resource: str,
    network: StellarNetwork,
    body_bytes: bytes | None = None,
) -> PaymentOffer:
    headers = dict(response.headers)
    # Python's Paywall._make_402 currently puts the challenge JSON in the
    # body / WWW-Authenticate rather than PAYMENT-REQUIRED. Support both
    # standard PAYMENT-REQUIRED / MPP headers and the JSON body challenge.
    try:
        return offer_from_challenge(response.status_code, headers, resource, network)
    except TollwayError:
        raw_text = (
            body_bytes.decode("utf-8", errors="ignore")
            if body_bytes is not None
            else response.text
        )
        body_text = raw_text.strip()
        if not body_text:
            raise
        try:
            payload = json.loads(body_text)
        except ValueError as exc:
            raise TollwayError(
                "offer-rejected", "402 response carries no valid challenge"
            ) from exc
        if isinstance(payload, dict) and payload.get("x402Version") == 2:
            # Normalise bare network names (e.g. "testnet") to CAIP-2 if needed.
            accepts = payload.get("accepts")
            if isinstance(accepts, list):
                normalised_accepts = []
                for item in accepts:
                    if isinstance(item, dict):
                        entry = dict(item)
                        net = entry.get("network")
                        if net == "testnet":
                            entry["network"] = "stellar:testnet"
                        elif net == "mainnet":
                            entry["network"] = "stellar:pubnet"
                        normalised_accepts.append(entry)
                payload = {**payload, "accepts": normalised_accepts}
            synth_headers = {"PAYMENT-REQUIRED": encode_x402_header(payload)}
            return offer_from_challenge(
                response.status_code, synth_headers, resource, network
            )
        raise


class PaidFetchExecutor:
    """Executes paid HTTP fetches within policy, offer, and origin boundaries."""

    def __init__(self, config: PaidFetchConfig) -> None:
        self._allowed_origins = _normalise_origins(config.allowed_origins)
        self._methods = frozenset(m.upper() for m in config.methods)
        if not self._methods or not self._methods.issubset(PAID_FETCH_METHODS):
            raise ValueError(
                f"methods must be a non-empty subset of {PAID_FETCH_METHODS}"
            )
        if config.max_body_bytes < 1:
            raise ValueError("max_body_bytes must be a positive integer")
        if config.max_request_body_bytes < 1:
            raise ValueError("max_request_body_bytes must be a positive integer")
        if config.max_download_bytes is None:
            self._max_download_bytes = max(
                DEFAULT_MAX_DOWNLOAD_BYTES, config.max_body_bytes
            )
        else:
            if config.max_download_bytes < 1:
                raise ValueError("max_download_bytes must be a positive integer")
            self._max_download_bytes = config.max_download_bytes
        self._max_body_bytes = config.max_body_bytes
        self._max_request_body_bytes = config.max_request_body_bytes
        self._network = config.network
        self._payer = config.payer
        self._policy = config.policy
        self._offer_checks = config.offer_checks
        self._verifier = config.verifier
        self._inner_transport = config.transport
        self.spend_tracker = config.spend_tracker or SpendTracker()
        self.description = config.description or self._default_description()

    def _default_description(self) -> str:
        origins = ", ".join(sorted(self._allowed_origins))
        methods = ", ".join(sorted(self._methods))
        return (
            "Fetch a URL, paying for it if the server asks for payment (HTTP 402). "
            f"Only these origins are allowed: {origins}. "
            f"Allowed methods: {methods}. "
            f"The body is cut at {self._max_body_bytes} bytes. "
            "A payment refused by the budget, policy, or price limit returns "
            'status "blocked" with the rule that refused it.'
        )

    def _refuse_before_request(
        self,
        url: str,
        method: str,
        headers: Mapping[str, str] | None,
        body: str | None = None,
    ) -> PaidFetchResult | None:
        try:
            origin = _normalise_origin(url)
        except ValueError as exc:
            return PaidFetchResult(
                status="blocked", rule="origin-not-allowed", detail=str(exc)
            )
        if origin not in self._allowed_origins:
            allowed = ", ".join(sorted(self._allowed_origins))
            return PaidFetchResult(
                status="blocked",
                rule="origin-not-allowed",
                detail=f"{origin} is not an allowed origin; allowed: {allowed}",
            )
        upper_method = method.upper()
        if upper_method not in self._methods:
            allowed_m = ", ".join(sorted(self._methods))
            return PaidFetchResult(
                status="blocked",
                rule="method-not-allowed",
                detail=f"{upper_method} is not allowed; allowed: {allowed_m}",
            )
        for name in headers or {}:
            if name.lower() in RESERVED_HEADERS:
                return PaidFetchResult(
                    status="blocked",
                    rule="header-not-allowed",
                    detail=f"the {name} header is set by the host, not the model",
                )
        if body is not None and upper_method != "GET":
            body_len = len(body.encode("utf-8"))
            if body_len > self._max_request_body_bytes:
                return PaidFetchResult(
                    status="blocked",
                    rule="request-body-too-large",
                    detail=(
                        f"request body is {body_len} bytes, exceeding the "
                        f"{self._max_request_body_bytes}-byte limit"
                    ),
                )
        return None

    def _remaining_budget(self, asset: str, payee: str) -> RemainingBudget | None:
        if self._policy is None:
            return None
        hr = self._policy.headroom(asset, payee)
        return RemainingBudget(
            asset=hr.asset,
            payee=hr.payee,
            remaining=hr.headroom,
            limited_by=hr.limited_by,
        )

    def _commit_unknown_outcome(
        self,
        reservation: PolicyReservation | None,
        offer: PaymentOffer | None,
        *,
        rule: str,
        detail: str,
        http_status: int | None = None,
    ) -> PaidFetchResult:
        if self._policy is not None and reservation is not None:
            self._policy.commit(reservation)
        remaining = (
            self._remaining_budget(offer.asset, offer.pay_to)
            if offer is not None
            else None
        )
        return PaidFetchResult(
            status="outcome-unknown",
            http_status=http_status,
            paid=False,
            rule=rule,
            detail=detail,
            remaining_budget=remaining,
        )

    async def execute(
        self,
        url: str,
        *,
        method: str = "GET",
        headers: Mapping[str, str] | None = None,
        body: str | None = None,
    ) -> PaidFetchResult:
        """Fetch ``url``, paying a 402 within policy and recording spend."""
        refusal = self._refuse_before_request(url, method, headers, body)
        if refusal is not None:
            return refusal

        upper_method = method.upper()
        active_reservation: PolicyReservation | None = None
        paid_offer: PaymentOffer | None = None
        payment_sent = False

        async def _pay_402(
            response: httpx.Response, request: httpx.Request
        ) -> str | None:
            nonlocal active_reservation, paid_offer, payment_sent
            try:
                challenge_bytes, challenge_truncated = await _read_capped_body(
                    response, self._max_download_bytes, self._max_download_bytes
                )
            finally:
                await response.aclose()
            if challenge_truncated:
                offer = _extract_offer_from_402(
                    response, str(request.url), self._network, body_bytes=b""
                )
            else:
                offer = _extract_offer_from_402(
                    response,
                    str(request.url),
                    self._network,
                    body_bytes=challenge_bytes,
                )
            if self._offer_checks is not None:
                try:
                    run_offer_checks(
                        offer, str(request.url), self._network, self._offer_checks
                    )
                except TollwayError as exc:
                    raise _PaymentBlocked(
                        f"offer-check:{exc.code}", exc.message
                    ) from exc

            if self._policy is not None:
                intent = PaymentIntent(
                    payee=offer.pay_to,
                    resource=offer.resource,
                    amount=offer.amount,
                    asset=offer.asset,
                    model=offer.models[0] if offer.models else "x402",
                )
                attempt = self._policy.reserve(intent)
                if not attempt.trace["allowed"]:
                    failing = next(
                        e for e in attempt.trace["entries"] if e["outcome"] == "fail"
                    )
                    raise _PaymentBlocked(
                        f"policy:{failing['rule']}", failing["detail"]
                    )
                active_reservation = attempt.reservation

            paid_offer = offer
            try:
                signature = await self._payer(offer, request)
            except Exception:
                if self._policy is not None and active_reservation is not None:
                    self._policy.release(active_reservation)
                    active_reservation = None
                raise
            if signature is None:
                if self._policy is not None and active_reservation is not None:
                    self._policy.release(active_reservation)
                    active_reservation = None
                return None
            payment_sent = True
            return signature

        inner = self._inner_transport or httpx.AsyncHTTPTransport()
        transport = AsyncPaymentTransport(inner, _pay_402)
        req_content = (
            body.encode("utf-8")
            if (body is not None and upper_method != "GET")
            else None
        )

        try:
            async with httpx.AsyncClient(
                transport=transport, follow_redirects=False
            ) as client:
                async with client.stream(
                    upper_method,
                    url,
                    headers=dict(headers) if headers else None,
                    content=req_content,
                ) as response:
                    if (
                        300 <= response.status_code < 400
                        and "location" in response.headers
                    ):
                        if payment_sent:
                            return self._commit_unknown_outcome(
                                active_reservation,
                                paid_offer,
                                rule="redirect-after-payment",
                                detail=(
                                    "payment was sent but the server responded with a "
                                    "disallowed redirect; settlement outcome is unknown"
                                ),
                                http_status=response.status_code,
                            )
                        if self._policy is not None and active_reservation is not None:
                            self._policy.release(active_reservation)
                        return PaidFetchResult(
                            status="blocked",
                            rule="redirect-not-allowed",
                            detail="redirects are not allowed for paid_fetch",
                        )

                    try:
                        receipt_doc = _extract_receipt(response, self._verifier)
                    except TollwayError as exc:
                        if payment_sent:
                            return self._commit_unknown_outcome(
                                active_reservation,
                                paid_offer,
                                rule="invalid-receipt",
                                detail=(
                                    "payment was sent but the response receipt failed "
                                    f"verification: {exc.message}"
                                ),
                                http_status=response.status_code,
                            )
                        raise

                    if receipt_doc is not None:
                        if self._policy is not None and active_reservation is not None:
                            self._policy.commit(active_reservation)
                    elif payment_sent:
                        return self._commit_unknown_outcome(
                            active_reservation,
                            paid_offer,
                            rule="missing-receipt",
                            detail=(
                                f"payment was sent but the HTTP {response.status_code} "
                                "response carried no receipt; settlement outcome is "
                                "unknown"
                            ),
                            http_status=response.status_code,
                        )
                    elif self._policy is not None and active_reservation is not None:
                        self._policy.release(active_reservation)

                    raw_bytes, truncated = await _read_capped_body(
                        response, self._max_body_bytes, self._max_download_bytes
                    )
                    http_status = response.status_code
                    content_type = response.headers.get("content-type")
        except _PaymentBlocked as blocked:
            return PaidFetchResult(
                status="blocked", rule=blocked.rule, detail=blocked.detail
            )
        except Exception as exc:
            if payment_sent:
                return self._commit_unknown_outcome(
                    active_reservation,
                    paid_offer,
                    rule="transport-error",
                    detail=(
                        "payment was sent but the request failed before settlement "
                        f"could be confirmed: {exc}"
                    ),
                )
            if self._policy is not None and active_reservation is not None:
                self._policy.release(active_reservation)
            raise

        text_body = raw_bytes.decode("utf-8", errors="ignore")

        receipt_summary: ReceiptSummary | None = None
        remaining_budget: RemainingBudget | None = None
        if receipt_doc is not None:
            rbody = receipt_doc["receipt"]
            receipt_summary = ReceiptSummary(
                id=str(rbody["id"]),
                amount=str(rbody["amount"]),
                asset=str(rbody["asset"]),
                payee=str(rbody["payee"]),
                model=str(rbody["model"]),
            )
            self.spend_tracker.record(
                SpendRecord(
                    url=url,
                    method=upper_method,
                    receipt_id=receipt_summary.id,
                    amount=receipt_summary.amount,
                    asset=receipt_summary.asset,
                    payee=receipt_summary.payee,
                    model=receipt_summary.model,
                )
            )
            remaining_budget = self._remaining_budget(
                receipt_summary.asset, receipt_summary.payee
            )
        elif paid_offer is not None:
            remaining_budget = self._remaining_budget(
                paid_offer.asset, paid_offer.pay_to
            )

        return PaidFetchResult(
            status="ok",
            http_status=http_status,
            paid=receipt_summary is not None,
            body=text_body,
            truncated=truncated,
            content_type=content_type,
            receipt=receipt_summary,
            remaining_budget=remaining_budget,
        )


def create_paid_fetch_executor(config: PaidFetchConfig) -> PaidFetchExecutor:
    """Build a framework-agnostic ``PaidFetchExecutor``."""
    return PaidFetchExecutor(config)
