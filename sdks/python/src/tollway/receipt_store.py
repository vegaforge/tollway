"""The agent-side receipt store and spend ledger.

A port of packages/client/src/receipt-store.ts and sqlite-store.ts. `pay()`
hands each receipt to a store so an agent can answer "what did I pay for, and
how much have I spent" without keeping history in a list, and so a restarted
agent still knows what it spent.

Two backends implement `ReceiptStore`: `MemoryReceiptStore` and
`SqliteReceiptStore` (standard library `sqlite3`). The SQLite file uses the
same table layout as the TypeScript store, with migrations applied in order.

Rules shared by both:
- A receipt is checked structurally on the way in, and with the optional
  `verifier` (a callable returning True for a good signature) before it is
  inserted. A failing verifier raises `receipt-verification-failed`.
- `put` is idempotent for the same receipt. A second receipt with the same id
  but different content raises `receipt-conflict`, so a stored receipt is
  never silently replaced.
- Queries return newest first, by `issuedAt` then `id`, paged by a keyset
  cursor. A cursor the store did not produce raises `invalid-cursor`.
- Amounts are summed as `int`, per asset, never across assets.
"""

from __future__ import annotations

import copy
import json
import os
import sqlite3
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from typing import Any, Protocol

from .encoding import base64url_to_bytes, bytes_to_base64url
from .errors import TollwayError
from .receipts import validate_signed_receipt

DEFAULT_PAGE_SIZE = 100
MAX_PAGE_SIZE = 1000

Receipt = dict[str, Any]
Verifier = Callable[[Receipt], bool]


@dataclass(frozen=True)
class ReceiptFilter:
    """Filters for a query. Every set field must match."""

    payee: str | None = None
    asset: str | None = None
    model: str | None = None
    resource: str | None = None
    from_time: str | None = None  # inclusive lower bound on issuedAt
    to_time: str | None = None  # inclusive upper bound on issuedAt


@dataclass(frozen=True)
class ReceiptPage:
    """One page of a query, newest first."""

    items: list[Receipt]
    next_cursor: str | None = None


@dataclass(frozen=True)
class SpendTotal:
    """One asset's spend: an integer string in its smallest unit."""

    asset: str
    amount: int
    count: int
    payee: str | None = None
    model: str | None = None


@dataclass(frozen=True)
class SpendLedgerTotals:
    """Totals per (payee, asset) and per (model, asset)."""

    by_payee_asset: list[SpendTotal]
    by_model_asset: list[SpendTotal]


@dataclass(frozen=True)
class SpendEvent:
    """One settled payment, as the policy engine replays it after a restart."""

    at: str
    payee: str
    asset: str
    model: str
    resource: str
    amount: int


class ReceiptStore(Protocol):
    """What the client needs from a receipt store."""

    def put(self, receipt: Mapping[str, Any]) -> None: ...

    def get(self, receipt_id: str) -> Receipt | None: ...

    def query(
        self,
        filter: ReceiptFilter | None = None,
        *,
        limit: int | None = None,
        cursor: str | None = None,
    ) -> ReceiptPage: ...

    def totals(self, filter: ReceiptFilter | None = None) -> SpendLedgerTotals: ...

    def spend_history(
        self, filter: ReceiptFilter | None = None
    ) -> list[SpendEvent]: ...


# Cursors ------------------------------------------------------------------


def encode_cursor(issued_at: str, receipt_id: str) -> str:
    """An opaque cursor for the keyset after a page's last receipt."""
    text = json.dumps(
        {"issuedAt": issued_at, "id": receipt_id},
        separators=(",", ":"),
        ensure_ascii=False,
    )
    return bytes_to_base64url(text.encode("utf-8"))


def decode_cursor(cursor: str) -> tuple[str, str]:
    """Decode a cursor from `encode_cursor`, or raise `invalid-cursor`."""

    def bad(why: str) -> TollwayError:
        return TollwayError("invalid-cursor", why)

    if not isinstance(cursor, str) or not cursor:
        raise bad("cursor is not base64url text")
    try:
        parsed = json.loads(base64url_to_bytes(cursor).decode("utf-8"))
    except (TollwayError, ValueError) as exc:
        raise bad("cursor is not a base64url JSON keyset") from exc
    if not isinstance(parsed, dict) or set(parsed) != {"issuedAt", "id"}:
        raise bad("cursor does not carry exactly issuedAt and id")
    issued_at, receipt_id = parsed["issuedAt"], parsed["id"]
    if not (isinstance(issued_at, str) and issued_at and isinstance(receipt_id, str)):
        raise bad("cursor has an empty or non-text field")
    if not receipt_id:
        raise bad("cursor has no id")
    return issued_at, receipt_id


