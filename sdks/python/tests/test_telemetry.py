"""Tests for tollway.telemetry.

These tests run without the opentelemetry-api package installed.  They verify
the no-op path, correct span/metric name constants, and that the context
managers propagate exceptions.
"""

from __future__ import annotations

import pytest

from tollway.telemetry import (
    METRIC_BUDGET_REMAINING,
    METRIC_PAYMENTS,
    METRIC_SETTLE_LATENCY,
    SPAN_CHALLENGE,
    SPAN_CLIENT_CHALLENGE_PARSE,
    SPAN_CLIENT_POLICY_CHECK,
    SPAN_CLIENT_RETRY,
    SPAN_CLIENT_SETTLE,
    SPAN_RECEIPT_SIGN,
    SPAN_SETTLE,
    SPAN_VERIFY,
    record_payment,
    record_settle_latency,
    register_budget_gauge,
    span_challenge,
    span_client_challenge_parse,
    span_client_policy_check,
    span_client_retry,
    span_client_settle,
    span_receipt_sign,
    span_settle,
    span_verify,
)

# ---------------------------------------------------------------------------
# Constant names match the TS package
# ---------------------------------------------------------------------------


def test_gate_span_names() -> None:
    assert SPAN_CHALLENGE == "tollway.challenge"
    assert SPAN_VERIFY == "tollway.verify"
    assert SPAN_SETTLE == "tollway.settle"
    assert SPAN_RECEIPT_SIGN == "tollway.receipt.sign"


def test_client_span_names() -> None:
    assert SPAN_CLIENT_CHALLENGE_PARSE == "tollway.client.challenge_parse"
    assert SPAN_CLIENT_POLICY_CHECK == "tollway.client.policy_check"
    assert SPAN_CLIENT_SETTLE == "tollway.client.settle"
    assert SPAN_CLIENT_RETRY == "tollway.client.retry"


def test_metric_names() -> None:
    assert METRIC_PAYMENTS == "tollway.payments"
    assert METRIC_SETTLE_LATENCY == "tollway.settle.latency"
    assert METRIC_BUDGET_REMAINING == "tollway.budget.remaining"


# ---------------------------------------------------------------------------
# Context managers work in the no-op path
# ---------------------------------------------------------------------------


def test_span_challenge_is_context_manager() -> None:
    with span_challenge(model="x402", asset="USDC") as s:
        assert s is not None


def test_span_verify_is_context_manager() -> None:
    with span_verify() as s:
        assert s is not None


def test_span_settle_is_context_manager() -> None:
    with span_settle(model="mpp", asset="XLM") as s:
        assert s is not None


def test_span_receipt_sign_is_context_manager() -> None:
    with span_receipt_sign() as s:
        assert s is not None


def test_span_client_challenge_parse_is_context_manager() -> None:
    with span_client_challenge_parse() as s:
        assert s is not None


def test_span_client_policy_check_is_context_manager() -> None:
    with span_client_policy_check() as s:
        assert s is not None


def test_span_client_settle_is_context_manager() -> None:
    with span_client_settle(model="x402", asset="USDC") as s:
        assert s is not None


def test_span_client_retry_is_context_manager() -> None:
    with span_client_retry(attempt=1) as s:
        assert s is not None


# ---------------------------------------------------------------------------
# Exceptions propagate through spans
# ---------------------------------------------------------------------------


def test_span_challenge_propagates_exception() -> None:
    with pytest.raises(ValueError, match="boom"):
        with span_challenge():
            raise ValueError("boom")


def test_span_settle_propagates_exception() -> None:
    with pytest.raises(RuntimeError):
        with span_settle():
            raise RuntimeError("failure")


def test_span_client_retry_propagates_exception() -> None:
    with pytest.raises(KeyError):
        with span_client_retry(attempt=2):
            raise KeyError("missing")


# ---------------------------------------------------------------------------
# Metric helpers are callable in the no-op path
# ---------------------------------------------------------------------------


def test_record_payment_does_not_raise() -> None:
    record_payment(outcome="settled", model="x402", asset="USDC", amount=1)
    record_payment(outcome="failed", model="mpp", asset="XLM")
    record_payment(outcome="skipped", model="x402", asset="USDC")


def test_record_settle_latency_does_not_raise() -> None:
    record_settle_latency(0.42, model="x402", outcome="settled")
    record_settle_latency(1.5, model="mpp", outcome="failed")


def test_register_budget_gauge_does_not_raise() -> None:
    register_budget_gauge(lambda: 9999.0, model="x402", asset="USDC")
    register_budget_gauge(lambda: 0.0)


# ---------------------------------------------------------------------------
# No payer address in span attributes (low-cardinality check)
# ---------------------------------------------------------------------------


def test_span_attributes_are_low_cardinality() -> None:
    """The span context managers must not accept arbitrary high-cardinality data."""
    # span_challenge only accepts model and asset, not payer or URL
    import inspect

    sig = inspect.signature(span_challenge)
    param_names = set(sig.parameters.keys())
    assert "payer" not in param_names
    assert "url" not in param_names
    assert "model" in param_names
    assert "asset" in param_names
