"""Facilitator client for the Tollway Python SDK.

Ports packages/server/src/facilitator.ts and
packages/server/src/failover-facilitator.ts to Python.

A facilitator verifies a signed payment and settles it on chain, exposing
/verify, /settle, and /supported. FacilitatorClient is the gate's view of one;
FailoverFacilitator routes across several with health tracking.
"""

from __future__ import annotations

import time
from dataclasses import dataclass
from typing import Any, Protocol

from .errors import TollwayError

# ---------------------------------------------------------------------------
# Data types
# ---------------------------------------------------------------------------


@dataclass
class VerifyInput:
    """A payment and its offer, sent to /verify."""

    payment: dict[str, Any]
    offer: dict[str, Any]


@dataclass
class VerifyResultValid:
    valid: bool
    payer: str
    nonce: str


@dataclass
class VerifyResultInvalid:
    valid: bool
    reason: str


VerifyResult = VerifyResultValid | VerifyResultInvalid


@dataclass
class SettleInput:
    """A verified payment ready to settle."""

    payment: dict[str, Any]
    offer: dict[str, Any]
    payer: str
    nonce: str


@dataclass
class SettleResultOk:
    settled: bool
    tx_hash: str


@dataclass
class SettleResultFailed:
    settled: bool
    reason: str


SettleResult = SettleResultOk | SettleResultFailed


@dataclass
class FacilitatorKind:
    x402_version: int
    scheme: str
    network: str
    extra: dict[str, Any] | None = None


@dataclass
class FacilitatorCapabilities:
    kinds: list[FacilitatorKind]
    extensions: list[str]
    signers: dict[str, list[str]]


# ---------------------------------------------------------------------------
# Protocol
# ---------------------------------------------------------------------------


class FacilitatorClient(Protocol):
    """The gate's view of an x402 facilitator."""

    async def verify(self, input: VerifyInput) -> VerifyResult: ...

    async def settle(self, input: SettleInput) -> SettleResult: ...

    async def supported(self) -> FacilitatorCapabilities: ...


# ---------------------------------------------------------------------------
# Response parsing
# ---------------------------------------------------------------------------


def _parse_capabilities(raw: Any) -> FacilitatorCapabilities:
    """Parse a /supported response body into FacilitatorCapabilities.

    Throws facilitator-invalid-response when anything is missing or wrong.
    """
    if not isinstance(raw, dict):
        raise TollwayError(
            "facilitator-invalid-response",
            "facilitator /supported response is not an object",
        )

    if "kinds" not in raw or not isinstance(raw["kinds"], list):
        raise TollwayError(
            "facilitator-invalid-response",
            "facilitator /supported kinds is invalid: kinds must be an array",
        )

    kinds: list[FacilitatorKind] = []
    for i, item in enumerate(raw["kinds"]):
        if not isinstance(item, dict):
            raise TollwayError(
                "facilitator-invalid-response",
                f"facilitator /supported kinds.{i} is invalid: must be an object",
            )
        for key in ("x402Version", "scheme", "network"):
            if key not in item:
                raise TollwayError(
                    "facilitator-invalid-response",
                    f"facilitator /supported kinds.{i}.{key} is invalid: required",
                )
        x402_version = item["x402Version"]
        scheme = item["scheme"]
        network = item["network"]
        if not isinstance(x402_version, int) or x402_version <= 0:
            raise TollwayError(
                "facilitator-invalid-response",
                f"facilitator /supported kinds.{i}.x402Version is invalid:"
                " must be a positive integer",
            )
        if not isinstance(scheme, str) or not scheme:
            raise TollwayError(
                "facilitator-invalid-response",
                f"facilitator /supported kinds.{i}.scheme is invalid:"
                " must be a non-empty string",
            )
        if not isinstance(network, str) or not network:
            raise TollwayError(
                "facilitator-invalid-response",
                f"facilitator /supported kinds.{i}.network is invalid:"
                " must be a non-empty string",
            )
        extra = item.get("extra")
        if extra is not None and not isinstance(extra, dict):
            raise TollwayError(
                "facilitator-invalid-response",
                f"facilitator /supported kinds.{i}.extra is invalid: must be an object",
            )
        kinds.append(
            FacilitatorKind(
                x402_version=x402_version,
                scheme=scheme,
                network=network,
                extra=extra,
            )
        )

    extensions = raw.get("extensions", [])
    if not isinstance(extensions, list):
        raise TollwayError(
            "facilitator-invalid-response",
            "facilitator /supported extensions is invalid: must be an array",
        )

    signers = raw.get("signers", {})
    if not isinstance(signers, dict):
        raise TollwayError(
            "facilitator-invalid-response",
            "facilitator /supported signers is invalid: must be an object",
        )

    return FacilitatorCapabilities(
        kinds=kinds,
        extensions=[str(e) for e in extensions],
        signers={k: list(v) for k, v in signers.items()},
    )


