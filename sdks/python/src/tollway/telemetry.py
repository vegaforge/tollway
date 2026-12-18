"""OpenTelemetry instrumentation for the Tollway Python SDK.

Span and metric names match the TypeScript observability package
(packages/observability/src/) exactly.

Design constraints
------------------
- Depends on ``opentelemetry-api`` only.  No SDK dependency.
- Low-cardinality attributes only: no payer addresses, no URLs with IDs.
- Gate-side spans: ``tollway.challenge``, ``tollway.verify``,
  ``tollway.settle``, ``tollway.receipt.sign``.
- Client-side spans: ``tollway.client.challenge_parse``,
  ``tollway.client.policy_check``, ``tollway.client.settle``,
  ``tollway.client.retry``.
- Metrics:
  - ``tollway.payments`` (counter)  -- payments by outcome, model, asset
  - ``tollway.settle.latency`` (histogram) -- settle latency in seconds
  - ``tollway.budget.remaining`` (gauge) -- budget remaining in base units

The module degrades gracefully when ``opentelemetry-api`` is not installed:
all public functions become no-ops and ``instrument_gate`` / ``instrument_client``
return passthrough wrappers.
"""

from __future__ import annotations

import contextlib
from collections.abc import Callable, Generator
from typing import Any

try:
    from opentelemetry import metrics, trace
    from opentelemetry.trace import StatusCode

    _OTEL_AVAILABLE = True
except ImportError:  # pragma: no cover
    _OTEL_AVAILABLE = False

# ---------------------------------------------------------------------------
# Tracer / meter singletons
# ---------------------------------------------------------------------------

_TRACER_NAME = "tollway"
_METER_NAME = "tollway"

# Span names (gate side)
SPAN_CHALLENGE = "tollway.challenge"
SPAN_VERIFY = "tollway.verify"
SPAN_SETTLE = "tollway.settle"
SPAN_RECEIPT_SIGN = "tollway.receipt.sign"

# Span names (client side)
SPAN_CLIENT_CHALLENGE_PARSE = "tollway.client.challenge_parse"
SPAN_CLIENT_POLICY_CHECK = "tollway.client.policy_check"
SPAN_CLIENT_SETTLE = "tollway.client.settle"
SPAN_CLIENT_RETRY = "tollway.client.retry"

# Metric names
METRIC_PAYMENTS = "tollway.payments"
METRIC_SETTLE_LATENCY = "tollway.settle.latency"
METRIC_BUDGET_REMAINING = "tollway.budget.remaining"


# ---------------------------------------------------------------------------
# Internal helpers
# ---------------------------------------------------------------------------


def _tracer() -> Any:
    if not _OTEL_AVAILABLE:
        return _NoOpTracer()
    return trace.get_tracer(_TRACER_NAME)


def _meter() -> Any:
    if not _OTEL_AVAILABLE:
        return _NoOpMeter()
    return metrics.get_meter(_METER_NAME)


# ---------------------------------------------------------------------------
# No-op shims (used when opentelemetry-api is absent)
# ---------------------------------------------------------------------------


class _NoOpSpan:
    def __enter__(self) -> _NoOpSpan:
        return self

    def __exit__(self, *_: Any) -> None:
        pass

    def set_attribute(self, key: str, value: Any) -> None:
        pass

    def set_status(self, *_: Any) -> None:
        pass

    def record_exception(self, exc: BaseException) -> None:
        pass


class _NoOpTracer:
    @contextlib.contextmanager
    def start_as_current_span(
        self,
        name: str,
        **kwargs: Any,
    ) -> Generator[_NoOpSpan, None, None]:
        yield _NoOpSpan()


class _NoOpMeter:
    def create_counter(self, name: str, **kwargs: Any) -> _NoOpCounter:
        return _NoOpCounter()

    def create_histogram(self, name: str, **kwargs: Any) -> _NoOpHistogram:
        return _NoOpHistogram()

    def create_observable_gauge(self, name: str, **kwargs: Any) -> None:
        pass


class _NoOpCounter:
    def add(
        self, amount: int | float, attributes: dict[str, str] | None = None
    ) -> None:
        pass


class _NoOpHistogram:
    def record(self, amount: float, attributes: dict[str, str] | None = None) -> None:
        pass


# ---------------------------------------------------------------------------
# Public span context managers
# ---------------------------------------------------------------------------


