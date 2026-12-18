from __future__ import annotations

import copy
import os
import sqlite3
import stat
import sys
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import pytest
from hypothesis import HealthCheck, given, settings
from hypothesis import strategies as st

from tollway.errors import TollwayError
from tollway.receipt_store import (
    MAX_PAGE_SIZE,
    SCHEMA_VERSION,
    MemoryReceiptStore,
    ReceiptFilter,
    ReceiptStore,
    SqliteReceiptStore,
    decode_cursor,
    encode_cursor,
    migrate,
    spent_since,
)
from tollway.receipts import validate_signed_receipt


def make(
    n: int,
    *,
    at: str | None = None,
    payee: str = "GPAYEE",
    asset: str = "USDC",
    model: str = "x402",
    amount: str = "100",
    resource: str = "/quotes",
) -> dict[str, Any]:
    settlement: dict[str, Any] = (
        {"kind": "channel-commitment", "channelId": "CCH", "sequence": n}
        if model == "mpp-channel"
        else {"kind": "transaction", "txHash": f"tx{n}"}
    )
    return {
        "receipt": {
            "version": 1,
            "id": f"r{n:04d}",
            "payer": "GPAYER",
            "payee": payee,
            "amount": amount,
            "asset": asset,
            "resource": resource,
            "model": model,
            "settlement": settlement,
            "network": "testnet",
            "issuedAt": at or f"2026-12-17T10:{n % 60:02d}:00.000Z",
        },
        "signature": {"keyId": "k", "algorithm": "Ed25519", "value": "sig"},
    }


Factory = Callable[..., ReceiptStore]


@pytest.fixture(params=["memory", "sqlite-memory", "sqlite-file"])
def factory(request: pytest.FixtureRequest, tmp_path: Path) -> Iterator[Factory]:
    opened: list[SqliteReceiptStore] = []

    def build(verifier: Any = None) -> ReceiptStore:
        if request.param == "memory":
            return MemoryReceiptStore(verifier)
        path = (
            ":memory:" if request.param == "sqlite-memory" else str(tmp_path / "r.db")
        )
        store = SqliteReceiptStore(path, verifier)
        opened.append(store)
        return store

    yield build
    for store in opened:
        store.close()


def code(call: Callable[[], Any]) -> str:
    with pytest.raises(TollwayError) as caught:
        call()
    return str(caught.value.code)


# Validation ----------------------------------------------------------------


def test_a_valid_receipt_round_trips(factory: Factory) -> None:
    store = factory()
    receipt = make(1)
    store.put(receipt)
    assert store.get("r0001") == receipt
    assert store.get("missing") is None


def test_reads_are_copies(factory: Factory) -> None:
    store = factory()
    store.put(make(1))
    first = store.get("r0001")
    assert first is not None
    first["receipt"]["amount"] = "999999"
    again = store.get("r0001")
    assert again is not None and again["receipt"]["amount"] == "100"


@pytest.mark.parametrize(
    "mutate",
    [
        lambda r: r["receipt"].update(amount="1.5"),
        lambda r: r["receipt"].update(amount=100),
        lambda r: r["receipt"].update(model="lightning"),
        lambda r: r["receipt"].update(network="pubnet"),
        lambda r: r["receipt"].update(issuedAt="2026-12-17"),
        lambda r: r["receipt"].update(issuedAt="2026-12-17T10:00:00+01:00"),
        lambda r: r["receipt"].update(id=""),
        lambda r: r["receipt"].update(version=3),
        lambda r: r["receipt"].update(extra="field"),
        lambda r: r["receipt"].pop("payee"),
        lambda r: r["receipt"].update(
            settlement={"kind": "channel-commitment", "channelId": "C", "sequence": 1}
        ),
        lambda r: r["receipt"].update(settlement={"kind": "transaction"}),
        lambda r: r.update(signature={"keyId": "k"}),
        lambda r: r.update(stray=1),
        lambda r: r.pop("signature"),
    ],
)
def test_malformed_receipts_are_refused(
    factory: Factory, mutate: Callable[[dict[str, Any]], Any]
) -> None:
    receipt = make(1)
    mutate(receipt)
    assert code(lambda: factory().put(receipt)) == "corrupt-receipt"


