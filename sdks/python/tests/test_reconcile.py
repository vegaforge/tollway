"""Tests for tollway.reconcile covering each ReconciliationResult status."""

from __future__ import annotations

import asyncio
from typing import Any
from unittest.mock import AsyncMock

import pytest

from tollway.reconcile import (
    ChainTransaction,
    ChainTransfer,
    StellarChannelReader,
    StellarTransactionReader,
    reconcile,
)

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def run(coro: Any) -> Any:
    return asyncio.get_event_loop().run_until_complete(coro)


def _tx_receipt(
    tx_hash: str = "abc123",
    network: str = "testnet",
    amount: str = "100",
    pay_to: str = "GCDEF",
    asset: str = "USDC",
) -> dict[str, Any]:
    return {
        "receipt": {
            "network": network,
            "amount": amount,
            "payTo": pay_to,
            "asset": asset,
            "settlement": {"kind": "transaction", "txHash": tx_hash},
        }
    }


def _channel_receipt(channel_id: str = "ch1") -> dict[str, Any]:
    return {
        "receipt": {
            "network": "testnet",
            "settlement": {"kind": "channel-commitment", "channelId": channel_id},
        }
    }


def _make_reader_with_tx(tx: ChainTransaction) -> StellarTransactionReader:
    async def fetch(url: str, params: dict[str, Any]) -> dict[str, Any]:
        return {}  # not used -- we override get_transaction directly

    reader = StellarTransactionReader(_fetch=AsyncMock())
    reader.get_transaction = AsyncMock(return_value=tx)  # type: ignore[method-assign]
    return reader


def _make_reader_raising(exc: Exception) -> StellarTransactionReader:
    reader = StellarTransactionReader()
    reader.get_transaction = AsyncMock(side_effect=exc)  # type: ignore[method-assign]
    return reader


def _success_tx(tx_hash: str = "abc123") -> ChainTransaction:
    return ChainTransaction(
        status="SUCCESS",
        hash=tx_hash,
        network_passphrase="Test SDF Network ; September 2015",
        latest_ledger=100,
        oldest_ledger=1,
        ledger=50,
        created_at="2026-01-01T00:00:00Z",
        transfers=[
            ChainTransfer(
                contract="CUSDC",
                from_address="GPAYER",
                to_address="GCDEF",
                amount="100",
            )
        ],
    )


# ---------------------------------------------------------------------------
# Status: ok
# ---------------------------------------------------------------------------


def test_matched_transaction_is_ok() -> None:
    reader = _make_reader_with_tx(_success_tx())
    receipts = [_tx_receipt()]
    results = run(reconcile(receipts, reader))
    assert len(results) == 1
    r = results[0]
    assert r.status == "ok"
    assert r.ok is True
    assert r.subject["kind"] == "transaction"
    assert r.subject["txHash"] == "abc123"


def test_channel_receipt_is_ok_pass_through() -> None:
    reader = StellarTransactionReader()
    results = run(reconcile([_channel_receipt()], reader))
    assert results[0].status == "ok"
    assert results[0].subject["kind"] == "channel"


# ---------------------------------------------------------------------------
# Status: drift
# ---------------------------------------------------------------------------


def test_failed_tx_is_drift() -> None:
    tx = ChainTransaction(
        status="FAILED",
        hash="bad123",
        network_passphrase="",
        latest_ledger=100,
        oldest_ledger=1,
    )
    reader = _make_reader_with_tx(tx)
    results = run(reconcile([_tx_receipt("bad123")], reader))
    r = results[0]
    assert r.status == "drift"
    assert r.ok is False
    assert any(d.kind == "tx-failed" for d in r.drift)


def test_transfer_missing_is_drift() -> None:
    tx = ChainTransaction(
        status="SUCCESS",
        hash="abc123",
        network_passphrase="",
        latest_ledger=100,
        oldest_ledger=1,
        transfers=[
            ChainTransfer(
                contract="CUSDC",
                from_address="GPAYER",
                to_address="GDIFFERENT",  # wrong payee
                amount="100",
            )
        ],
    )
    reader = _make_reader_with_tx(tx)
    results = run(reconcile([_tx_receipt("abc123")], reader))
    r = results[0]
    assert r.status == "drift"
    assert any(d.kind == "transfer-missing" for d in r.drift)