def _page_limit(limit: int | None) -> int:
    value = DEFAULT_PAGE_SIZE if limit is None else limit
    if (
        isinstance(value, bool)
        or not isinstance(value, int)
        or not (1 <= value <= MAX_PAGE_SIZE)
    ):
        raise TollwayError(
            "invalid-receipt-query",
            f"page limit must be an integer from 1 to {MAX_PAGE_SIZE}, got {value!r}",
        )
    return value


def _matches(receipt: Receipt, f: ReceiptFilter) -> bool:
    body = receipt["receipt"]
    for field in ("payee", "asset", "model", "resource"):
        wanted = getattr(f, field)
        if wanted is not None and body[field] != wanted:
            return False
    if f.from_time is not None and body["issuedAt"] < f.from_time:
        return False
    return not (f.to_time is not None and body["issuedAt"] > f.to_time)


def _fold(rows: Iterable[tuple[str, str, str, str]]) -> SpendLedgerTotals:
    """Fold (payee, asset, model, amount) rows. Sums are exact `int`."""
    by_payee: dict[tuple[str, str], list[int]] = {}
    by_model: dict[tuple[str, str], list[int]] = {}
    for payee, asset, model, amount in rows:
        try:
            value = int(amount) if amount.isascii() and amount.isdigit() else -1
        except ValueError:
            value = -1
        if value < 0:
            raise TollwayError(
                "corrupt-receipt",
                f"stored amount {amount!r} for {payee} -> {asset} is not an integer"
                " string",
            )
        for table, key in ((by_payee, (payee, asset)), (by_model, (model, asset))):
            slot = table.setdefault(key, [0, 0])
            slot[0] += value
            slot[1] += 1
    return SpendLedgerTotals(
        by_payee_asset=[
            SpendTotal(asset=asset, amount=slot[0], count=slot[1], payee=payee)
            for (payee, asset), slot in sorted(
                by_payee.items(), key=lambda i: (i[0][1], i[0][0])
            )
        ],
        by_model_asset=[
            SpendTotal(asset=asset, amount=slot[0], count=slot[1], model=model)
            for (model, asset), slot in sorted(
                by_model.items(), key=lambda i: (i[0][1], i[0][0])
            )
        ],
    )


def _prepare(receipt: Mapping[str, Any], verifier: Verifier | None) -> Receipt:
    checked = validate_signed_receipt(receipt, "receipt passed to put()")
    if verifier is not None and not verifier(copy.deepcopy(checked)):
        raise TollwayError(
            "receipt-verification-failed",
            f"receipt {checked['receipt']['id']!r} did not verify; it was not stored",
        )
    return checked


def _conflict(receipt_id: str) -> TollwayError:
    return TollwayError(
        "receipt-conflict",
        f"a different receipt is already stored under id {receipt_id!r}",
    )


# Memory -------------------------------------------------------------------


class MemoryReceiptStore:
    """A receipt store that lives as long as the process."""

    def __init__(self, verifier: Verifier | None = None) -> None:
        self._receipts: dict[str, Receipt] = {}
        self._verifier = verifier

    def put(self, receipt: Mapping[str, Any]) -> None:
        checked = _prepare(receipt, self._verifier)
        receipt_id = checked["receipt"]["id"]
        existing = self._receipts.get(receipt_id)
        if existing is None:
            self._receipts[receipt_id] = checked
        elif existing != checked:
            raise _conflict(receipt_id)

    def get(self, receipt_id: str) -> Receipt | None:
        found = self._receipts.get(receipt_id)
        return copy.deepcopy(found) if found is not None else None

    def _ordered(self, f: ReceiptFilter) -> list[Receipt]:
        matched = [r for r in self._receipts.values() if _matches(r, f)]
        matched.sort(
            key=lambda r: (r["receipt"]["issuedAt"], r["receipt"]["id"]), reverse=True
        )
        return matched

    def query(
        self,
        filter: ReceiptFilter | None = None,
        *,
        limit: int | None = None,
        cursor: str | None = None,
    ) -> ReceiptPage:
        size = _page_limit(limit)
        after = decode_cursor(cursor) if cursor is not None else None
        rows = self._ordered(filter or ReceiptFilter())
        if after is not None:
            rows = [
                r
                for r in rows
                if (r["receipt"]["issuedAt"], r["receipt"]["id"]) < after
            ]
        items = [copy.deepcopy(r) for r in rows[:size]]
        if len(rows) > size and items:
            last = items[-1]["receipt"]
            return ReceiptPage(items, encode_cursor(last["issuedAt"], last["id"]))
        return ReceiptPage(items)

    def totals(self, filter: ReceiptFilter | None = None) -> SpendLedgerTotals:
        return _fold(
            (b["payee"], b["asset"], b["model"], b["amount"])
            for b in (r["receipt"] for r in self._ordered(filter or ReceiptFilter()))
        )

    def spend_history(self, filter: ReceiptFilter | None = None) -> list[SpendEvent]:
        return _events(
            r["receipt"] for r in reversed(self._ordered(filter or ReceiptFilter()))
        )