def test_a_v2_receipt_needs_its_fields_and_a_later_expiry(factory: Factory) -> None:
    v2 = make(1)
    v2["receipt"].update(version=2, offerHash="h", method="GET")
    factory().put(v2)
    assert (
        code(lambda: factory().put({**v2, "receipt": {**v2["receipt"], "method": ""}}))
        == "corrupt-receipt"
    )
    early = {
        **v2,
        "receipt": {**v2["receipt"], "expiresAt": "2026-12-17T09:00:00.000Z"},
    }
    assert code(lambda: factory().put(early)) == "corrupt-receipt"
    late_body = {
        **v2["receipt"],
        "id": "r0002",
        "expiresAt": "2026-12-18T09:00:00.000Z",
    }
    factory().put({**v2, "receipt": late_body})


def test_validate_returns_a_deep_copy() -> None:
    receipt = make(1)
    checked = validate_signed_receipt(receipt)
    checked["receipt"]["amount"] = "1"
    assert receipt["receipt"]["amount"] == "100"


# Verification and conflicts -------------------------------------------------


def test_a_receipt_that_does_not_verify_is_not_stored(factory: Factory) -> None:
    seen: list[str] = []

    def verifier(receipt: dict[str, Any]) -> bool:
        seen.append(receipt["receipt"]["id"])
        return bool(receipt["signature"]["value"] == "sig")

    store = factory(verifier)
    store.put(make(1))
    bad = make(2)
    bad["signature"]["value"] = "forged"
    assert code(lambda: store.put(bad)) == "receipt-verification-failed"
    assert store.get("r0002") is None
    assert seen == ["r0001", "r0002"]


def test_the_verifier_cannot_change_what_is_stored(factory: Factory) -> None:
    def tamper(receipt: dict[str, Any]) -> bool:
        receipt["receipt"]["amount"] = "1"
        return True

    store = factory(tamper)
    store.put(make(1))
    stored = store.get("r0001")
    assert stored is not None and stored["receipt"]["amount"] == "100"


def test_putting_the_same_receipt_twice_is_one_receipt(factory: Factory) -> None:
    store = factory()
    store.put(make(1))
    store.put(make(1))
    assert len(store.query().items) == 1


def test_the_same_id_with_other_content_is_a_conflict(factory: Factory) -> None:
    store = factory()
    store.put(make(1))
    assert code(lambda: store.put(make(1, amount="999"))) == "receipt-conflict"
    stored = store.get("r0001")
    assert stored is not None and stored["receipt"]["amount"] == "100"


# Queries --------------------------------------------------------------------


def fill(store: ReceiptStore) -> None:
    store.put(
        make(1, payee="GA", resource="/a", model="x402", at="2026-12-17T10:00:00.000Z")
    )
    store.put(
        make(
            2,
            payee="GB",
            resource="/b",
            model="mpp-charge",
            at="2026-12-17T11:00:00.000Z",
        )
    )
    store.put(
        make(
            3,
            payee="GA",
            resource="/b",
            model="mpp-channel",
            at="2026-12-17T12:00:00.000Z",
        )
    )
    store.put(
        make(4, payee="GA", asset="XLM", resource="/a", at="2026-12-17T12:00:00.000Z")
    )


def ids(page: Any) -> list[str]:
    return [r["receipt"]["id"] for r in page.items]


def test_queries_are_newest_first_with_id_as_the_tiebreak(factory: Factory) -> None:
    store = factory()
    fill(store)
    assert ids(store.query()) == ["r0004", "r0003", "r0002", "r0001"]