def test_malformed_receipt_is_drift() -> None:
    reader = StellarTransactionReader()
    results = run(reconcile([{"not": "a receipt"}], reader))
    r = results[0]
    assert r.status == "drift"
    assert any(d.kind == "malformed-record" for d in r.drift)


def test_missing_tx_hash_is_drift() -> None:
    receipt = {
        "receipt": {
            "network": "testnet",
            "settlement": {"kind": "transaction"},  # no txHash
        }
    }
    reader = StellarTransactionReader()
    results = run(reconcile([receipt], reader))
    r = results[0]
    assert r.status == "drift"
    assert any(d.kind == "malformed-record" for d in r.drift)


# ---------------------------------------------------------------------------
# Status: unverifiable
# ---------------------------------------------------------------------------


def test_not_found_tx_is_unverifiable() -> None:
    tx = ChainTransaction(
        status="NOT_FOUND",
        hash="old123",
        network_passphrase="",
        latest_ledger=1000,
        oldest_ledger=900,
    )
    reader = _make_reader_with_tx(tx)
    results = run(reconcile([_tx_receipt("old123")], reader))
    r = results[0]
    assert r.status == "unverifiable"
    assert r.ok is False
    assert "not found" in r.reason.lower()


# ---------------------------------------------------------------------------
# Status: retryable
# ---------------------------------------------------------------------------


def test_rpc_error_is_retryable() -> None:
    reader = _make_reader_raising(ConnectionError("timeout"))
    results = run(reconcile([_tx_receipt()], reader))
    r = results[0]
    assert r.status == "retryable"
    assert r.ok is False
    assert "abc123" in r.reason


# ---------------------------------------------------------------------------
# Multiple receipts
# ---------------------------------------------------------------------------


def test_multiple_receipts_independent_results() -> None:
    good_tx = _success_tx("good")
    fail_tx = ChainTransaction(
        status="FAILED",
        hash="bad",
        network_passphrase="",
        latest_ledger=100,
        oldest_ledger=1,
    )

    async def mock_get(tx_hash: str, network: str) -> ChainTransaction:
        return good_tx if tx_hash == "good" else fail_tx

    reader = StellarTransactionReader()
    reader.get_transaction = mock_get  # type: ignore[method-assign]

    receipts = [_tx_receipt("good"), _tx_receipt("bad")]
    results = run(reconcile(receipts, reader))
    assert results[0].status == "ok"
    assert results[1].status == "drift"


# ---------------------------------------------------------------------------
# StellarTransactionReader retry behaviour
# ---------------------------------------------------------------------------


def test_reader_retries_on_transient_error() -> None:
    attempts: list[int] = []

    async def flaky_fetch(url: str, params: dict[str, Any]) -> dict[str, Any]:
        attempts.append(1)
        if len(attempts) < 2:
            raise ConnectionError("transient")
        return {
            "result": {
                "status": "NOT_FOUND",
                "latestLedger": 100,
                "oldestLedger": 1,
            }
        }

    reader = StellarTransactionReader(
        _fetch=flaky_fetch, max_attempts=3, base_delay_s=0.0
    )
    tx = run(reader.get_transaction("hash1", "testnet"))
    assert tx.status == "NOT_FOUND"
    assert len(attempts) == 2


def test_reader_gives_up_after_max_attempts() -> None:
    async def always_fail(url: str, params: dict[str, Any]) -> dict[str, Any]:
        raise ConnectionError("always fails")

    reader = StellarTransactionReader(
        _fetch=always_fail, max_attempts=2, base_delay_s=0.0
    )
    with pytest.raises(ConnectionError):
        run(reader.get_transaction("hash1", "testnet"))


# ---------------------------------------------------------------------------
# StellarChannelReader
# ---------------------------------------------------------------------------


def test_channel_reader_returns_state() -> None:
    async def fetch(url: str, params: dict[str, Any]) -> dict[str, Any]:
        return {
            "balance": "5000",
            "token": "CUSDC",
            "from": "GPAYER",
            "to": "GPAYEE",
            "closeEffectiveAtLedger": None,
            "currentLedger": 500,
            "refundWaitingPeriod": 10,
        }

    reader = StellarChannelReader(_fetch=fetch, base_delay_s=0.0)
    state = run(reader.get_channel_state("ch1", "testnet"))
    assert state.balance == "5000"
    assert state.token == "CUSDC"
    assert state.current_ledger == 500