def _events(bodies: Iterable[Mapping[str, Any]]) -> list[SpendEvent]:
    return [
        SpendEvent(
            at=b["issuedAt"],
            payee=b["payee"],
            asset=b["asset"],
            model=b["model"],
            resource=b["resource"],
            amount=int(b["amount"]),
        )
        for b in bodies
    ]


# SQLite -------------------------------------------------------------------

_MIGRATIONS: list[tuple[int, str]] = [
    (
        1,
        """
        CREATE TABLE IF NOT EXISTS receipts (
          id TEXT PRIMARY KEY,
          issuedAt TEXT NOT NULL,
          payee TEXT NOT NULL,
          asset TEXT NOT NULL,
          model TEXT NOT NULL,
          resource TEXT NOT NULL,
          network TEXT NOT NULL,
          payer TEXT NOT NULL,
          amount TEXT NOT NULL,
          receipt TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS receipts_issued_at ON receipts (issuedAt, id);
        CREATE INDEX IF NOT EXISTS receipts_payee ON receipts (payee);
        CREATE INDEX IF NOT EXISTS receipts_asset ON receipts (asset);
        """,
    ),
    (
        2,
        """
        CREATE INDEX IF NOT EXISTS receipts_resource ON receipts (resource);
        CREATE INDEX IF NOT EXISTS receipts_model ON receipts (model);
        """,
    ),
]

#: The schema version this build writes.
SCHEMA_VERSION = _MIGRATIONS[-1][0]


def _read_version(db: sqlite3.Connection) -> int:
    db.execute("CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL)")
    row = db.execute("SELECT version FROM schema_version LIMIT 1").fetchone()
    if row is None:
        return 0
    version = row[0]
    if isinstance(version, bool) or not isinstance(version, int) or version < 0:
        raise TollwayError(
            "corrupt-receipt", "the schema_version row is not an integer"
        )
    return int(version)


def migrate(db: sqlite3.Connection) -> int:
    """Bring a database to `SCHEMA_VERSION`, one migration at a time.

    Each step runs in a transaction with its version bump, so a crash leaves
    the database at the last completed version. A file written by a newer
    build is refused rather than guessed at.
    """
    current = _read_version(db)
    if current > SCHEMA_VERSION:
        raise TollwayError(
            "corrupt-receipt",
            f"the receipt store uses schema version {current}, this build writes"
            f" {SCHEMA_VERSION}",
        )
    for version, script in _MIGRATIONS:
        if version <= current:
            continue
        with db:
            for statement in script.split(";"):
                if statement.strip():
                    db.execute(statement)
            if current == 0 and version == _MIGRATIONS[0][0]:
                db.execute(
                    "INSERT INTO schema_version (version) VALUES (?)", (version,)
                )
            else:
                db.execute("UPDATE schema_version SET version = ?", (version,))
        current = version
    return current


def _open_owner_only(path: str) -> None:
    """Create the file with owner-only permissions before SQLite touches it."""
    if path == ":memory:" or path == "" or path.startswith("file:"):
        return
    descriptor = os.open(path, os.O_RDWR | os.O_CREAT, 0o600)
    os.close(descriptor)


def _where(f: ReceiptFilter) -> tuple[str, list[str]]:
    clauses: list[str] = []
    params: list[str] = []
    for column, value, operator in (
        ("payee", f.payee, "="),
        ("asset", f.asset, "="),
        ("model", f.model, "="),
        ("resource", f.resource, "="),
        ("issuedAt", f.from_time, ">="),
        ("issuedAt", f.to_time, "<="),
    ):
        if value is not None:
            clauses.append(f"{column} {operator} ?")
            params.append(value)
    return (f"WHERE {' AND '.join(clauses)}" if clauses else ""), params


def _decode(text: Any, context: str) -> Receipt:
    if not isinstance(text, str):
        raise TollwayError("corrupt-receipt", f"{context} is corrupt: not text")
    try:
        value = json.loads(text)
    except ValueError as exc:
        raise TollwayError(
            "corrupt-receipt", f"{context} is corrupt: not JSON"
        ) from exc
    return validate_signed_receipt(value, context)