@pytest.mark.parametrize(
    ("flt", "expected"),
    [
        (ReceiptFilter(payee="GA"), ["r0004", "r0003", "r0001"]),
        (ReceiptFilter(asset="XLM"), ["r0004"]),
        (ReceiptFilter(model="mpp-charge"), ["r0002"]),
        (ReceiptFilter(resource="/b"), ["r0003", "r0002"]),
        (
            ReceiptFilter(from_time="2026-12-17T11:00:00.000Z"),
            ["r0004", "r0003", "r0002"],
        ),
        (ReceiptFilter(to_time="2026-12-17T11:00:00.000Z"), ["r0002", "r0001"]),
        (
            ReceiptFilter(
                payee="GA",
                from_time="2026-12-17T10:30:00.000Z",
                to_time="2026-12-17T12:00:00.000Z",
            ),
            ["r0004", "r0003"],
        ),
        (ReceiptFilter(payee="G'; DROP TABLE receipts; --"), []),
    ],
)
def test_filters(factory: Factory, flt: ReceiptFilter, expected: list[str]) -> None:
    store = factory()
    fill(store)
    assert ids(store.query(flt)) == expected
    assert len(ids(store.query())) == 4  # a hostile filter value changed nothing


def test_pagination_walks_every_receipt_once(factory: Factory) -> None:
    store = factory()
    for n in range(1, 8):
        store.put(make(n))
    seen: list[str] = []
    cursor: str | None = None
    pages = 0
    while True:
        page = store.query(limit=3, cursor=cursor)
        seen += ids(page)
        pages += 1
        cursor = page.next_cursor
        if cursor is None:
            break
    assert pages == 3
    assert seen == [f"r{n:04d}" for n in range(7, 0, -1)]


def test_the_last_full_page_has_no_cursor(factory: Factory) -> None:
    store = factory()
    for n in range(1, 4):
        store.put(make(n))
    assert store.query(limit=3).next_cursor is None
    assert store.query(limit=2).next_cursor is not None


@pytest.mark.parametrize(
    "cursor",
    ["", "!!!", "e30", "bm90IGpzb24", encode_cursor("", "x"), encode_cursor("t", "")],
)
def test_invalid_cursors_are_refused(factory: Factory, cursor: str) -> None:
    assert code(lambda: factory().query(cursor=cursor)) == "invalid-cursor"


def test_a_cursor_with_extra_keys_is_refused() -> None:
    import base64

    forged = (
        base64.urlsafe_b64encode(b'{"issuedAt":"t","id":"x","extra":1}')
        .decode()
        .rstrip("=")
    )
    assert code(lambda: decode_cursor(forged)) == "invalid-cursor"
    assert decode_cursor(encode_cursor("2026", "r1")) == ("2026", "r1")


@pytest.mark.parametrize("limit", [0, -1, MAX_PAGE_SIZE + 1, True, 1.5])
def test_bad_page_limits(factory: Factory, limit: Any) -> None:
    assert code(lambda: factory().query(limit=limit)) == "invalid-receipt-query"


# Spend ----------------------------------------------------------------------


def test_totals_are_exact_and_per_asset(factory: Factory) -> None:
    store = factory()
    big = str(10**30)
    store.put(make(1, amount=big))
    store.put(make(2, amount=big))
    store.put(make(3, amount="5", asset="XLM", model="mpp-charge"))
    totals = store.totals()
    usdc = next(t for t in totals.by_payee_asset if t.asset == "USDC")
    assert (usdc.amount, usdc.count, usdc.payee) == (2 * 10**30, 2, "GPAYEE")
    assert [t.asset for t in totals.by_payee_asset] == ["USDC", "XLM"]
    by_model = {(t.model, t.asset): t.amount for t in totals.by_model_asset}
    assert by_model == {("x402", "USDC"): 2 * 10**30, ("mpp-charge", "XLM"): 5}