# ---------------------------------------------------------------------------
# HTTP facilitator
# ---------------------------------------------------------------------------


def create_http_facilitator(
    base_url: str,
    *,
    timeout: float = 10.0,
) -> HttpFacilitatorClient:
    """Create an HTTP facilitator client speaking the x402 wire format.

    Args:
        base_url: Base URL of the facilitator, e.g. "https://facilitator.example.com".
        timeout: Per-call timeout in seconds. Default 10 s.
    """
    return HttpFacilitatorClient(base_url=base_url.rstrip("/"), timeout=timeout)


class HttpFacilitatorClient:
    """Calls a real facilitator over HTTP.

    Uses httpx for async HTTP. Transport failures raise
    TollwayError("facilitator-unavailable"). A bad response body raises
    TollwayError("facilitator-invalid-response").
    """

    def __init__(self, base_url: str, timeout: float = 10.0) -> None:
        self._base_url = base_url.rstrip("/")
        self._timeout = timeout

    async def verify(self, input: VerifyInput) -> VerifyResult:
        import httpx

        url = f"{self._base_url}/verify"
        body = {"payment": input.payment, "offer": input.offer}
        try:
            async with httpx.AsyncClient(timeout=self._timeout) as client:
                resp = await client.post(url, json=body)
        except Exception as exc:
            raise TollwayError(
                "facilitator-unavailable",
                f"facilitator /verify request failed: {exc}",
                exc,
            ) from exc

        try:
            data = resp.json()
        except Exception as exc:
            raise TollwayError(
                "facilitator-invalid-response",
                "facilitator /verify returned non-JSON body"
                f" (status {resp.status_code})",
                exc,
            ) from exc

        if not isinstance(data, dict):
            raise TollwayError(
                "facilitator-invalid-response",
                "facilitator /verify response is not an object",
            )

        is_valid = data.get("isValid")
        if not is_valid:
            reason = (
                data.get("invalidReason")
                or data.get("invalidMessage")
                or "payment rejected"
            )
            return VerifyResultInvalid(valid=False, reason=str(reason))

        payer = data.get("payer")
        if not payer:
            return VerifyResultInvalid(
                valid=False,
                reason="facilitator verified the payment but returned no payer",
            )

        nonce = data.get("nonce") or ""
        return VerifyResultValid(valid=True, payer=str(payer), nonce=str(nonce))

    async def settle(self, input: SettleInput) -> SettleResult:
        import httpx

        url = f"{self._base_url}/settle"
        body = {
            "payment": input.payment,
            "offer": input.offer,
            "payer": input.payer,
            "nonce": input.nonce,
        }
        try:
            async with httpx.AsyncClient(timeout=self._timeout) as client:
                resp = await client.post(url, json=body)
        except Exception as exc:
            raise TollwayError(
                "facilitator-unavailable",
                f"facilitator /settle request failed: {exc}",
                exc,
            ) from exc

        try:
            data = resp.json()
        except Exception as exc:
            raise TollwayError(
                "facilitator-invalid-response",
                "facilitator /settle returned non-JSON body"
                f" (status {resp.status_code})",
                exc,
            ) from exc

        if not isinstance(data, dict):
            raise TollwayError(
                "facilitator-invalid-response",
                "facilitator /settle response is not an object",
            )

        if not data.get("success"):
            reason = (
                data.get("errorReason")
                or data.get("errorMessage")
                or "settlement rejected"
            )
            return SettleResultFailed(settled=False, reason=str(reason))

        tx_hash = data.get("transaction") or data.get("txHash") or ""
        return SettleResultOk(settled=True, tx_hash=str(tx_hash))

    async def supported(self) -> FacilitatorCapabilities:
        import httpx

        url = f"{self._base_url}/supported"
        try:
            async with httpx.AsyncClient(timeout=self._timeout) as client:
                resp = await client.get(url)
        except Exception as exc:
            raise TollwayError(
                "facilitator-unavailable",
                f"facilitator /supported request failed: {exc}",
                exc,
            ) from exc

        try:
            data = resp.json()
        except Exception as exc:
            raise TollwayError(
                "facilitator-invalid-response",
                "facilitator /supported returned non-JSON body"
                f" (status {resp.status_code})",
                exc,
            ) from exc

        return _parse_capabilities(data)


# ---------------------------------------------------------------------------
# Failover facilitator
# ---------------------------------------------------------------------------


@dataclass
class FailoverMember:
    """One backing facilitator inside the failover set."""

    id: str
    client: FacilitatorClient


@dataclass
class _Health:
    consecutive_failures: int = 0
    cooldown_until: float = 0.0
    healthy: bool = True


_DEFAULT_FAILURE_THRESHOLD = 3
_DEFAULT_COOLDOWN_S = 30.0


