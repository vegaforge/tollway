from __future__ import annotations

import asyncio
import json
from typing import Any
from unittest.mock import AsyncMock, MagicMock

import pytest

from tollway.backends import PostgresChannelStore, PostgresSettlementCache
from tollway.backends._common import check_table_name, json_object
from tollway.reconcile import StellarTransactionReader


@pytest.mark.parametrize(
    "name", ["receipts", "tollway_settlement_cache", "app.cache_1"]
)
def test_plain_identifiers_are_accepted(name: str) -> None:
    assert check_table_name(name) == name


@pytest.mark.parametrize(
    "name",
    [
        "",
        "1table",
        "a b",
        'cache"; DROP TABLE receipts; --',
        "cache;--",
        "a.b.c",
        "a-b",
        "x" * 64,
        "tëst",
    ],
)
def test_anything_else_is_refused_before_it_reaches_sql(name: str) -> None:
    with pytest.raises(ValueError, match="table name"):
        check_table_name(name)


def test_both_postgres_stores_check_their_table_name() -> None:
    conn = MagicMock()
    with pytest.raises(ValueError):
        PostgresSettlementCache(conn, table="x; DROP TABLE y")
    with pytest.raises(ValueError):
        PostgresChannelStore(conn, table="x; DROP TABLE y")
    PostgresSettlementCache(conn, table="ok_name")


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ({"a": 1}, {"a": 1}),
        ('{"a": 1}', {"a": 1}),
        (b'{"a": 1}', {"a": 1}),
        ("[1, 2]", None),
        ("3", None),
        ("not json", None),
        (b"\xff\xfe", None),
        (None, None),
        (7, None),
    ],
)
def test_json_object_only_returns_objects(raw: object, expected: Any) -> None:
    assert json_object(raw) == expected


@pytest.mark.parametrize(
    "url", ["file:///etc/passwd", "ftp://host/x", "gopher://x", ""]
)
def test_the_rpc_url_must_be_http(url: str) -> None:
    with pytest.raises(ValueError, match="http"):
        StellarTransactionReader(url)


@pytest.mark.parametrize(
    "tx_hash", ['abc"}},"x":{"', "../../etc", "", "g" * 64, "ab" * 31]
)
def test_a_transaction_hash_cannot_inject_into_the_rpc_body(tx_hash: str) -> None:
    reader = StellarTransactionReader(
        "https://rpc.example", max_attempts=1, base_delay_s=0
    )
    with pytest.raises(ValueError, match="transaction hash"):
        asyncio.run(reader.get_transaction(tx_hash, "testnet"))


def test_the_rpc_body_is_real_json_and_the_event_loop_stays_free(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    sent: list[bytes] = []

    def fake_post(url: str, payload: bytes) -> dict[str, Any]:
        sent.append(payload)
        return {"result": {"status": "NOT_FOUND", "latestLedger": 9}}

    monkeypatch.setattr("tollway.reconcile._post_json", fake_post)
    reader = StellarTransactionReader("https://rpc.example", max_attempts=1)
    ticks = 0

    async def run() -> Any:
        nonlocal ticks

        async def ticker() -> None:
            nonlocal ticks
            for _ in range(3):
                ticks += 1
                await asyncio.sleep(0)

        task = asyncio.create_task(ticker())
        found = await reader.get_transaction("ab" * 32, "testnet")
        await task
        return found

    found = asyncio.run(run())
    assert found.status == "NOT_FOUND"
    body = json.loads(sent[0])
    assert body["params"] == {"hash": "ab" * 32}
    assert ticks == 3


def test_the_mocked_connection_helper_still_works() -> None:
    conn = MagicMock()
    conn.execute = AsyncMock()
    PostgresSettlementCache(conn)