def test_totals_honour_the_filter(factory: Factory) -> None:
    store = factory()
    fill(store)
    totals = store.totals(ReceiptFilter(payee="GB"))
    assert [(t.payee, t.amount) for t in totals.by_payee_asset] == [("GB", 100)]


def test_an_empty_store_has_no_totals(factory: Factory) -> None:
    totals = factory().totals()
    assert totals.by_payee_asset == [] and totals.by_model_asset == []


def test_spend_history_is_oldest_first(factory: Factory) -> None:
    store = factory()
    fill(store)
    history = store.spend_history()
    assert [e.at for e in history] == sorted(e.at for e in history)
    assert history[0].payee == "GA" and history[0].amount == 100
    assert spent_since(history, asset="USDC", since="2026-12-17T11:00:00.000Z") == 200
    assert (
        spent_since(history, asset="USDC", since="2026-12-17T11:00:00.000Z", payee="GB")
        == 100
    )


# Persistence and migrations ---------------------------------------------------


def test_budgets_survive_a_restart(tmp_path: Path) -> None:
    path = str(tmp_path / "agent.db")
    first = SqliteReceiptStore(path)
    first.put(make(1, amount="600", at="2026-12-17T10:00:00.000Z"))
    first.put(make(2, amount="300", at="2026-12-17T10:30:00.000Z"))
    first.close()

    restarted = SqliteReceiptStore(path)
    try:
        spent = spent_since(
            restarted.spend_history(), asset="USDC", since="2026-12-17T00:00:00.000Z"
        )
        assert spent == 900
        daily_limit = 1000
        assert spent + 200 > daily_limit  # a 200 payment would now be refused
        assert spent + 100 <= daily_limit
    finally:
        restarted.close()


def test_a_new_file_is_owner_only(tmp_path: Path) -> None:
    path = tmp_path / "private.db"
    SqliteReceiptStore(str(path)).close()
    if sys.platform == "win32":
        pytest.skip("POSIX permissions")
    assert stat.S_IMODE(os.stat(path).st_mode) == 0o600


def test_an_existing_file_keeps_its_permissions(tmp_path: Path) -> None:
    path = tmp_path / "shared.db"
    path.touch()
    path.chmod(0o640)
    SqliteReceiptStore(str(path)).close()
    if sys.platform != "win32":
        assert stat.S_IMODE(os.stat(path).st_mode) == 0o640


def _version(path: str) -> int:
    with sqlite3.connect(path) as db:
        return int(db.execute("SELECT version FROM schema_version").fetchone()[0])


def _indexes(path: str) -> set[str]:
    with sqlite3.connect(path) as db:
        rows = db.execute(
            "SELECT name FROM sqlite_master WHERE type = 'index'"
        ).fetchall()
    return {row[0] for row in rows}


def test_migrating_from_an_empty_database(tmp_path: Path) -> None:
    path = str(tmp_path / "new.db")
    SqliteReceiptStore(path).close()
    assert _version(path) == SCHEMA_VERSION
    assert {"receipts_resource", "receipts_model", "receipts_payee"} <= _indexes(path)


def test_migrating_from_version_one_keeps_the_data(tmp_path: Path) -> None:
    path = str(tmp_path / "v1.db")
    # The layout the TypeScript store and version 1 of this one write.
    with sqlite3.connect(path) as db:
        db.executescript(
            """
            CREATE TABLE receipts (id TEXT PRIMARY KEY, issuedAt TEXT NOT NULL,
              payee TEXT NOT NULL, asset TEXT NOT NULL, model TEXT NOT NULL,
              resource TEXT NOT NULL, network TEXT NOT NULL, payer TEXT NOT NULL,
              amount TEXT NOT NULL, receipt TEXT NOT NULL);
            CREATE TABLE schema_version (version INTEGER NOT NULL);
            INSERT INTO schema_version VALUES (1);
            """
        )
        body = make(1)
        import json

        db.execute(
            "INSERT INTO receipts VALUES (?,?,?,?,?,?,?,?,?,?)",
            (
                "r0001",
                body["receipt"]["issuedAt"],
                "GPAYEE",
                "USDC",
                "x402",
                "/quotes",
                "testnet",
                "GPAYER",
                "100",
                json.dumps(body),
            ),
        )
    assert _version(path) == 1
    store = SqliteReceiptStore(path)
    try:
        assert store.get("r0001") == make(1)
        assert _version(path) == SCHEMA_VERSION
        assert "receipts_resource" in _indexes(path)
        store.put(make(2))
        assert len(store.query().items) == 2
    finally:
        store.close()