class FailoverFacilitator:
    """Multi-facilitator client with health tracking and safe failover.

    verify() and supported() fan out to the first healthy facilitator.
    settle() pins a payment to the first facilitator that received it,
    so a retry always goes to the same one (Soroban nonce is not idempotent
    across facilitators).
    """

    def __init__(
        self,
        members: list[FailoverMember],
        *,
        failure_threshold: int = _DEFAULT_FAILURE_THRESHOLD,
        cooldown_seconds: float = _DEFAULT_COOLDOWN_S,
    ) -> None:
        if not members:
            raise TollwayError(
                "payment-failed",
                "FailoverFacilitator: at least one facilitator must be provided",
            )
        ids = [m.id for m in members]
        if len(ids) != len(set(ids)):
            raise TollwayError(
                "payment-failed",
                "FailoverFacilitator: duplicate facilitator ids",
            )
        self._members = members
        self._failure_threshold = failure_threshold
        self._cooldown_s = cooldown_seconds
        self._health: dict[str, _Health] = {m.id: _Health() for m in members}
        # settlement pin store: maps nonce key -> facilitator id
        self._pins: dict[str, str] = {}

    # ------------------------------------------------------------------
    # Health helpers
    # ------------------------------------------------------------------

    def _is_usable(self, fid: str) -> bool:
        h = self._health.get(fid)
        if h is None:
            return False
        if h.healthy:
            return True
        if h.cooldown_until <= time.monotonic():
            h.healthy = True
            h.consecutive_failures = 0
            return True
        return False

    def _on_success(self, fid: str) -> None:
        h = self._health.get(fid)
        if h:
            h.consecutive_failures = 0
            h.healthy = True

    def _on_failure(self, fid: str) -> None:
        h = self._health.get(fid)
        if h:
            h.consecutive_failures += 1
            if h.consecutive_failures >= self._failure_threshold and h.healthy:
                h.healthy = False
                h.cooldown_until = time.monotonic() + self._cooldown_s

    def _eligible(self) -> list[FailoverMember]:
        return [m for m in self._members if self._is_usable(m.id)]

    # ------------------------------------------------------------------
    # FacilitatorClient methods
    # ------------------------------------------------------------------

    async def verify(self, input: VerifyInput) -> VerifyResult:
        eligible = self._eligible()
        if not eligible:
            raise TollwayError(
                "facilitator-unavailable",
                "no facilitator eligible for verify: all unhealthy",
            )
        last_error: Exception | None = None
        for member in eligible:
            try:
                result = await member.client.verify(input)
                self._on_success(member.id)
                return result
            except TollwayError as exc:
                if exc.code != "facilitator-unavailable":
                    raise
                last_error = exc
                self._on_failure(member.id)
            except Exception as exc:
                last_error = exc
                self._on_failure(member.id)
        raise TollwayError(
            "facilitator-unavailable",
            f"every eligible facilitator failed verify: {last_error}",
            last_error,
        )

    async def settle(self, input: SettleInput) -> SettleResult:
        pin_key = f"x402:{input.nonce}"
        existing = self._pins.get(pin_key)
        if existing is not None:
            pinned = next((m for m in self._members if m.id == existing), None)
            if pinned is None:
                raise TollwayError(
                    "payment-failed",
                    f"pinned facilitator {existing} is not configured"
                    " in this failover set",
                )
            return await pinned.client.settle(input)

        eligible = self._eligible()
        if not eligible:
            raise TollwayError(
                "facilitator-unavailable",
                "no facilitator eligible for settle: all unhealthy",
            )

        last_error: Exception | None = None
        for member in eligible:
            # Set the pin speculatively before sending.
            self._pins[pin_key] = member.id
            try:
                result = await member.client.settle(input)
                self._on_success(member.id)
                return result
            except TollwayError as exc:
                if exc.code not in ("facilitator-unavailable",):
                    raise
                last_error = exc
                self._on_failure(member.id)
                # Release pin so the next member can try.
                if self._pins.get(pin_key) == member.id:
                    del self._pins[pin_key]
            except Exception as exc:
                last_error = exc
                self._on_failure(member.id)
                if self._pins.get(pin_key) == member.id:
                    del self._pins[pin_key]

        raise TollwayError(
            "facilitator-unavailable",
            f"every eligible facilitator failed settle: {last_error}",
            last_error,
        )

    async def supported(self) -> FacilitatorCapabilities:
        eligible = self._eligible()
        if not eligible:
            raise TollwayError(
                "facilitator-unavailable",
                "no facilitator eligible for supported: all unhealthy",
            )
        last_error: Exception | None = None
        for member in eligible:
            try:
                caps = await member.client.supported()
                self._on_success(member.id)
                return caps
            except TollwayError as exc:
                if exc.code != "facilitator-unavailable":
                    raise
                last_error = exc
                self._on_failure(member.id)
            except Exception as exc:
                last_error = exc
                self._on_failure(member.id)
        raise TollwayError(
            "facilitator-unavailable",
            f"every eligible facilitator failed supported: {last_error}",
            last_error,
        )