class SqliteReceiptStore:
    """A receipt store in one SQLite file."""

    def __init__(self, path: str, verifier: Verifier | None = None) -> None:
        _open_owner_only(path)
        self._db = sqlite3.connect(path)
        self._verifier = verifier
        try:
            migrate(self._db)
        except BaseException:
            self._db.close()
            raise

    def close(self) -> None:
        """Release the file handle."""
        self._db.close()

    def __enter__(self) -> SqliteReceiptStore:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def put(self, receipt: Mapping[str, Any]) -> None:
        checked = _prepare(receipt, self._verifier)
        body = checked["receipt"]
        text = json.dumps(checked, separators=(",", ":"), sort_keys=True)
        with self._db:
            inserted = self._db.execute(
                "INSERT INTO receipts"
                " (id, issuedAt, payee, asset, model, resource, network, payer,"
                " amount, receipt) VALUES (?,?,?,?,?,?,?,?,?,?)"
                " ON CONFLICT(id) DO NOTHING",
                (
                    body["id"],
                    body["issuedAt"],
                    body["payee"],
                    body["asset"],
                    body["model"],
                    body["resource"],
                    body["network"],
                    body["payer"],
                    body["amount"],
                    text,
                ),
            ).rowcount
            if inserted == 0:
                row = self._db.execute(
                    "SELECT receipt FROM receipts WHERE id = ?", (body["id"],)
                ).fetchone()
                if row is None or _decode(row[0], "the stored receipt") != checked:
                    raise _conflict(body["id"])

    def get(self, receipt_id: str) -> Receipt | None:
        row = self._db.execute(
            "SELECT receipt FROM receipts WHERE id = ?", (receipt_id,)
        ).fetchone()
        if row is None:
            return None
        return _decode(row[0], f"the receipt row for {receipt_id!r}")

    def query(
        self,
        filter: ReceiptFilter | None = None,
        *,
        limit: int | None = None,
        cursor: str | None = None,
    ) -> ReceiptPage:
        size = _page_limit(limit)
        after = decode_cursor(cursor) if cursor is not None else None
        where, params = _where(filter or ReceiptFilter())
        keyset = ""
        if after is not None:
            keyset = (
                " AND" if where else "WHERE"
            ) + " (issuedAt < ? OR (issuedAt = ? AND id < ?))"
            params = [*params, after[0], after[0], after[1]]
        rows = self._db.execute(
            f"SELECT receipt FROM receipts {where}{keyset}"  # noqa: S608 - bound params
            " ORDER BY issuedAt DESC, id DESC LIMIT ?",
            [*params, size + 1],
        ).fetchall()
        items = [
            _decode(row[0], f"the receipt row at position {index}")
            for index, row in enumerate(rows[:size])
        ]
        if len(rows) > size and items:
            last = items[-1]["receipt"]
            return ReceiptPage(items, encode_cursor(last["issuedAt"], last["id"]))
        return ReceiptPage(items)

    def _rows(self, f: ReceiptFilter, order: str) -> list[tuple[Any, ...]]:
        where, params = _where(f)
        return self._db.execute(
            "SELECT payee, asset, model, amount, issuedAt, resource FROM receipts"
            f" {where} ORDER BY issuedAt {order}, id {order}",  # noqa: S608 - bound params
            params,
        ).fetchall()

    def totals(self, filter: ReceiptFilter | None = None) -> SpendLedgerTotals:
        rows = self._rows(filter or ReceiptFilter(), "DESC")
        for index, row in enumerate(rows):
            if not all(isinstance(value, str) for value in row):
                raise TollwayError(
                    "corrupt-receipt",
                    f"the receipt row at position {index} is corrupt: a ledger"
                    " column is not text",
                )
        return _fold((r[0], r[1], r[2], r[3]) for r in rows)

    def spend_history(self, filter: ReceiptFilter | None = None) -> list[SpendEvent]:
        events: list[SpendEvent] = []
        for index, row in enumerate(self._rows(filter or ReceiptFilter(), "ASC")):
            payee, asset, model, amount, issued_at, resource = row
            if not (amount.isascii() and amount.isdigit()):
                raise TollwayError(
                    "corrupt-receipt",
                    f"the receipt row at position {index} is corrupt: amount is not"
                    " an integer string",
                )
            events.append(
                SpendEvent(issued_at, payee, asset, model, resource, int(amount))
            )
        return events


def spent_since(
    history: Iterable[SpendEvent], *, asset: str, since: str, payee: str | None = None
) -> int:
    """Total spent in `asset` at or after `since` (UTC ISO 8601), maybe per payee.

    This is the figure a budget needs after a restart: rebuild the window from
    the store, then compare it with the limit.
    """
    return sum(
        event.amount
        for event in history
        if event.asset == asset
        and event.at >= since
        and (payee is None or event.payee == payee)
    )