def test_migrating_twice_changes_nothing(tmp_path: Path) -> None:
    db = sqlite3.connect(str(tmp_path / "again.db"))
    assert migrate(db) == SCHEMA_VERSION
    assert migrate(db) == SCHEMA_VERSION
    assert db.execute("SELECT COUNT(*) FROM schema_version").fetchone()[0] == 1
    db.close()


def test_a_file_from_a_newer_build_is_refused(tmp_path: Path) -> None:
    path = str(tmp_path / "future.db")
    SqliteReceiptStore(path).close()
    with sqlite3.connect(path) as db:
        db.execute("UPDATE schema_version SET version = ?", (SCHEMA_VERSION + 1,))
    assert code(lambda: SqliteReceiptStore(path)) == "corrupt-receipt"


def test_a_damaged_row_is_an_error_not_a_partial_receipt(tmp_path: Path) -> None:
    path = str(tmp_path / "damaged.db")
    store = SqliteReceiptStore(path)
    store.put(make(1))
    with sqlite3.connect(path) as db:
        db.execute("UPDATE receipts SET receipt = 'not json'")
    assert code(lambda: store.get("r0001")) == "corrupt-receipt"
    assert code(lambda: store.query()) == "corrupt-receipt"
    with sqlite3.connect(path) as db:
        db.execute("UPDATE receipts SET receipt = '{}', amount = 'abc'")
    assert code(lambda: store.totals()) == "corrupt-receipt"
    assert code(lambda: store.spend_history()) == "corrupt-receipt"
    store.close()


def test_a_context_manager_closes_the_file(tmp_path: Path) -> None:
    with SqliteReceiptStore(str(tmp_path / "ctx.db")) as store:
        store.put(make(1))
    with pytest.raises(sqlite3.ProgrammingError):
        store.get("r0001")


# Properties -------------------------------------------------------------------

amounts = st.integers(min_value=0, max_value=10**24)
payees = st.sampled_from(["GA", "GB", "GC"])
assets = st.sampled_from(["USDC", "XLM"])


@settings(max_examples=40, suppress_health_check=[HealthCheck.function_scoped_fixture])
@given(
    rows=st.lists(st.tuples(amounts, payees, assets), min_size=0, max_size=25),
    page_size=st.integers(min_value=1, max_value=7),
)
def test_every_backend_agrees_on_pages_and_totals(
    rows: list[tuple[int, str, str]], page_size: int
) -> None:
    memory = MemoryReceiptStore()
    sql = SqliteReceiptStore(":memory:")
    try:
        for n, (amount, payee, asset) in enumerate(rows, start=1):
            receipt = make(n, amount=str(amount), payee=payee, asset=asset)
            memory.put(receipt)
            sql.put(copy.deepcopy(receipt))
        for store in (memory, sql):
            walked: list[str] = []
            cursor: str | None = None
            while True:
                page = store.query(limit=page_size, cursor=cursor)
                walked += ids(page)
                cursor = page.next_cursor
                if cursor is None:
                    break
            assert walked == [f"r{n:04d}" for n in range(len(rows), 0, -1)]
        assert memory.totals() == sql.totals()
        assert sum(t.amount for t in sql.totals().by_payee_asset) == sum(
            a for a, _, _ in rows
        )
        assert [e.amount for e in memory.spend_history()] == [
            e.amount for e in sql.spend_history()
        ]
    finally:
        sql.close()