@contextlib.contextmanager
def span_challenge(
    model: str = "",
    asset: str = "",
) -> Generator[Any, None, None]:
    """Gate: span around challenge emission."""
    with _tracer().start_as_current_span(SPAN_CHALLENGE) as s:
        if model:
            s.set_attribute("tollway.model", model)
        if asset:
            s.set_attribute("tollway.asset", asset)
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_verify(model: str = "", asset: str = "") -> Generator[Any, None, None]:
    """Gate: span around payment verification."""
    with _tracer().start_as_current_span(SPAN_VERIFY) as s:
        if model:
            s.set_attribute("tollway.model", model)
        if asset:
            s.set_attribute("tollway.asset", asset)
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_settle(model: str = "", asset: str = "") -> Generator[Any, None, None]:
    """Gate: span around settlement."""
    with _tracer().start_as_current_span(SPAN_SETTLE) as s:
        if model:
            s.set_attribute("tollway.model", model)
        if asset:
            s.set_attribute("tollway.asset", asset)
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_receipt_sign() -> Generator[Any, None, None]:
    """Gate: span around receipt signing."""
    with _tracer().start_as_current_span(SPAN_RECEIPT_SIGN) as s:
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_client_challenge_parse() -> Generator[Any, None, None]:
    """Client: span around challenge parsing."""
    with _tracer().start_as_current_span(SPAN_CLIENT_CHALLENGE_PARSE) as s:
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_client_policy_check() -> Generator[Any, None, None]:
    """Client: span around policy evaluation."""
    with _tracer().start_as_current_span(SPAN_CLIENT_POLICY_CHECK) as s:
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_client_settle(model: str = "", asset: str = "") -> Generator[Any, None, None]:
    """Client: span around client-side settlement."""
    with _tracer().start_as_current_span(SPAN_CLIENT_SETTLE) as s:
        if model:
            s.set_attribute("tollway.model", model)
        if asset:
            s.set_attribute("tollway.asset", asset)
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


@contextlib.contextmanager
def span_client_retry(attempt: int = 0) -> Generator[Any, None, None]:
    """Client: span around a retry attempt."""
    with _tracer().start_as_current_span(SPAN_CLIENT_RETRY) as s:
        s.set_attribute("tollway.retry.attempt", attempt)
        try:
            yield s
        except Exception as exc:
            s.record_exception(exc)
            if _OTEL_AVAILABLE:
                s.set_status(StatusCode.ERROR)
            raise


# ---------------------------------------------------------------------------
# Metric helpers
# ---------------------------------------------------------------------------


def _payments_counter() -> Any:
    return _meter().create_counter(
        METRIC_PAYMENTS,
        unit="1",
        description="Payments recorded, by outcome, settlement model and asset.",
    )


def _settle_latency_histogram() -> Any:
    return _meter().create_histogram(
        METRIC_SETTLE_LATENCY,
        unit="s",
        description="Settlement latency in seconds.",
    )


def record_payment(
    outcome: str,
    model: str,
    asset: str,
    amount: int = 1,
) -> None:
    """Increment the payments counter.

    Parameters
    ----------
    outcome:
        One of ``"settled"``, ``"failed"``, ``"skipped"``.
    model:
        Settlement model (e.g. ``"x402"``, ``"mpp"``).
    asset:
        Asset identifier (e.g. ``"USDC"``, ``"native"``).
    amount:
        How much to increment (usually 1).
    """
    _payments_counter().add(
        amount,
        {"tollway.outcome": outcome, "tollway.model": model, "tollway.asset": asset},
    )


def record_settle_latency(latency_s: float, model: str, outcome: str) -> None:
    """Record a settle latency observation.

    Parameters
    ----------
    latency_s:
        Latency in seconds.
    model:
        Settlement model.
    outcome:
        One of ``"settled"``, ``"failed"``.
    """
    _settle_latency_histogram().record(
        latency_s,
        {"tollway.model": model, "tollway.outcome": outcome},
    )


def register_budget_gauge(
    callback: Callable[[], float],
    *,
    model: str = "",
    asset: str = "",
) -> None:
    """Register a callback that observes the budget remaining gauge.

    The callback is called by the OTel SDK on each collection cycle.

    Parameters
    ----------
    callback:
        Returns the current budget remaining in the asset's smallest unit.
    model:
        Settlement model label.
    asset:
        Asset label.
    """

    def _observe(options: Any) -> None:
        value = callback()
        attrs: dict[str, str] = {}
        if model:
            attrs["tollway.model"] = model
        if asset:
            attrs["tollway.asset"] = asset
        options.observe(value, attrs)

    _meter().create_observable_gauge(
        METRIC_BUDGET_REMAINING,
        callbacks=[_observe],
        unit="1",
        description="Budget remaining in the asset's smallest unit.",
    )
